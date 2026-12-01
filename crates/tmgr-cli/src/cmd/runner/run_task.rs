use super::{attach, connect, emit, rerr, runner_config, Opts, PermissionMode, RunArgs};
use serde_json::{json, Value};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use tmgr_core::branch;
use tmgr_core::config::{self, Config};
use tmgr_core::error::{Error, Kind, Result};
use tmgr_core::local;
use tmgr_core::refs::{parse_task_ref, TaskRef as RefKind};
use tmgr_core::text::sanitize_line;
use tmgr_ipc::api::limits::MAX_BUNDLE;
use tmgr_ipc::api::{
    argv_sha256, caps, sha256_hex, BundleAuthor, BundleLaunch, BundlePersona, ExePin, NoSandbox,
    RunBundle, RunCreateReq, SessionInfo,
};
use tmgr_queue::source::{Candidate, LocalTasks};
use tmgr_queue::workdir;
use tmgr_runner::daemon;
use tmgr_session::mask::mask;

struct Plan {
    candidate: Candidate,
    persona: Option<String>,
    repo: String,
    clone: PathBuf,
    code: String,
    branch: String,
    chain_ok: bool,
}

fn record_path(code: &str, task_id: i64) -> Option<PathBuf> {
    tmgr_core::active::state_dir()
        .map(|d| d.join("task-runs").join(format!("{code}-{task_id}.json")))
}

fn remember(p: &Plan) -> Result<()> {
    let path = record_path(&p.code, p.candidate.task.task_id)
        .ok_or_else(|| Error::internal("no state directory for the run record"))?;
    let body = json!({ "repo": p.repo, "clone": p.clone, "branch": p.branch });
    if let Some(dir) = path.parent() {
        config::ensure_private_dir(dir)?;
    }
    config::write_atomic(&path, body.to_string().as_bytes(), 0o600)
}

fn record(p: &Plan) -> Option<(String, PathBuf, String)> {
    let text = std::fs::read_to_string(record_path(&p.code, p.candidate.task.task_id)?).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    Some((
        v["repo"].as_str()?.to_string(),
        PathBuf::from(v["clone"].as_str()?),
        v["branch"].as_str()?.to_string(),
    ))
}

fn recalled(p: &mut Plan) {
    if let Some((repo, clone, branch)) = record(p) {
        p.repo = repo;
        p.clone = clone;
        p.branch = branch;
    }
}

pub(super) fn launch_pin(
    profile: &str,
    model: Option<&str>,
    mode: &str,
) -> Result<(ExePin, String)> {
    let dir = tmgr_runner::profile::user_dir();
    let (set, _) = tmgr_runner::profile::ProfileSet::load(dir.as_deref());
    let p = set.lookup(profile).map_err(Error::usage)?;
    if !p.has_permission_modes() {
        return Err(Error::usage(format!(
            "profile {profile:?} has no [permission_modes] table; task runs need its {mode} entry"
        )));
    }
    let mode_args = p.permission_args(mode).map_err(Error::usage)?;
    let mut argv = p.approved_argv(model, mode_args).map_err(Error::usage)?;
    let exe = tmgr_queue::rules::resolve_exe(&argv[0]).map_err(Error::usage)?;
    let sha256 = tmgr_queue::rules::file_sha256(&exe)?;
    argv[0] = exe.to_string_lossy().into_owned();
    let digest = argv_sha256(&argv);
    Ok((
        ExePin {
            path: argv[0].clone(),
            sha256,
        },
        digest,
    ))
}

fn import_line(code: &str, reference: &str) -> String {
    format!(
        "{} --ws local:{code} run {} --fetch",
        super::bin(),
        shell_words::quote(reference)
    )
}

pub(super) fn local_code(ws: Option<&str>, cfg: &Config) -> Result<String> {
    let reference = ws
        .map(str::to_string)
        .or_else(|| cfg.default_workspace.clone());
    reference
        .as_deref()
        .and_then(local::local_code)
        .map(str::to_string)
        .ok_or_else(|| {
            Error::usage(
                "tmgr run starts tasks of local workspaces only (owner decision 16a.11); this is a cloud workspace",
            )
            .hint("pass --ws local:<code> for a task in a local workspace, or move the task to one first")
        })
}

fn task_id(tasks: &LocalTasks, reference: &str) -> Result<i64> {
    match parse_task_ref(reference)? {
        RefKind::Id(id) => i64::try_from(id).map_err(|_| Error::usage("invalid task reference")),
        RefKind::Key(key) => tasks
            .fetch(&format!("/api/tasks/by-key/{key}"))?
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| Error::not_found(format!("task {key} not found"))),
    }
}

fn repo_of(cwd: Option<&Path>, cfg: &Config, key: &str) -> Result<String> {
    let path = match (cwd, key.split_once('-')) {
        (Some(dir), _) => dir.to_path_buf(),
        (None, Some((code, _))) => cfg
            .projects
            .get(code)
            .or_else(|| {
                cfg.projects
                    .iter()
                    .find(|(c, _)| c.eq_ignore_ascii_case(code))
                    .map(|(_, p)| p)
            })
            .map(PathBuf::from)
            .ok_or_else(|| {
                Error::usage(format!("no repository is mapped to project {code}")).hint(format!(
                    "tmgr project map {code} <repo> or pass --cwd <repo>"
                ))
            })?,
        (None, None) => {
            return Err(
                Error::usage("the task has no project, so no repository is known")
                    .hint("pass --cwd <repo>"),
            )
        }
    };
    let repo = std::fs::canonicalize(&path)
        .map_err(|e| Error::usage(format!("repository {}: {e}", path.display())))?;
    if !repo.join(".git").is_dir() {
        return Err(Error::usage(format!(
            "{} is not the root of a git repository",
            repo.display()
        )));
    }
    repo.to_str()
        .map(str::to_string)
        .ok_or_else(|| Error::usage("the repository path is not valid UTF-8"))
}

fn plan(ws: Option<&str>, cwd: Option<&Path>, reference: &str) -> Result<Plan> {
    let cfg = Config::load(&config::config_dir()?)?;
    let code = local_code(ws, &cfg)?;
    let tasks = LocalTasks::open(&code, cfg.local_user_id)?;
    let id = task_id(&tasks, reference)?;
    let full = tasks.fetch(&format!("/api/tasks/{id}"))?;
    let persona = full
        .get("persona_assignees")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .cloned()
        .unwrap_or(Value::Null);
    let candidate = tasks.candidate(id, &persona)?;
    if candidate.key.starts_with('#') {
        return Err(
            Error::usage("the task has no key, so no branch name can be made")
                .hint("give the task a project in the local workspace"),
        );
    }
    let repo = repo_of(cwd, &cfg, &candidate.key)?;
    let branch = branch::render_template(
        cfg.branch_template(),
        &candidate.key,
        &branch::slug(&candidate.title),
    )?;
    let clone = workdir::run_clone_dir(&repo, &branch)
        .ok_or_else(|| Error::usage("the repository path has no parent directory"))?;
    Ok(Plan {
        code,
        persona: persona
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string),
        chain_ok: tasks.chain_ok(),
        candidate,
        repo,
        clone,
        branch,
    })
}

fn bundle(
    p: &Plan,
    profile: &str,
    model: Option<&str>,
    mode: &str,
    cwd: &str,
) -> Result<RunBundle> {
    let c = &p.candidate;
    let bundle = RunBundle {
        assignment: None,
        v: 1,
        task: c.task,
        title: c.title.clone(),
        body: c.body.clone(),
        author: BundleAuthor {
            kind: c.author.bundle_kind(),
            id: None,
        },
        comments: c.comments.clone(),
        pages: c.pages.clone(),
        persona: p.persona.as_ref().map(|name| BundlePersona {
            name: name.clone(),
            instructions_sha256: sha256_hex(c.persona_text.as_bytes()),
            id: None,
            instructions: None,
        }),
        context: Vec::new(),
        team: None,
        launch: BundleLaunch {
            profile: profile.to_string(),
            model: model.map(str::to_string),
            cwd: cwd.to_string(),
            permission_mode: Some(mode.to_string()),
        },
    };
    bundle.validate().map_err(Error::usage)?;
    if bundle.canonical().len() > MAX_BUNDLE {
        return Err(Error::usage(
            "the run bundle is larger than 1 MiB (task text and comments together)",
        ));
    }
    Ok(bundle)
}

fn summary(p: &Plan, profile: &str, mode: &str) -> String {
    let c = &p.candidate;
    let clone = p.clone.display().to_string();
    [
        format!("Task:    {} {}", c.key, sanitize_line(&c.title)),
        format!(
            "Author:  {}{}",
            c.author.name(),
            if p.chain_ok {
                ""
            } else {
                " (the edit journal does not verify)"
            }
        ),
        format!("Repo:    {}", sanitize_line(&p.repo)),
        format!("Clone:   {}", sanitize_line(&clone)),
        format!("Branch:  {}", p.branch),
        format!("Agent:   {} in {mode} mode", sanitize_line(profile)),
    ]
    .join("\n")
}

pub(super) struct Prepared {
    plan: Plan,
    reference: String,
    profile: String,
    mode: &'static str,
}

pub(super) struct Started {
    pub info: SessionInfo,
    pub cwd: String,
    pub fetch: String,
}

pub(super) fn prepare(
    ws: Option<&str>,
    cwd: Option<&Path>,
    reference: &str,
    profile: &str,
    mode: PermissionMode,
) -> Result<Prepared> {
    Ok(Prepared {
        plan: plan(ws, cwd, reference)?,
        reference: reference.to_string(),
        profile: profile.to_string(),
        mode: mode.as_str(),
    })
}

impl Prepared {
    pub(super) fn summary(&self) -> String {
        summary(&self.plan, &self.profile, self.mode)
    }
}

pub(super) struct Launch<'a> {
    pub model: Option<&'a str>,
    pub name: Option<&'a str>,
    pub base: Option<&'a str>,
    pub size: (u16, u16),
}

fn create_request(
    plan: &Plan,
    l: &Launch,
    cwd: String,
    bundle: RunBundle,
    via_repo: bool,
    (exe_pin, argv_digest): (ExePin, String),
    (profile, mode, no_sandbox): (&str, &str, Option<NoSandbox>),
) -> RunCreateReq {
    let (cols, rows) = l.size;
    let sha = bundle.sha256();
    RunCreateReq {
        manager: false,
        team: None,
        finish_marker: false,
        parent_session: None,
        spawn_card: None,
        prompt: None,
        clones: Vec::new(),
        profile: profile.to_string(),
        task: Some(plan.candidate.task),
        cwd,
        name: Some(
            l.name
                .map(str::to_string)
                .unwrap_or_else(|| plan.candidate.key.clone()),
        ),
        model: l.model.map(str::to_string),
        cols,
        rows,
        bundle: Some(bundle),
        bundle_sha256: Some(sha),
        cwd_pin: None,
        origin: None,
        permission_mode: Some(mode.to_string()),
        start_key: None,
        clone_of: Some(plan.repo.clone()),
        trust_cwd: None,
        trust_via_repo: via_repo.then_some(true),
        agent_work: true,
        cloud: None,
        unattended: false,
        exe_pin: Some(exe_pin),
        argv_sha256: Some(argv_digest),
        no_sandbox,
        external_resume: None,
        permission_cards: false,
        checkpoints: false,
    }
}

pub(super) fn mark_in(homes: &Path, clone: &Path, repo: &str) -> Result<()> {
    tmgr_runner::clone::mark_task_clone(homes, clone, Path::new(repo)).map_err(|e| {
        Error::internal(format!(
            "cannot record {} as a task clone: {e}",
            clone.display()
        ))
    })
}

pub(super) fn homes() -> Result<PathBuf> {
    tmgr_ipc::dirs::homes_dir()
        .map_err(|e| Error::internal(format!("the runner homes folder is unavailable: {e}")))
}

pub(super) fn mark_task_clone(clone: &Path, repo: &str) -> Result<()> {
    mark_in(&homes()?, clone, repo)
}

pub(super) fn mark_or_remove(fresh: &Path, mark: impl FnOnce() -> Result<()>) -> Result<()> {
    let done = mark();
    if done.is_err() {
        let _ = std::fs::remove_dir_all(fresh);
    }
    done
}

pub(super) fn execute(p: &Prepared, l: &Launch) -> Result<Started> {
    execute_with(p, l, false)
}

fn execute_with(p: &Prepared, l: &Launch, no_sandbox: bool) -> Result<Started> {
    let profile = p.profile.as_str();
    let mode = p.mode;
    let reference = p.reference.as_str();
    let plan = &p.plan;
    if !no_sandbox {
        super::ops::login_preflight(profile)?;
    }
    let (exe_pin, argv_digest) = launch_pin(profile, l.model, mode)?;
    let earlier = record(plan)
        .map(|(_, clone, _)| clone)
        .filter(|clone| clone.exists());
    if let Some(taken) = earlier
        .as_ref()
        .or(Some(&plan.clone).filter(|c| c.exists()))
    {
        return Err(Error::new(
            Kind::Conflict,
            format!("{} already exists", taken.display()),
        )
        .hint(format!(
            "bring its branch in with `{}`, then remove the folder and run again",
            import_line(&plan.code, reference)
        )));
    }
    remember(plan)?;
    workdir::prepare_clone(&plan.repo, &plan.clone, &plan.branch, l.base)?;
    mark_or_remove(&plan.clone, || mark_task_clone(&plan.clone, &plan.repo))?;
    let cwd = std::fs::canonicalize(&plan.clone)
        .map_err(|e| Error::internal(format!("clone {}: {e}", plan.clone.display())))?
        .to_string_lossy()
        .into_owned();
    let bundle = bundle(plan, profile, l.model, mode, &cwd)?;
    create(
        p,
        l,
        cwd,
        bundle,
        (exe_pin, argv_digest),
        (no_sandbox, None),
    )
}

fn create(
    p: &Prepared,
    l: &Launch,
    cwd: String,
    bundle: RunBundle,
    (exe_pin, argv_digest): (ExePin, String),
    (no_sandbox, parent): (bool, Option<&str>),
) -> Result<Started> {
    let profile = p.profile.as_str();
    let mode = p.mode;
    let reference = p.reference.as_str();
    let plan = &p.plan;
    let cfg = runner_config()?;
    daemon::start_background(&cfg).map_err(rerr)?;
    let mut client = connect(&cfg)?;
    let have = &client.welcome().caps;
    super::privilege::check_caps(have, mode == "bypass", no_sandbox)?;
    if [caps::EXE_PIN_V1, caps::ARGV_PIN_V1]
        .iter()
        .any(|c| !have.iter().any(|h| h == c))
    {
        return Err(Error::new(
            Kind::Conflict,
            "the running runner is older than this tmgr and cannot check the agent's command line",
        )
        .hint(format!("{0} runner restart", super::bin())));
    }
    let via_repo = have.iter().any(|h| h == caps::TRUST_VIA_REPO_V1)
        && !tmgr_link::privileged::RUN_ENV
            .iter()
            .any(|k| std::env::var_os(k).is_some());
    let mut request = create_request(
        &p.plan,
        l,
        cwd.clone(),
        bundle,
        via_repo,
        (exe_pin, argv_digest),
        (profile, mode, super::privilege::request(no_sandbox)),
    );
    request.parent_session = parent.map(str::to_string);
    let info = client.create_run(request).map_err(rerr)?;
    Ok(Started {
        info,
        cwd,
        fetch: import_line(&plan.code, reference),
    })
}

pub(super) struct SwitchPlan {
    p: Prepared,
    no_sandbox: bool,
    cwd: String,
    pins: (ExePin, String),
    bundle: RunBundle,
}

impl SwitchPlan {
    pub(super) fn task(&self) -> tmgr_ipc::api::TaskRef {
        self.p.plan.candidate.task
    }
}

const ORIGINAL_BODY_CAP: usize = 6000;
const NOTE_BUDGET: usize = 40_000;

fn continued(b: &mut RunBundle, note: &str) {
    let original: String = mask(&b.body).chars().take(ORIGINAL_BODY_CAP).collect();
    b.title = format!("Continue: {}", mask(&b.title));
    b.body = format!("{note}\n\n## Original task\n{original}");
}

pub(super) fn plan_switch(
    mut p: Prepared,
    l: &Launch,
    old_cwd: &str,
    no_sandbox: bool,
) -> Result<SwitchPlan> {
    recalled(&mut p.plan);
    let profile = p.profile.clone();
    let mode = p.mode;
    if !no_sandbox {
        super::ops::login_preflight(&profile)?;
    }
    let pins = launch_pin(&profile, l.model, mode)?;
    let gone =
        || Error::not_found("the clone of this task is gone, so there is no folder to continue in");
    let clone = std::fs::canonicalize(&p.plan.clone).map_err(|_| gone())?;
    let cwd = std::fs::canonicalize(old_cwd).map_err(|_| gone())?;
    if clone != cwd {
        return Err(Error::new(
            Kind::Conflict,
            "the session does not run in the clone of its task, so it cannot be switched",
        ));
    }
    let cwd = cwd
        .to_str()
        .ok_or_else(|| Error::usage("the folder of the session is not valid text"))?
        .to_string();
    let bundle = bundle(&p.plan, &profile, l.model, mode, &cwd)?;
    let mut probe = bundle.clone();
    continued(&mut probe, &"x".repeat(NOTE_BUDGET));
    probe.validate().map_err(Error::usage)?;
    if probe.canonical().len() > MAX_BUNDLE {
        return Err(Error::usage(
            "the task is too large to carry a handoff note in the run bundle",
        ));
    }
    Ok(SwitchPlan {
        p,
        no_sandbox,
        cwd,
        pins,
        bundle,
    })
}

pub(super) fn start_switch(
    mut plan: SwitchPlan,
    l: &Launch,
    (old_id, note): (&str, &str),
) -> Result<Started> {
    let note: String = note.chars().take(NOTE_BUDGET).collect();
    continued(&mut plan.bundle, &note);
    plan.bundle.validate().map_err(Error::usage)?;
    create(
        &plan.p,
        l,
        plan.cwd,
        plan.bundle,
        plan.pins,
        (plan.no_sandbox, Some(old_id)),
    )
}

pub fn run(o: &Opts, a: &RunArgs, reference: &str) -> Result<i32> {
    let profile = a
        .agent
        .clone()
        .ok_or_else(|| Error::usage("pass --agent <profile> to run a task"))?;
    let local = local_code(o.ws.as_deref(), &Config::load(&config::config_dir()?)?).is_ok();
    if !local {
        return super::cloud::run(o, a, reference);
    }
    let p = prepare(
        o.ws.as_deref(),
        a.cwd.as_deref(),
        reference,
        &profile,
        a.mode.unwrap_or(PermissionMode::Ask),
    )?;
    if !o.json && !o.quiet {
        eprintln!("{}", p.summary());
    }
    let bypass = a.mode == Some(PermissionMode::Bypass);
    if !super::privilege::confirm(bypass, a.no_sandbox, false, a.yes)? {
        crate::interact::confirm("Start this run?", true, a.yes)?;
    }
    let Started { info, cwd, fetch } = execute_with(
        &p,
        &Launch {
            model: a.model.as_deref(),
            name: a.name.as_deref(),
            base: a.base.as_deref(),
            size: super::ops::terminal_size(),
        },
        a.no_sandbox,
    )?;
    let cfg = runner_config()?;
    super::checkpoints::enable_new(&mut connect(&cfg)?, &info.id, a.checkpoints_flag())?;
    if !a.no_attach && !o.json && std::io::stdout().is_terminal() {
        eprintln!(
            "The agent's commits stay in its clone; bring its branch into your repository with:\n  {fetch}"
        );
        let code = attach::run(&cfg, &info.id)?;
        eprintln!("To bring the agent's branch into your repository:\n  {fetch}");
        return Ok(code);
    }
    let bin = super::bin();
    let human = format!(
        "started {} ({}) in {}\nattach with: {bin} attach {}\nto bring the agent's branch into your repository:\n  {fetch}",
        sanitize_line(&info.name),
        info.id,
        sanitize_line(&cwd),
        info.id
    );
    Ok(emit(
        o,
        json!({
            "session": info,
            "repo": p.plan.repo,
            "clone": cwd,
            "branch": p.plan.branch,
            "author": p.plan.candidate.author.name(),
            "fetch": fetch,
        }),
        human,
    ))
}

pub fn fetch(o: &Opts, a: &RunArgs, reference: &str) -> Result<i32> {
    let mut p = plan(o.ws.as_deref(), a.cwd.as_deref(), reference)?;
    recalled(&mut p);
    if !p.clone.is_dir() {
        return Err(Error::not_found(format!(
            "there is no clone at {}",
            p.clone.display()
        )));
    }
    let sha = workdir::import_branch(&p.repo, &p.clone, &p.branch)?;
    let human = format!(
        "{} is now at {} in {}",
        p.branch,
        &sha[..12],
        sanitize_line(&p.repo)
    );
    Ok(emit(
        o,
        json!({ "repo": p.repo, "clone": p.clone, "branch": p.branch, "commit": sha }),
        human,
    ))
}

#[cfg(test)]
pub(super) fn sample() -> Prepared {
    Prepared {
        plan: tests::plan(),
        reference: "TM-7".into(),
        profile: "claude-code".into(),
        mode: "ask",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tmgr_ipc::api::TaskRef;
    use tmgr_queue::source::Author;

    pub(super) fn plan() -> Plan {
        Plan {
            candidate: Candidate {
                task: TaskRef {
                    workspace_id: 1,
                    task_id: 7,
                },
                key: "TM-7".into(),
                title: "t".into(),
                body: "b".into(),
                author: Author::Human,
                comments: Vec::new(),
                pages: Vec::new(),
                context_tainted: false,
                persona_text: String::new(),
                cloud: None,
            },
            persona: None,
            repo: "/r".into(),
            clone: PathBuf::from("/r-worktrees/x"),
            code: "loc".into(),
            branch: "tm-7".into(),
            chain_ok: true,
        }
    }

    fn pins() -> (ExePin, String) {
        (
            ExePin {
                path: "/bin/agent".into(),
                sha256: "ab".into(),
            },
            "cd".into(),
        )
    }

    fn launch<'a>(name: Option<&'a str>) -> Launch<'a> {
        Launch {
            model: None,
            name,
            base: None,
            size: (100, 30),
        }
    }

    #[test]
    fn a_marker_that_cannot_be_written_fails_and_the_fresh_clone_is_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let clone = root.join("clone");
        std::fs::create_dir(&clone).unwrap();
        let homes = root.join("homes-file");
        std::fs::write(&homes, "x").unwrap();
        let err = mark_or_remove(&clone, || mark_in(&homes, &clone, "/r")).unwrap_err();
        assert!(err.to_string().contains("task clone"), "{err}");
        assert!(!clone.exists());
    }

    #[test]
    fn a_written_marker_keeps_the_clone() {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let (clone, repo, homes) = (root.join("clone"), root.join("repo"), root.join("homes"));
        for d in [&clone, &repo, &homes] {
            std::fs::create_dir(d).unwrap();
        }
        mark_or_remove(&clone, || mark_in(&homes, &clone, repo.to_str().unwrap())).unwrap();
        assert!(tmgr_runner::clone::is_marked_clone(&homes, &clone));
    }

    #[test]
    fn a_task_run_is_recorded_as_agent_work_in_the_task_clone() {
        let p = plan();
        let b = bundle(&p, "claude-code", None, "ask", "/c").unwrap();
        let sha = b.sha256();
        let req = create_request(
            &p,
            &launch(None),
            "/c".into(),
            b,
            false,
            pins(),
            ("claude-code", "ask", None),
        );
        assert!(req.agent_work);
        assert_eq!(req.task, Some(p.candidate.task));
        assert_eq!(req.permission_mode.as_deref(), Some("ask"));
        assert_eq!(req.clone_of.as_deref(), Some("/r"));
        assert_eq!(req.cwd, "/c");
        assert_eq!(req.name.as_deref(), Some("TM-7"));
        assert_eq!(req.bundle_sha256.as_deref(), Some(sha.as_str()));
        assert_eq!((req.cols, req.rows), (100, 30));
        assert!(req.exe_pin.is_some() && req.argv_sha256.is_some());
        assert_eq!(req.trust_via_repo, None);
        assert!(!req.unattended && req.cloud.is_none() && req.cwd_pin.is_none());
    }

    #[test]
    fn a_given_name_wins_and_trust_via_repo_follows_the_runner() {
        let p = plan();
        let b = bundle(&p, "claude-code", None, "ask", "/c").unwrap();
        let req = create_request(
            &p,
            &launch(Some("mine")),
            "/c".into(),
            b,
            true,
            pins(),
            ("claude-code", "ask", None),
        );
        assert_eq!(req.name.as_deref(), Some("mine"));
        assert_eq!(req.trust_via_repo, Some(true));
    }

    #[test]
    fn bypass_and_no_sandbox_reach_the_run_request() {
        let p = plan();
        let b = bundle(&p, "claude-code", None, "bypass", "/c").unwrap();
        let env = NoSandbox {
            env: [("PATH".to_string(), "/bin".to_string())].into(),
        };
        let req = create_request(
            &p,
            &launch(None),
            "/c".into(),
            b,
            false,
            pins(),
            ("claude-code", "bypass", Some(env.clone())),
        );
        assert_eq!(req.permission_mode.as_deref(), Some("bypass"));
        assert_eq!(req.no_sandbox, Some(env));
    }
}
