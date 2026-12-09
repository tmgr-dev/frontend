use super::attach_shell::{can_split, shell_argv, size_hint};
use super::ops::{elevated, login_preflight, run_create_req, run_create_run};
use super::run_task::{self, Launch, Prepared};
use super::{bin, connect, rerr, PermissionMode};
use crate::os_auth::Outcome;
use ratatui::layout::Rect;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tmgr_core::error::{Error, Result};
use tmgr_core::redact::redact_secrets;
use tmgr_core::refs::parse_task_ref;
use tmgr_ipc::api::{CreateReq, RunCreateReq, SessionInfo};
use tmgr_runner::attach::{
    Action, KindOpt, NewRequest, NewSession, Place, PrivAsk, SpawnKind, SplitDir, ViewState,
};
use tmgr_runner::daemon::RunnerConfig;
use tmgr_runner::exe;
use tmgr_runner::profile::{self, ProfileSet};
use tmgr_runner::sanitize::sanitize_text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SpawnErr {
    pub message: String,
    pub hint: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Plan {
    Create(CreateReq),
    CreateRun(Box<RunCreateReq>),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Route {
    Dialog,
    PastPrompt,
    Git,
    Checkpoints,
    Summary,
    Export,
    Notes,
    Chat,
    Questions,
    Perm,
    Peek,
    Sidebar,
    Other,
}

fn clean(s: &str) -> String {
    sanitize_text(&redact_secrets(s)).into_owned()
}

pub(super) fn route(view: &ViewState, action: &Action) -> Route {
    if view.confirm.is_some()
        || !matches!(
            action,
            Action::Forward(_) | Action::Drop(_) | Action::Paste { .. }
        )
    {
        return Route::Other;
    }
    if view.past_prompt.is_some() {
        Route::PastPrompt
    } else if view.export.is_some() {
        Route::Export
    } else if view.summary.is_some() {
        Route::Summary
    } else if view.notes.is_some() {
        Route::Notes
    } else if view.chat.is_some() {
        Route::Chat
    } else if view.new_session.is_some() {
        Route::Dialog
    } else if view.git_open {
        Route::Git
    } else if view.cp.is_open() {
        Route::Checkpoints
    } else if view.perm_overlay_open() {
        Route::Perm
    } else if view.qmenu.is_some() {
        Route::Questions
    } else if view.peek.is_some() {
        Route::Peek
    } else if view.sidebar_focus.is_some() {
        Route::Sidebar
    } else {
        Route::Other
    }
}

fn builtin(id: &str, label: &str, spawn: SpawnKind, bypass: bool) -> KindOpt {
    KindOpt {
        id: id.into(),
        label: label.into(),
        spawn,
        bypass,
    }
}

pub(super) fn kind_options(profiles: &[(String, String, bool)]) -> Vec<KindOpt> {
    let agent = |profile: &str| SpawnKind::Agent {
        profile: profile.into(),
    };
    let bypass = |id: &str| profiles.iter().any(|(p, _, b)| p == id && *b);
    let mut kinds = vec![
        builtin(
            "claude",
            "claude",
            agent("claude-code"),
            bypass("claude-code"),
        ),
        builtin("codex", "codex", agent("codex"), bypass("codex")),
        builtin("shell", "shell", SpawnKind::Shell, false),
    ];
    for (id, name, can_bypass) in profiles {
        if id == "claude-code" || id == "codex" {
            continue;
        }
        let label = clean(if name.is_empty() { id } else { name });
        kinds.push(KindOpt {
            id: format!("agent:{id}"),
            label,
            spawn: agent(id),
            bypass: *can_bypass,
        });
    }
    kinds.push(builtin(
        "custom",
        "custom",
        SpawnKind::Custom {
            line: String::new(),
        },
        false,
    ));
    kinds
}

pub(super) fn installed_kinds() -> Vec<KindOpt> {
    let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
    kinds_for(&set)
}

fn kinds_for(set: &ProfileSet) -> Vec<KindOpt> {
    let profiles: Vec<(String, String, bool)> = set
        .list()
        .iter()
        .map(|p| (p.id.clone(), p.name.clone(), p.bypass_args().is_some()))
        .collect();
    kind_options(&profiles)
}

fn usable(path: &Path, home: &Path) -> bool {
    path.is_dir() && path != home && path != Path::new("/")
}

pub(super) fn default_folder(
    live: Option<PathBuf>,
    start: Option<&str>,
    cwd: Option<PathBuf>,
    home: &Path,
) -> String {
    let candidates: Vec<PathBuf> = live
        .into_iter()
        .chain(start.filter(|s| !s.is_empty()).map(PathBuf::from))
        .chain(cwd)
        .collect();
    let pick = candidates
        .iter()
        .find(|p| usable(p, home))
        .or(candidates.first());
    pick.map(|p| {
        p.to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .collect()
    })
    .unwrap_or_default()
}

pub(super) fn dialog_for(base: &NewSession, req: &NewRequest) -> NewSession {
    let mut ns = base.clone();
    ns.kind = base
        .kinds
        .iter()
        .position(|k| match (&k.spawn, &req.kind) {
            (SpawnKind::Agent { profile: a }, SpawnKind::Agent { profile: b }) => a == b,
            (SpawnKind::Shell, SpawnKind::Shell)
            | (SpawnKind::Custom { .. }, SpawnKind::Custom { .. }) => true,
            _ => false,
        })
        .unwrap_or(base.kind);
    ns.folder = req.folder.clone();
    ns.name = req.name.clone().unwrap_or_default();
    ns.place = req.place;
    ns.worktree = req.worktree;
    ns.permission_cards = req.permission_cards;
    ns.clear_privileges();
    if let SpawnKind::Custom { line } = &req.kind {
        ns.command = line.clone();
    }
    ns.error = None;
    ns.error_hint = None;
    ns
}

pub(super) fn kind_label(kind: &SpawnKind) -> String {
    match kind {
        SpawnKind::Agent { profile } => clean(profile),
        SpawnKind::Shell => "shell".into(),
        SpawnKind::Custom { line } => clean(line.split_whitespace().next().unwrap_or("command")),
    }
}

pub(super) fn spawn_size(content: Rect, place: Place) -> (u16, u16) {
    if content.is_empty() {
        return (80, 24);
    }
    match place {
        Place::Right => size_hint(content, SplitDir::Right),
        Place::Below => size_hint(content, SplitDir::Down),
        Place::Replace | Place::Tab => (content.width, content.height),
    }
}

pub(super) fn registers_shell(req: &NewRequest) -> bool {
    req.kind == SpawnKind::Shell && req.name.is_none()
}

pub(super) fn place_session(view: &mut ViewState, target: &str, place: Place, id: &str) -> bool {
    let dir = match place {
        Place::Right => SplitDir::Right,
        Place::Below => SplitDir::Down,
        Place::Replace => {
            view.select(id);
            return false;
        }
        Place::Tab => {
            view.open(id);
            return true;
        }
    };
    if !view.panes().iter().any(|p| p == target) && view.in_tab(target) {
        view.open(target);
    }
    let room = view.panes().iter().any(|p| p == target) && can_split(view.panes().len());
    if room && view.split_at(target, dir, id, true) {
        return true;
    }
    view.select(id);
    false
}

pub(super) fn run_hint(bin: &str, req: &NewRequest) -> Option<String> {
    let q = |s: &str| shell_words::quote(s).into_owned();
    let mut cmd = match &req.kind {
        SpawnKind::Agent { profile } => format!("{bin} run --agent {}", q(profile)),
        SpawnKind::Custom { line } => format!("{bin} run --agent-cmd {}", q(line)),
        SpawnKind::Shell => return None,
    };
    if req.bypass {
        cmd.push_str(" --mode bypass");
    }
    if req.no_sandbox {
        cmd.push_str(" --no-sandbox");
    }
    cmd.push_str(&format!(" --cwd {}", q(&req.folder)));
    if let Some(name) = &req.name {
        cmd.push_str(&format!(" --name {}", q(name)));
    }
    Some(redact_secrets(&cmd))
}

pub(super) fn plan(
    req: &NewRequest,
    cols: u16,
    rows: u16,
    resolve: &dyn Fn(&str) -> Result<String>,
) -> std::result::Result<Plan, String> {
    match &req.kind {
        SpawnKind::Agent { profile } => {
            let mut run = run_create_run(
                profile.clone(),
                req.folder.clone(),
                req.name.clone(),
                None,
                (cols, rows),
                false,
            );
            run.permission_cards = req.permission_cards;
            if req.bypass || req.no_sandbox {
                let mode = req.bypass.then_some(PermissionMode::Bypass);
                run = elevated(run, mode, req.no_sandbox);
            }
            Ok(Plan::CreateRun(Box::new(run)))
        }
        SpawnKind::Shell => Ok(Plan::Create(run_create_req(
            shell_argv(),
            req.folder.clone(),
            req.name.clone(),
            cols,
            rows,
        ))),
        SpawnKind::Custom { line } => {
            let mut argv =
                shell_words::split(line).map_err(|e| format!("cannot parse the command: {e}"))?;
            if argv.is_empty() {
                return Err("the command is empty".into());
            }
            argv[0] = resolve(&argv[0]).map_err(|e| e.message)?;
            Ok(Plan::Create(run_create_req(
                argv,
                req.folder.clone(),
                req.name.clone(),
                cols,
                rows,
            )))
        }
    }
}

pub(super) const SPAWN_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn spawn_expired(age: Duration) -> bool {
    age >= SPAWN_TIMEOUT
}

pub(super) struct Spawn {
    id: u64,
    dialog: NewSession,
    name: Option<String>,
    since: Instant,
}

#[derive(Default)]
pub(super) struct NewFlow {
    next: u64,
    spawning: Option<Spawn>,
    failed: Option<NewSession>,
    review: Option<TaskReview>,
}

impl NewFlow {
    pub(super) fn busy(&mut self, now: Instant) -> bool {
        match &self.spawning {
            Some(s) if spawn_expired(now.saturating_duration_since(s.since)) => {
                self.spawning = None;
                false
            }
            Some(_) => true,
            None => false,
        }
    }

    pub(super) fn is_spawning(&self) -> bool {
        self.spawning.is_some()
    }

    pub(super) fn begin(&mut self, dialog: NewSession, name: Option<String>, now: Instant) -> u64 {
        self.failed = None;
        self.next += 1;
        self.spawning = Some(Spawn {
            id: self.next,
            dialog,
            name,
            since: now,
        });
        self.next
    }

    pub(super) fn finish(&mut self, id: u64) -> Option<NewSession> {
        if self.spawning.as_ref().is_some_and(|s| s.id == id) {
            self.spawning.take().map(|s| s.dialog)
        } else {
            None
        }
    }

    pub(super) fn fail(&mut self, dialog: NewSession, e: SpawnErr) {
        self.failed = Some(dialog.with_error(e.message, e.hint));
    }

    pub(super) fn hold_review(&mut self, review: TaskReview) {
        self.review = Some(review);
    }

    pub(super) fn take_review(&mut self) -> Option<TaskReview> {
        self.review.take()
    }

    pub(super) fn review_is_none(&self) -> bool {
        self.review.is_none()
    }

    pub(super) fn drop_review(&mut self) {
        self.review = None;
    }

    pub(super) fn keep_review_if(&mut self, shown: bool) {
        if !shown {
            self.review = None;
        }
    }

    pub(super) fn take_failed(&mut self) -> Option<NewSession> {
        self.failed.take()
    }

    pub(super) fn planned_name(&self) -> Option<&str> {
        self.spawning.as_ref().and_then(|s| s.name.as_deref())
    }
}

fn expand_tilde(s: &str) -> PathBuf {
    match (s.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(s),
    }
}

pub(super) fn resolve_in_folder(name: &str, folder: &str) -> Result<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let base = expand_tilde(folder);
    let name = expand_tilde(name);
    exe::resolve_exe(&name.to_string_lossy(), &path, Some(&base))
        .map(|p| p.display().to_string())
        .map_err(Error::not_found)
}

pub(super) struct TaskReview {
    pub prepared: Prepared,
    pub req: NewRequest,
    pub target: String,
    pub size: (u16, u16),
}

fn cards_forced_by_config() -> bool {
    tmgr_core::config::config_dir()
        .ok()
        .and_then(|d| tmgr_core::config::Config::load(&d).ok())
        .is_some_and(|c| c.attach.permission_cards == Some(true))
}

pub(super) fn in_agent() -> bool {
    tmgr_link::privileged::RUN_ENV
        .iter()
        .any(|k| std::env::var_os(k).is_some())
        || tmgr_core::local::agent_session_detected()
}

pub(super) fn task_err(e: Error) -> SpawnErr {
    SpawnErr {
        message: clean(&e.message),
        hint: e.hint.as_deref().map(clean),
    }
}

fn guard(in_agent: bool) -> std::result::Result<(), SpawnErr> {
    tmgr_link::privileged::check(in_agent, true).map_err(task_err)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CloudTask {
    pub key: String,
    pub title: String,
    pub url: Option<String>,
}

#[derive(PartialEq)]
pub(super) struct RemoteStart {
    pub params: Value,
    pub prompt: Option<String>,
}

impl std::fmt::Debug for RemoteStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut params = self.params.clone();
        if let Some(pin) = params.get_mut("pin") {
            *pin = json!("<redacted>");
        }
        f.debug_struct("RemoteStart")
            .field("params", &params)
            .field("prompt", &self.prompt)
            .finish()
    }
}

const MAX_REMOTE_NAME: usize = 64;

fn one_line(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn cloud_ref(req: &NewRequest) -> Option<&str> {
    req.task
        .as_deref()
        .filter(|t| !super::remote::is_follower_ref(t))
}

pub(super) fn cloud_prompt(task: &CloudTask) -> String {
    let head = format!("Work on {}: {}", one_line(&task.key), one_line(&task.title));
    match &task.url {
        Some(url) => format!("{head}\n{}", one_line(url)),
        None => head,
    }
}

pub(super) fn remote_start(
    req: &NewRequest,
    cloud: Option<&CloudTask>,
) -> std::result::Result<RemoteStart, SpawnErr> {
    let SpawnKind::Agent { profile } = &req.kind else {
        return Err(SpawnErr {
            message: "only agent sessions can start on another machine".into(),
            hint: None,
        });
    };
    let mut params = json!({"agent": profile});
    if !req.folder.is_empty() {
        params["repo"] = json!(req.folder);
    }
    if let Some(task) = req
        .task
        .as_deref()
        .filter(|t| super::remote::is_follower_ref(t))
    {
        params["task"] = json!(task);
    }
    let name = req
        .name
        .clone()
        .or_else(|| cloud.map(|c| one_line(&c.key).chars().take(MAX_REMOTE_NAME).collect()));
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        params["name"] = json!(name);
    }
    if req.bypass {
        params["mode"] = json!("bypass");
    }
    if req.no_sandbox {
        params["no_sandbox"] = json!(true);
    }
    if req.permission_cards {
        params["permission_cards"] = json!(true);
    }
    if req.checkpoints == Some(true) {
        params["checkpoints"] = json!(true);
    }
    if req.bypass || req.no_sandbox {
        if let Some(pin) = &req.pin {
            params["pin"] = json!(pin.expose());
        }
    }
    Ok(RemoteStart {
        params,
        prompt: cloud.map(cloud_prompt),
    })
}

fn remote_gate(
    req: &NewRequest,
    in_agent: bool,
    auth: &mut dyn FnMut(&str) -> Result<Outcome>,
) -> std::result::Result<(), SpawnErr> {
    if !req.bypass && !req.no_sandbox {
        return Ok(());
    }
    privilege_guard(req, in_agent)?;
    let word = if req.no_sandbox {
        "no-sandbox"
    } else {
        "bypass"
    };
    let host = one_line(req.host.as_deref().unwrap_or_default());
    match auth(&format!("start a {word} session on {host}")).map_err(task_err)? {
        Outcome::Approved | Outcome::Unavailable => Ok(()),
        Outcome::Denied => Err(SpawnErr {
            message: "local authentication was cancelled".into(),
            hint: None,
        }),
    }
}

pub(super) fn prepare_remote(
    req: &NewRequest,
    cloud: Option<&CloudTask>,
    in_agent: bool,
    auth: &mut dyn FnMut(&str) -> Result<Outcome>,
) -> std::result::Result<RemoteStart, SpawnErr> {
    remote_gate(req, in_agent, auth)?;
    remote_start(req, cloud)
}

pub(super) fn lookup_cloud_task(reference: &str) -> std::result::Result<CloudTask, SpawnErr> {
    use clap::Parser;
    if in_agent() {
        return Err(SpawnErr {
            message: "task lookup is refused inside an agent session".into(),
            hint: None,
        });
    }
    let find = || -> Result<CloudTask> {
        parse_task_ref(reference)?;
        let cli = crate::cli::Cli::parse_from(["tmgr"]);
        let ctx = crate::ctx::Ctx::new(&cli)?;
        let client = ctx.cloud_client()?;
        let task = crate::cmd::shared::resolve_task(&ctx, client, reference)?;
        let code = ctx
            .workspaces(client)?
            .into_iter()
            .find(|w| Some(w.id) == task.workspace_id)
            .map(|w| w.code);
        let url = match code {
            Some(code) => ctx.task_link(&code, task.id)?,
            None => None,
        };
        Ok(CloudTask {
            key: tmgr_core::view::task_ref(&task),
            title: tmgr_core::view::display_title(&task.title),
            url,
        })
    };
    find().map_err(task_err)
}

pub(super) fn privileged_ask(
    bypass: bool,
    no_sandbox: bool,
) -> std::result::Result<PrivAsk, (String, Option<String>)> {
    ask_for(bypass, no_sandbox, in_agent())
}

fn ask_for(
    bypass: bool,
    no_sandbox: bool,
    in_agent: bool,
) -> std::result::Result<PrivAsk, (String, Option<String>)> {
    use super::privilege::{gate, prompt, warnings, Gate};
    match gate(bypass, no_sandbox, false, false, in_agent, true) {
        Ok(Gate::Typed(word)) => Ok(PrivAsk {
            word,
            prompt: prompt(word),
            warnings: warnings(bypass, no_sandbox),
        }),
        Ok(Gate::Open) => Err(("nothing to confirm".into(), None)),
        Err(e) => Err((clean(&e.message), e.hint.as_deref().map(clean))),
    }
}

fn privilege_guard(req: &NewRequest, in_agent: bool) -> std::result::Result<(), SpawnErr> {
    if !req.bypass && !req.no_sandbox {
        return Ok(());
    }
    guard(in_agent)?;
    if !matches!(req.kind, SpawnKind::Agent { .. }) || req.task.is_some() {
        return Err(SpawnErr {
            message: "bypass and no sandbox apply to a plain agent session only".into(),
            hint: None,
        });
    }
    Ok(())
}

fn caps_guard(have: &[String], req: &NewRequest) -> std::result::Result<(), SpawnErr> {
    super::privilege::check_caps(have, req.bypass, req.no_sandbox).map_err(task_err)
}

fn task_profile(req: &NewRequest) -> std::result::Result<(&str, &str), SpawnErr> {
    let (SpawnKind::Agent { profile }, Some(task)) = (&req.kind, req.task.as_deref()) else {
        return Err(SpawnErr {
            message: "a task needs an agent profile".into(),
            hint: None,
        });
    };
    parse_task_ref(task).map_err(task_err)?;
    Ok((profile, task))
}

pub(super) fn prepare_task(
    req: &NewRequest,
    in_agent: bool,
) -> std::result::Result<Prepared, SpawnErr> {
    guard(in_agent)?;
    if req.bypass || req.no_sandbox {
        return Err(SpawnErr {
            message: "a task start cannot use bypass or no sandbox".into(),
            hint: None,
        });
    }
    let (profile, task) = task_profile(req)?;
    run_task::prepare(None, None, task, profile, PermissionMode::Ask).map_err(task_err)
}

pub(super) fn execute_task(
    review: &TaskReview,
    in_agent: bool,
) -> std::result::Result<SessionInfo, SpawnErr> {
    guard(in_agent)?;
    run_task::execute(
        &review.prepared,
        &Launch {
            model: None,
            name: review.req.name.as_deref(),
            base: None,
            size: review.size,
        },
    )
    .map(|started| started.info)
    .map_err(task_err)
}

pub(super) fn start_session(
    cfg: &RunnerConfig,
    req: &NewRequest,
    cols: u16,
    rows: u16,
) -> std::result::Result<SessionInfo, SpawnErr> {
    let hint = run_hint(&bin(), req);
    let fail = |message: &str| SpawnErr {
        message: clean(message),
        hint: hint.clone(),
    };
    privilege_guard(req, in_agent())?;
    if let SpawnKind::Agent { profile } = &req.kind {
        if !req.no_sandbox {
            login_preflight(profile).map_err(|e| fail(&e.message))?;
        }
    }
    let plan = plan(req, cols, rows, &|name| {
        resolve_in_folder(name, &req.folder)
    })
    .map_err(|e| fail(&e))?;
    let mut client = connect(cfg).map_err(|e| fail(&e.message))?;
    if req.bypass || req.no_sandbox {
        caps_guard(&client.welcome().caps, req)?;
    }
    match plan {
        Plan::Create(r) => client.create(r),
        Plan::CreateRun(mut r) => {
            if r.permission_cards
                && !super::privilege::has_cards_cap(&client.welcome().caps)
                && !cards_forced_by_config()
            {
                r.permission_cards = false;
            }
            super::privilege::check_cards_cap(&client.welcome().caps, r.permission_cards)
                .map_err(|e| fail(&e.message))?;
            let mut made = None;
            if req.worktree
                && !req.no_sandbox
                && tmgr_runner::sessionwt::in_repo(Path::new(&req.folder))
            {
                let taken: Vec<String> = client
                    .list()
                    .map_err(|e| fail(&rerr(e).message))?
                    .into_iter()
                    .map(|s| s.name)
                    .collect();
                let caps = client.welcome().caps.clone();
                made = Some(super::session_wt::start(&mut r, &taken, &caps).map_err(|e| fail(&e))?);
            }
            let started = client.create_run(*r);
            if let (Err(_), Some(sc)) = (&started, &made) {
                tmgr_runner::sessionwt::abandon(sc);
            }
            started
        }
    }
    .map_err(|e| fail(&rerr(e).message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tmgr_ipc::api::{State, StateKind};
    use tmgr_runner::attach::{NewEdit, SessionRow};

    fn req(kind: SpawnKind) -> NewRequest {
        NewRequest {
            kind,
            folder: "/work/my project".into(),
            name: None,
            place: Place::Right,
            task: None,
            worktree: false,
            checkpoints: None,
            permission_cards: false,
            bypass: false,
            no_sandbox: false,
            host: None,
            pin: None,
        }
    }

    fn agent(p: &str) -> SpawnKind {
        SpawnKind::Agent { profile: p.into() }
    }

    fn ident(s: &str) -> Result<String> {
        Ok(s.to_string())
    }

    fn row(id: &str) -> SessionRow {
        SessionRow {
            id: id.into(),
            name: id.into(),
            state: State {
                kind: StateKind::Working,
                since_ms: 0,
                detail: None,
                exit_code: None,
            },
            age: String::new(),
            you: None,
            esc: false,
            resumed_from: None,
        }
    }

    #[test]
    fn agent_plan_matches_the_shared_builder_and_never_trusts() {
        let mut r = req(agent("codex"));
        r.name = Some("n".into());
        let Ok(Plan::CreateRun(got)) = plan(&r, 100, 30, &ident) else {
            panic!("expected a run request");
        };
        assert_eq!(
            *got,
            run_create_run(
                "codex".into(),
                r.folder.clone(),
                r.name.clone(),
                None,
                (100, 30),
                false
            )
        );
        assert!(got.trust_cwd.is_none() && got.trust_via_repo.is_none());
        assert!(got.start_key.is_none() && got.origin.is_none() && got.clone_of.is_none());
        assert!(got.cloud.is_none() && got.bundle.is_none() && got.exe_pin.is_none());
        assert!(!got.unattended && !got.agent_work);
    }

    #[test]
    fn custom_plan_splits_and_resolves_the_executable() {
        let r = req(SpawnKind::Custom {
            line: "mytool --flag 'a b'".into(),
        });
        let resolve = |s: &str| -> Result<String> { Ok(format!("/bin/{s}")) };
        let Ok(Plan::Create(got)) = plan(&r, 90, 20, &resolve) else {
            panic!("expected a create request");
        };
        let argv = vec!["/bin/mytool".into(), "--flag".into(), "a b".into()];
        assert_eq!(got, run_create_req(argv, r.folder.clone(), None, 90, 20));
        assert!(got.profile.is_none() && got.env_pass.is_empty() && got.task.is_none());
    }

    #[test]
    fn custom_plan_reports_a_bad_command() {
        let bad = req(SpawnKind::Custom {
            line: "a 'b".into(),
        });
        assert!(plan(&bad, 80, 24, &ident).is_err());
        let empty = req(SpawnKind::Custom { line: "  ".into() });
        assert!(plan(&empty, 80, 24, &ident).is_err());
    }

    #[test]
    fn shell_plan_uses_the_login_shell_and_the_given_name() {
        let mut r = req(SpawnKind::Shell);
        r.name = Some("sh-3".into());
        let Ok(Plan::Create(got)) = plan(&r, 80, 24, &ident) else {
            panic!("expected a create request");
        };
        assert_eq!(got.argv, shell_argv());
        assert_eq!(got.name.as_deref(), Some("sh-3"));
    }

    #[test]
    fn hints_are_exact_quoted_and_never_trust() {
        let mut a = req(agent("claude-code"));
        assert_eq!(
            run_hint("tmgr", &a).as_deref(),
            Some("tmgr run --agent claude-code --cwd '/work/my project'")
        );
        a.name = Some("my agent".into());
        assert_eq!(
            run_hint("tmgr", &a).as_deref(),
            Some("tmgr run --agent claude-code --cwd '/work/my project' --name 'my agent'")
        );
        let c = req(SpawnKind::Custom {
            line: "tool --x 'a b'".into(),
        });
        assert_eq!(
            run_hint("tmgr", &c).as_deref(),
            Some("tmgr run --agent-cmd 'tool --x '\\''a b'\\''' --cwd '/work/my project'")
        );
        assert_eq!(run_hint("tmgr", &req(SpawnKind::Shell)), None);
        assert!(!run_hint("tmgr", &a).unwrap().contains("--trust"));
    }

    #[test]
    fn kinds_put_builtins_first_and_skip_duplicates() {
        let kinds = kind_options(&[
            ("claude-code".into(), "Claude Code".into(), true),
            ("codex".into(), "Codex".into(), false),
            ("aider".into(), "Aider\x1b[31m".into(), false),
        ]);
        let ids: Vec<&str> = kinds.iter().map(|k| k.id.as_str()).collect();
        assert_eq!(ids, ["claude", "codex", "shell", "agent:aider", "custom"]);
        assert_eq!(kinds[0].spawn, agent("claude-code"));
        assert_eq!(kinds[3].spawn, agent("aider"));
        assert!(!kinds[3].label.contains('\x1b'));
    }

    #[test]
    fn default_folder_skips_home_and_root() {
        let dir = std::env::temp_dir();
        let home = dir.join("fake-home-for-test");
        let d = dir.to_string_lossy().into_owned();
        assert_eq!(default_folder(Some(home.clone()), Some(&d), None, &home), d);
        assert_eq!(
            default_folder(Some("/".into()), None, Some(dir.clone()), &home),
            d
        );
        assert_eq!(default_folder(None, None, None, &home), "");
    }

    #[test]
    fn spawn_size_halves_for_a_split_and_fills_for_replace() {
        let content = Rect::new(0, 0, 100, 40);
        assert_eq!(
            spawn_size(content, Place::Right),
            size_hint(content, SplitDir::Right)
        );
        assert_eq!(
            spawn_size(content, Place::Below),
            size_hint(content, SplitDir::Down)
        );
        assert_eq!(spawn_size(content, Place::Replace), (100, 40));
        assert_eq!(spawn_size(content, Place::Tab), (100, 40));
        assert_eq!(spawn_size(Rect::default(), Place::Replace), (80, 24));
    }

    fn open(view: &mut ViewState) {
        view.open_new_session("/".into(), kind_options(&[]), "/h".into());
    }

    #[test]
    fn reopening_with_an_error_round_trips_the_request() {
        let mut view = ViewState::new(vec![row("a")], "t");
        open(&mut view);
        let base = view.new_session.clone().unwrap();
        let mut r = req(SpawnKind::Custom {
            line: "tool x".into(),
        });
        r.name = Some("nm".into());
        r.place = Place::Below;
        let dialog = dialog_for(&base, &r).with_error("boom", Some("tmgr run".into()));
        view.new_session = None;
        view.reopen_new_session(dialog);
        let ns = view.new_session.unwrap();
        assert_eq!(ns.kinds[ns.kind].id, "custom");
        assert_eq!(ns.command, "tool x");
        assert_eq!(ns.folder, r.folder);
        assert_eq!(ns.name, "nm");
        assert_eq!(ns.place, Place::Below);
        assert_eq!(ns.error.as_deref(), Some("boom"));
        assert_eq!(ns.error_hint.as_deref(), Some("tmgr run"));
    }

    #[test]
    fn dialog_input_never_reaches_a_session() {
        let mut view = ViewState::new(vec![row("a")], "t");
        open(&mut view);
        let paste = Action::Paste {
            data: b"\x1b[200~x\r\x1b[201~".to_vec(),
            start: true,
            end: true,
        };
        assert_eq!(route(&view, &paste), Route::Dialog);
        assert_eq!(route(&view, &Action::Drop(b"/tmp".to_vec())), Route::Dialog);
        assert_eq!(route(&view, &Action::Forward(b"a".to_vec())), Route::Dialog);
        view.new_session.as_mut().unwrap().focus = tmgr_runner::attach::NewField::Name;
        view.insert_new_session_text(b"\x1b[200~ab\rcd\x1b[201~");
        assert!(view.new_session.is_some());
        assert_eq!(view.new_session.as_ref().unwrap().name, "abcd");
    }

    #[test]
    fn pasted_return_does_not_submit_the_dialog() {
        let mut view = ViewState::new(vec![row("a")], "t");
        open(&mut view);
        view.new_session.as_mut().unwrap().focus = tmgr_runner::attach::NewField::Name;
        view.insert_new_session_text(b"abc\r");
        let ns = view.new_session.as_ref().unwrap();
        assert_eq!(ns.name, "abc");
    }

    #[test]
    fn sidebar_focus_swallows_bytes_and_a_pending_confirm_wins() {
        let mut view = ViewState::new(vec![row("a")], "t");
        view.width = 200;
        assert!(view.enter_sidebar(Rect::new(0, 0, 200, 30)));
        let fwd = Action::Forward(b"x".to_vec());
        assert_eq!(route(&view, &fwd), Route::Sidebar);
        assert_eq!(route(&view, &Action::Drop(b"x".to_vec())), Route::Sidebar);
        assert_eq!(
            route(&view, &Action::Cmd(tmgr_runner::attach::Cmd::Split)),
            Route::Other
        );
        view.confirm = Some(tmgr_runner::attach::Confirm {
            session: "a".into(),
            name: "a".into(),
            remove: false,
            restart: false,
        });
        assert_eq!(route(&view, &fwd), Route::Other);
        assert_eq!(route(&view, &Action::Drop(b"x".to_vec())), Route::Other);
        open(&mut view);
        assert!(view.confirm.is_none());
        assert_eq!(route(&view, &fwd), Route::Dialog);
    }

    #[test]
    fn a_split_lands_beside_the_target_and_takes_focus() {
        let mut view = ViewState::new(vec![row("a"), row("n")], "t");
        view.select("a");
        assert!(place_session(&mut view, "a", Place::Below, "n"));
        assert_eq!(view.panes(), ["a", "n"]);
        assert_eq!(view.focused_session(), Some("n"));
    }

    #[test]
    fn a_new_tab_shows_the_session_alone_and_keeps_the_split_as_a_tab() {
        let mut view = ViewState::new(vec![row("a"), row("b"), row("n")], "t");
        view.select("a");
        assert!(place_session(&mut view, "a", Place::Right, "b"));
        assert!(place_session(&mut view, "b", Place::Tab, "n"));
        assert_eq!(view.panes(), ["n"]);
        assert_eq!(view.focused_session(), Some("n"));
        view.open("a");
        assert_eq!(view.panes(), ["a", "b"]);
        assert_eq!(view.focused_session(), Some("a"));
    }

    #[test]
    fn a_split_into_a_stashed_tab_switches_to_that_tab() {
        let mut view = ViewState::new(vec![row("a"), row("b"), row("c"), row("n")], "t");
        view.select("a");
        assert!(place_session(&mut view, "a", Place::Right, "b"));
        view.open("c");
        assert!(place_session(&mut view, "a", Place::Below, "n"));
        assert_eq!(view.panes(), ["a", "n", "b"]);
        assert_eq!(view.focused_session(), Some("n"));
    }

    #[test]
    fn a_gone_target_or_no_room_replaces_the_focused_pane() {
        let mut view = ViewState::new(vec![row("a"), row("n")], "t");
        view.select("a");
        assert!(!place_session(&mut view, "gone", Place::Right, "n"));
        assert_eq!(view.panes(), ["n"]);
        let mut view = ViewState::new(vec![row("a"), row("n")], "t");
        view.select("a");
        assert!(!place_session(&mut view, "a", Place::Replace, "n"));
        assert_eq!(view.focused_session(), Some("n"));
    }

    #[test]
    fn only_unnamed_shells_are_registered_for_reaping() {
        let mut shell = req(SpawnKind::Shell);
        assert!(registers_shell(&shell));
        shell.name = Some("mine".into());
        assert!(!registers_shell(&shell));
        assert!(!registers_shell(&req(agent("codex"))));
        assert!(!registers_shell(&req(SpawnKind::Custom {
            line: "x".into()
        })));
    }

    #[test]
    fn plain_input_routes_to_the_session() {
        let view = ViewState::new(vec![row("a")], "t");
        assert_eq!(route(&view, &Action::Forward(b"x".to_vec())), Route::Other);
    }

    fn base_dialog() -> NewSession {
        let mut view = ViewState::new(vec![row("a")], "t");
        open(&mut view);
        view.new_session.take().unwrap()
    }

    fn err(msg: &str) -> SpawnErr {
        SpawnErr {
            message: msg.into(),
            hint: Some("tmgr run x".into()),
        }
    }

    #[test]
    fn a_failed_dialog_is_kept_until_reopened_with_its_values() {
        let mut flow = NewFlow::default();
        let mut dialog = base_dialog();
        dialog.folder = "/typed".into();
        let id = flow.begin(dialog.clone(), None, Instant::now());
        let d = flow.finish(id).unwrap();
        flow.fail(d, err("boom"));
        assert!(!flow.is_spawning());
        let saved = flow.take_failed().unwrap();
        assert_eq!(saved.folder, "/typed");
        assert_eq!(saved.error.as_deref(), Some("boom"));
        assert_eq!(saved.error_hint.as_deref(), Some("tmgr run x"));
        assert!(flow.take_failed().is_none());
    }

    #[test]
    fn a_fresh_submit_clears_the_failed_slot() {
        let mut flow = NewFlow::default();
        flow.fail(base_dialog(), err("boom"));
        flow.begin(base_dialog(), None, Instant::now());
        assert!(flow.take_failed().is_none());
    }

    #[test]
    fn a_stale_spawn_stops_blocking_and_its_late_result_is_foreign() {
        assert!(!spawn_expired(SPAWN_TIMEOUT - Duration::from_millis(1)));
        assert!(spawn_expired(SPAWN_TIMEOUT));
        let mut flow = NewFlow::default();
        let t0 = Instant::now();
        let old = flow.begin(base_dialog(), None, t0);
        assert!(flow.busy(t0 + Duration::from_secs(29)));
        assert!(!flow.busy(t0 + SPAWN_TIMEOUT));
        assert!(!flow.is_spawning());
        let new = flow.begin(base_dialog(), None, t0 + SPAWN_TIMEOUT);
        assert!(flow.finish(old).is_none());
        assert!(flow.is_spawning());
        assert!(flow.finish(new).is_some());
    }

    #[test]
    fn a_dialog_shell_in_flight_reserves_its_name_for_splits() {
        use super::super::attach_shell::shell_name;
        let mut flow = NewFlow::default();
        let planned = shell_name(&[], &Default::default(), None);
        flow.begin(base_dialog(), Some(planned.clone()), Instant::now());
        let split = shell_name(&[], &Default::default(), flow.planned_name());
        assert_ne!(split, planned);
    }

    #[cfg(unix)]
    #[test]
    fn custom_commands_resolve_against_the_chosen_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("tmgr-resolve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("tool");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let folder = dir.to_string_lossy().into_owned();
        let got = resolve_in_folder("./tool", &folder).unwrap();
        assert!(got.ends_with("/tool"));
        assert!(Path::new(&got).is_absolute());
        assert!(resolve_in_folder("./missing-tool", &folder).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dialog_paste_lands_in_the_focused_field_without_submitting() {
        let mut view = ViewState::new(vec![row("a")], "t");
        open(&mut view);
        view.new_session.as_mut().unwrap().focus = tmgr_runner::attach::NewField::Name;
        let paste = Action::Paste {
            data: b"\x1b[200~x\r\x1b[201~".to_vec(),
            start: true,
            end: true,
        };
        assert_eq!(route(&view, &paste), Route::Dialog);
        view.insert_new_session_text(b"\x1b[200~ab\rcd\x1b[201~");
        let ns = view.new_session.as_ref().unwrap();
        assert_eq!(ns.name, "abcd");
    }

    fn task_req(kind: SpawnKind, task: &str) -> NewRequest {
        NewRequest {
            task: Some(task.into()),
            ..req(kind)
        }
    }

    #[test]
    fn a_task_start_is_refused_inside_an_agent_session() {
        let e = prepare_task(&task_req(agent("claude-code"), "TM-7"), true)
            .err()
            .unwrap();
        assert!(e.message.contains("agent session"), "{}", e.message);
        assert!(guard(true).is_err());
        assert!(guard(false).is_ok());
    }

    #[test]
    fn a_task_needs_an_agent_profile() {
        for kind in [SpawnKind::Shell, SpawnKind::Custom { line: "vim".into() }] {
            let e = prepare_task(&task_req(kind, "TM-7"), false).err().unwrap();
            assert_eq!(e.message, "a task needs an agent profile");
        }
        assert!(prepare_task(&req(agent("claude-code")), false).is_err());
    }

    #[test]
    fn only_a_plain_task_reference_reaches_the_run() {
        for bad in [
            "TM-7 --cwd /etc",
            "--yes",
            "../x",
            "tm-7",
            "TM-",
            "TM-7\n",
            "$(id)",
            "",
        ] {
            let e = task_profile(&task_req(agent("claude-code"), bad)).unwrap_err();
            assert!(
                e.message.contains("invalid task reference"),
                "{bad}: {}",
                e.message
            );
        }
        for good in ["TM-7", "#42", "ABC123-9999999"] {
            let r = task_req(agent("codex"), good);
            assert_eq!(task_profile(&r).unwrap(), ("codex", good));
        }
    }

    fn held() -> TaskReview {
        TaskReview {
            prepared: run_task::sample(),
            req: task_req(agent("claude-code"), "TM-7"),
            target: "a".into(),
            size: (80, 24),
        }
    }

    #[test]
    fn the_review_is_held_until_enter_and_dropped_when_the_form_goes_back() {
        let mut view = ViewState::new(vec![row("a")], "t");
        open(&mut view);
        let mut flow = NewFlow::default();
        let dialog = view.new_session.take().unwrap();
        view.review_new_session(dialog, vec!["Task:    TM-7 x".into()]);
        flow.hold_review(held());
        flow.keep_review_if(
            view.new_session
                .as_ref()
                .is_some_and(|n| n.review.is_some()),
        );
        assert!(flow.review.is_some());
        assert_eq!(view.edit_new_session(b"\r"), NewEdit::Editing);
        assert_eq!(view.edit_new_session(b"y"), NewEdit::Approve);
        let review = flow.take_review().unwrap();
        assert_eq!(review.req.task.as_deref(), Some("TM-7"));
        assert!(flow.take_review().is_none());

        flow.hold_review(held());
        view.edit_new_session(b"\x1b");
        flow.keep_review_if(
            view.new_session
                .as_ref()
                .is_some_and(|n| n.review.is_some()),
        );
        assert!(flow.take_review().is_none());
        assert!(view.new_session.is_some());
    }

    #[test]
    fn a_fresh_form_forgets_an_old_review() {
        let mut flow = NewFlow::default();
        flow.hold_review(held());
        flow.drop_review();
        assert!(flow.take_review().is_none());
    }

    #[test]
    fn executing_a_held_task_is_refused_inside_an_agent_session() {
        let e = execute_task(&held(), true).unwrap_err();
        assert!(e.message.contains("agent session"), "{}", e.message);
    }

    fn privileged_req(kind: SpawnKind, bypass: bool, no_sandbox: bool) -> NewRequest {
        let mut r = req(kind);
        r.bypass = bypass;
        r.no_sandbox = no_sandbox;
        r
    }

    fn without_env(mut r: RunCreateReq) -> RunCreateReq {
        if let Some(ns) = r.no_sandbox.as_mut() {
            assert!(ns.env.keys().all(|k| !k.starts_with("TMGR_")));
            ns.env.clear();
        }
        r
    }

    fn planned_run(r: &NewRequest) -> RunCreateReq {
        let Ok(Plan::CreateRun(got)) = plan(r, 100, 30, &ident) else {
            panic!("expected a run request");
        };
        *got
    }

    fn cli_run(mode: Option<PermissionMode>, no_sandbox: bool) -> RunCreateReq {
        elevated(
            run_create_run(
                "claude-code".into(),
                "/work/my project".into(),
                None,
                None,
                (100, 30),
                false,
            ),
            mode,
            no_sandbox,
        )
    }

    #[test]
    fn the_privileged_plan_is_the_request_tmgr_run_sends() {
        for (bypass, no_sandbox) in [(true, true), (true, false), (false, true)] {
            let got = planned_run(&privileged_req(agent("claude-code"), bypass, no_sandbox));
            let mode = bypass.then_some(PermissionMode::Bypass);
            assert_eq!(
                without_env(got.clone()),
                without_env(cli_run(mode, no_sandbox)),
                "{bypass} {no_sandbox}"
            );
            assert_eq!(got.permission_mode.as_deref(), bypass.then_some("bypass"));
            assert_eq!(got.no_sandbox.is_some(), no_sandbox);
        }
    }

    #[test]
    fn the_privileged_plan_keeps_every_condition_of_a_manual_run() {
        let got = planned_run(&privileged_req(agent("claude-code"), true, true));
        assert!(got.origin.is_none() && got.start_key.is_none() && got.clones.is_empty());
        assert!(!got.unattended && !got.agent_work && got.cloud.is_none());
        assert!(got.trust_cwd.is_none() && got.trust_via_repo.is_none() && got.bundle.is_none());
    }

    #[test]
    fn the_audit_note_of_a_privileged_plan_names_mode_and_sandbox() {
        let note = |bypass, no_sandbox| {
            let got = planned_run(&privileged_req(agent("claude-code"), bypass, no_sandbox));
            tmgr_runner::agentwork::audit_note(
                got.permission_mode.as_deref(),
                got.no_sandbox.is_some(),
                None,
            )
        };
        assert_eq!(
            note(true, true).as_deref(),
            Some("mode: bypass, sandbox: off")
        );
        assert_eq!(
            note(true, false).as_deref(),
            Some("mode: bypass, sandbox: on")
        );
        assert_eq!(note(false, true).as_deref(), Some("mode: -, sandbox: off"));
        assert_eq!(note(false, false), None);
    }

    #[test]
    fn a_plain_plan_carries_no_mode_and_no_sandbox_request() {
        let got = planned_run(&req(agent("claude-code")));
        assert!(got.permission_mode.is_none() && got.no_sandbox.is_none());
    }

    #[test]
    fn privileged_hints_repeat_the_flags_a_terminal_would_confirm() {
        let both = privileged_req(agent("claude-code"), true, true);
        assert_eq!(
            run_hint("tmgr", &both).as_deref(),
            Some(
                "tmgr run --agent claude-code --mode bypass --no-sandbox --cwd '/work/my project'"
            )
        );
        let one = privileged_req(agent("codex"), false, true);
        assert_eq!(
            run_hint("tmgr", &one).as_deref(),
            Some("tmgr run --agent codex --no-sandbox --cwd '/work/my project'")
        );
    }

    #[test]
    fn the_guard_refuses_privileges_inside_an_agent_session_and_leaves_plain_starts_alone() {
        let both = privileged_req(agent("claude-code"), true, true);
        for r in [
            privileged_req(agent("claude-code"), true, false),
            privileged_req(agent("claude-code"), false, true),
            both,
        ] {
            let e = privilege_guard(&r, true).unwrap_err();
            assert!(e.message.contains("refused inside an agent session"));
            assert!(privilege_guard(&r, false).is_ok());
        }
        assert!(privilege_guard(&req(agent("claude-code")), true).is_ok());
        assert!(privilege_guard(&req(SpawnKind::Shell), true).is_ok());
    }

    #[test]
    fn the_guard_refuses_privileges_for_shells_custom_commands_and_tasks() {
        for kind in [
            SpawnKind::Shell,
            SpawnKind::Custom {
                line: "tool".into(),
            },
        ] {
            assert!(privilege_guard(&privileged_req(kind, true, false), false).is_err());
        }
        let mut with_task = privileged_req(agent("claude-code"), false, true);
        with_task.task = Some("TM-1".into());
        assert!(privilege_guard(&with_task, false).is_err());
        assert!(prepare_task(&with_task, false).is_err());
    }

    #[test]
    fn the_gate_asks_for_the_same_word_prompt_and_warnings_as_the_terminal() {
        use super::super::privilege::{prompt, warnings};
        for (bypass, no_sandbox, word) in [
            (true, false, "bypass"),
            (false, true, "no-sandbox"),
            (true, true, "no-sandbox"),
        ] {
            let ask = ask_for(bypass, no_sandbox, false).unwrap();
            assert_eq!(ask.word, word);
            assert_eq!(ask.prompt, prompt(word));
            assert_eq!(ask.warnings, warnings(bypass, no_sandbox));
        }
    }

    #[test]
    fn the_gate_refuses_inside_an_agent_session() {
        let (msg, hint) = ask_for(true, false, true).unwrap_err();
        assert!(msg.contains("refused inside an agent session"));
        assert!(hint.is_some());
        assert!(ask_for(false, true, true).is_err());
    }

    #[test]
    fn a_runner_without_the_capabilities_gets_the_restart_hint() {
        use tmgr_ipc::api::caps;
        let r = privileged_req(agent("claude-code"), true, true);
        let e = caps_guard(&[], &r).unwrap_err();
        assert!(e.hint.unwrap().ends_with("runner restart"));
        assert!(caps_guard(&[caps::MANUAL_BYPASS_V1.to_string()], &r).is_err());
        let both = vec![
            caps::MANUAL_BYPASS_V1.to_string(),
            caps::NO_SANDBOX_V1.to_string(),
        ];
        assert!(caps_guard(&both, &r).is_ok());
        assert!(caps_guard(&[], &req(agent("claude-code"))).is_ok());
    }

    #[test]
    fn a_reopened_dialog_never_keeps_the_privileges() {
        let mut base = base_dialog();
        base.bypass = true;
        base.no_sandbox = true;
        let r = privileged_req(agent("claude-code"), true, true);
        let reopened = dialog_for(&base, &r);
        assert!(!reopened.bypass && !reopened.no_sandbox && !reopened.priv_prompt_open());
    }

    #[test]
    fn bypass_follows_the_profile_declaration() {
        let kinds = kind_options(&[
            ("claude-code".into(), "Claude Code".into(), true),
            ("codex".into(), "Codex".into(), false),
            ("aider".into(), "Aider".into(), true),
        ]);
        let flags: Vec<(&str, bool)> = kinds.iter().map(|k| (k.id.as_str(), k.bypass)).collect();
        assert_eq!(
            flags,
            [
                ("claude", true),
                ("codex", false),
                ("shell", false),
                ("agent:aider", true),
                ("custom", false)
            ]
        );
        assert!(kind_options(&[]).iter().all(|k| !k.bypass));
    }

    #[test]
    fn the_built_in_profiles_offer_bypass_only_where_they_declare_it() {
        let (set, _) = ProfileSet::load(None);
        for k in kinds_for(&set) {
            let declared = match &k.spawn {
                SpawnKind::Agent { profile } => {
                    set.get(profile).is_some_and(|p| p.bypass_args().is_some())
                }
                _ => false,
            };
            assert_eq!(k.bypass, declared, "{}", k.id);
        }
        assert!(kinds_for(&set).iter().any(|k| k.id == "claude" && k.bypass));
        assert!(kinds_for(&set)
            .iter()
            .any(|k| k.id == "agent:agy" && k.bypass));
    }

    fn remote_req(task: Option<&str>) -> NewRequest {
        NewRequest {
            host: Some("spark".into()),
            pin: None,
            task: task.map(str::to_string),
            folder: "/srv/app".into(),
            ..req(agent("codex"))
        }
    }

    fn cloud() -> CloudTask {
        CloudTask {
            key: "TM-12".into(),
            title: "Fix the\u{1b}[31m login\nflow".into(),
            url: Some("https://tmgr.example/ws/tasks/9".into()),
        }
    }

    #[test]
    fn a_remote_start_without_a_task_sends_agent_and_folder_only() {
        let got = remote_start(&remote_req(None), None).unwrap();
        assert_eq!(got.params, json!({"agent": "codex", "repo": "/srv/app"}));
        assert_eq!(got.prompt, None);
        let mut bare = remote_req(None);
        bare.folder.clear();
        assert_eq!(
            remote_start(&bare, None).unwrap().params,
            json!({"agent": "codex"})
        );
    }

    #[test]
    fn a_follower_task_is_sent_as_the_task_and_a_cloud_ref_never_is() {
        let got = remote_start(&remote_req(Some("w1:7")), None).unwrap();
        assert_eq!(got.params["task"], "w1:7");
        assert_eq!(cloud_ref(&remote_req(Some("w1:7"))), None);
        let req = remote_req(Some("TM-12"));
        assert_eq!(cloud_ref(&req), Some("TM-12"));
        let got = remote_start(&req, Some(&cloud())).unwrap();
        assert!(got.params.get("task").is_none());
        assert_eq!(got.params["name"], "TM-12");
        assert_eq!(
            got.prompt.as_deref(),
            Some("Work on TM-12: Fix the [31m login flow\nhttps://tmgr.example/ws/tasks/9")
        );
    }

    #[test]
    fn the_cloud_prompt_has_no_control_characters_except_the_one_newline() {
        let p = cloud_prompt(&cloud());
        assert_eq!(p.matches('\n').count(), 1);
        assert!(!p.chars().any(|c| c.is_control() && c != '\n'));
        assert!(p.starts_with("Work on TM-12: Fix the"));
        let no_url = CloudTask {
            url: None,
            ..cloud()
        };
        assert!(!cloud_prompt(&no_url).contains('\n'));
    }

    #[test]
    fn a_typed_name_wins_and_a_long_key_is_capped_and_privileges_pass_through() {
        let mut named = remote_req(Some("TM-12"));
        named.name = Some("mine".into());
        named.bypass = true;
        named.no_sandbox = true;
        let got = remote_start(&named, Some(&cloud())).unwrap();
        assert_eq!(got.params["name"], "mine");
        assert_eq!(got.params["mode"], "bypass");
        assert_eq!(got.params["no_sandbox"], true);
        let long = CloudTask {
            key: "K".repeat(100),
            ..cloud()
        };
        let got = remote_start(&remote_req(Some("TM-1")), Some(&long)).unwrap();
        assert_eq!(got.params["name"].as_str().unwrap().chars().count(), 64);
    }

    #[test]
    fn only_agents_start_on_another_machine() {
        let mut shell = remote_req(None);
        shell.kind = SpawnKind::Shell;
        assert!(remote_start(&shell, None).is_err());
    }

    #[test]
    fn a_failed_remote_start_reopens_the_form_on_the_same_machine_with_the_reason() {
        use tmgr_runner::attach::{Machine, MachineState, ViewState};
        let mut v = ViewState::new(Vec::new(), "r");
        v.machines = vec![Machine {
            name: "spark".into(),
            state: MachineState::Online { latency_ms: 1 },
        }];
        v.open_new_session("/home/x".into(), installed_kinds(), "/home/x".into());
        let mut base = v.new_session.take().unwrap();
        base.set_host(1);
        base.task = "TM-12".into();
        let req = remote_req(Some("TM-12"));
        let again = dialog_for(&base, &req)
            .with_error("bypass-permissions is not allowed on this follower", None);
        assert_eq!(again.remote(), Some("spark"));
        assert_eq!(again.task, "TM-12");
        assert_eq!(again.folder, "/srv/app");
        assert_eq!(
            again.error.as_deref(),
            Some("bypass-permissions is not allowed on this follower")
        );
        v.reopen_new_session(again);
        assert_eq!(v.new_session.unwrap().remote(), Some("spark"));
    }

    fn pinned_req(bypass: bool, no_sandbox: bool) -> NewRequest {
        NewRequest {
            bypass,
            no_sandbox,
            pin: tmgr_runner::attach::FollowerPin::new("s3cret".into()),
            ..remote_req(None)
        }
    }

    #[test]
    fn the_pin_is_sent_only_with_a_privileged_start_and_never_in_debug() {
        let got = remote_start(&pinned_req(true, false), None).unwrap();
        assert_eq!(got.params["pin"], "s3cret");
        assert_eq!(got.params["mode"], "bypass");
        assert!(!format!("{got:?}").contains("s3cret"));
        let got = remote_start(&pinned_req(false, true), None).unwrap();
        assert_eq!(got.params["pin"], "s3cret");
        assert_eq!(got.params["no_sandbox"], true);
        let plain = remote_start(&pinned_req(false, false), None).unwrap();
        assert!(plain.params.get("pin").is_none());
        let unset = NewRequest {
            pin: None,
            ..pinned_req(true, false)
        };
        assert!(remote_start(&unset, None)
            .unwrap()
            .params
            .get("pin")
            .is_none());
    }

    fn auth_with(
        outcome: Outcome,
        seen: &mut Vec<String>,
    ) -> impl FnMut(&str) -> Result<Outcome> + '_ {
        move |reason| {
            seen.push(reason.to_string());
            Ok(outcome)
        }
    }

    #[test]
    fn a_denied_local_authentication_builds_no_start() {
        let mut seen = Vec::new();
        let e = prepare_remote(
            &pinned_req(true, false),
            None,
            false,
            &mut auth_with(Outcome::Denied, &mut seen),
        )
        .unwrap_err();
        assert_eq!(e.message, "local authentication was cancelled");
        assert_eq!(seen, ["start a bypass session on spark"]);
    }

    #[test]
    fn an_approved_or_unavailable_authentication_builds_the_start() {
        for outcome in [Outcome::Approved, Outcome::Unavailable] {
            let mut seen = Vec::new();
            let got = prepare_remote(
                &pinned_req(false, true),
                None,
                false,
                &mut auth_with(outcome, &mut seen),
            )
            .unwrap();
            assert_eq!(got.params["pin"], "s3cret");
            assert_eq!(seen, ["start a no-sandbox session on spark"]);
        }
    }

    #[test]
    fn a_privileged_remote_start_is_refused_inside_an_agent_session_without_asking() {
        let mut seen = Vec::new();
        let e = prepare_remote(
            &pinned_req(true, false),
            None,
            true,
            &mut auth_with(Outcome::Approved, &mut seen),
        )
        .unwrap_err();
        assert!(e.message.contains("agent session"), "{}", e.message);
        assert!(seen.is_empty());
    }

    #[test]
    fn an_unprivileged_remote_start_never_asks_for_authentication() {
        let mut seen = Vec::new();
        let got = prepare_remote(
            &remote_req(None),
            None,
            true,
            &mut auth_with(Outcome::Denied, &mut seen),
        );
        assert!(got.is_ok());
        assert!(seen.is_empty());
    }

    #[test]
    fn a_follower_pin_refusal_reopens_the_form_on_the_same_machine_with_the_reason() {
        use tmgr_runner::attach::{Machine, MachineState, ViewState};
        let mut v = ViewState::new(Vec::new(), "r");
        v.machines = vec![Machine {
            name: "spark".into(),
            state: MachineState::Online { latency_ms: 1 },
        }];
        v.open_new_session("/home/x".into(), installed_kinds(), "/home/x".into());
        let mut base = v.new_session.take().unwrap();
        base.set_host(1);
        let req = pinned_req(true, false);
        let why = "wrong follower PIN (3 tries left)";
        let mut flow = NewFlow::default();
        let id = flow.begin(dialog_for(&base, &req), None, Instant::now());
        let again = flow.finish(id).unwrap().with_error(why, None);
        assert_eq!(again.remote(), Some("spark"));
        assert_eq!(again.folder, "/srv/app");
        assert_eq!(again.error.as_deref(), Some(why));
        v.reopen_new_session(again);
        assert_eq!(v.new_session.unwrap().remote(), Some("spark"));
    }
}
