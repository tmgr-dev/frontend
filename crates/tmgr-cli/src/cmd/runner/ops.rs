use super::{
    attach, connect, emit, is_down, rerr, runner_config, ObjectsCmd, Opts, RunArgs, RunnerCmd,
};
use super::{
    observe, remote, AgentsArgs, AgentsCmd, AttachArgs, AutoMode, HaltArgs, RenameArgs, ResumeArgs,
    RmArgs, RunnerCommands, SendArgs,
};
use crate::out::table;
use serde_json::json;
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};
use tmgr_core::config::{self, Config};
use tmgr_core::error::{Error, Kind, Result};
use tmgr_ipc::api::{CandidateInfo, CreateReq, RestoredRun, RunCreateReq, SessionInfo, StateKind};
use tmgr_runner::client::Client;
use tmgr_runner::daemon::{self, RunnerConfig};
use tmgr_runner::exe;
use tmgr_runner::login;
use tmgr_runner::profile::{self, ProfileSet};
use tmgr_runner::restore;
use tmgr_runner::resume::valid_resume_id;
use tmgr_runner::sanitize::sanitize_text;
use tmgr_runner::seedguard;
use tmgr_runner::wire::now_ms;

pub fn dispatch(o: &Opts, cmd: &RunnerCommands) -> Result<i32> {
    match cmd {
        RunnerCommands::Runner { command } => match command {
            RunnerCmd::Start => start(o),
            RunnerCmd::Stop => stop(o),
            RunnerCmd::Restart(a) => super::restart::run(o, a.force, a.if_running),
            RunnerCmd::Status => status(o),
            RunnerCmd::InstallService(a) => super::service::install(o, a.install),
            RunnerCmd::UninstallService => super::service::uninstall(o),
            RunnerCmd::Trust(a) => super::trusted::trust(o, &a.dir, a.tree),
            RunnerCmd::Untrust(a) => super::trusted::untrust(o, &a.dir),
            RunnerCmd::Trusted => super::trusted::list(o),
            RunnerCmd::Objects { command } => match command {
                ObjectsCmd::Allow(a) => super::objects::allow(o, &a.dir),
                ObjectsCmd::Deny(a) => super::objects::deny(o, &a.dir),
                ObjectsCmd::List => super::objects::list(o),
                ObjectsCmd::Check(a) => super::objects::check(o, &a.dir),
            },
            RunnerCmd::Allow(a) => super::allow::allow(
                o,
                &a.workspace,
                a.lifetime,
                a.require_signed_rules,
                a.require_signed_persona,
            ),
            RunnerCmd::Disallow(a) => super::allow::disallow(o, &a.workspace),
            RunnerCmd::Allowed => super::allow::allowed(o),
            RunnerCmd::Bind(a) => super::bind::bind(o, &a.target, &a.path),
            RunnerCmd::Unbind(a) => super::bind::unbind(o, &a.target),
            RunnerCmd::List => super::bind::list(o),
            RunnerCmd::Import(a) => super::session_wt::import(o, &a.target),
            RunnerCmd::Gc(a) => super::gc::run(o, a.dry_run),
            RunnerCmd::Serve => serve(),
            RunnerCmd::Watch(a) => super::watch::run(&a.dir, &a.cmd),
            RunnerCmd::GitDiff(a) => super::attach_git::diff_in_pane(&a.dir, a.pager.as_deref()),
        },
        RunnerCommands::Run(a) => match (&a.on, &a.task) {
            (Some(link), _) => remote::run(o, link, a),
            (None, Some(task)) if a.fetch => super::run_task::fetch(o, a, task),
            (None, Some(task)) if a.publish => super::cloud::publish_cmd(o, task),
            (None, Some(task)) if a.review && a.push => super::gate::push(o, task),
            (None, Some(task)) if a.review && a.drop => super::gate::drop_held(o, task),
            (None, Some(task)) if a.review => super::gate::review(o, task),
            (None, Some(task)) => super::run_task::run(o, a, task),
            (None, None) => run(o, a),
        },
        RunnerCommands::Agents(AgentsArgs {
            command: Some(AgentsCmd::Watch),
            ..
        }) => observe::watch(o),
        RunnerCommands::Agents(AgentsArgs {
            command: Some(AgentsCmd::Login { profile, replace }),
            ..
        }) => agent_login(o, profile, *replace),
        RunnerCommands::Agents(AgentsArgs {
            command: Some(AgentsCmd::Logout { profile }),
            ..
        }) => agent_logout(o, profile),
        RunnerCommands::Agents(AgentsArgs {
            command:
                Some(AgentsCmd::Sync {
                    profile,
                    discard,
                    auto,
                }),
            ..
        }) => agent_sync(o, profile, *discard, *auto),
        RunnerCommands::Agents(AgentsArgs {
            command: Some(AgentsCmd::Log { session }),
            ..
        }) => work_log(o, session),
        RunnerCommands::Agents(AgentsArgs {
            command: Some(AgentsCmd::Restore { session, discard }),
            ..
        }) => super::restore::run(o, session.as_deref(), *discard),
        RunnerCommands::Agents(AgentsArgs {
            command:
                Some(AgentsCmd::Bundle {
                    task,
                    agent,
                    model,
                    cwd,
                    mode,
                }),
            ..
        }) => super::local::bundle_cmd(o, task, agent, model.as_deref(), cwd, *mode),
        RunnerCommands::Agents(a) => match &a.host {
            Some(link) => remote::agents(o, link),
            None => agents(o),
        },
        RunnerCommands::Attach(a) => match &a.on {
            Some(link) => remote::attach(link, a),
            None => attach_cmd(a),
        },
        RunnerCommands::Send(a) => match a.wait {
            Some(w) => observe::send_wait(o, a, w),
            None => send(o, a),
        },
        RunnerCommands::Peek(a) => observe::peek(o, a),
        RunnerCommands::Halt(a) => match &a.on {
            Some(link) => remote::halt(o, link, a),
            None => halt(o, a),
        },
        RunnerCommands::Rm(a) => rm(o, a),
        RunnerCommands::Resume(a) => resume(o, a),
        RunnerCommands::Rename(a) => rename(o, a),
        RunnerCommands::SwitchAgent(a) => super::switch::switch(o, a),
        RunnerCommands::Session {
            command: super::SessionCmd::Summary(a),
        } => super::attach_summary::print_summary(o, &a.session, a.plain),
        RunnerCommands::Session {
            command: super::SessionCmd::Export(a),
        } => super::attach_export_cmd::run(o, a),
        RunnerCommands::Session {
            command: super::SessionCmd::List(a),
        } => super::session_list::run(o, a),
        RunnerCommands::Session {
            command: super::SessionCmd::Read(_),
        } => unreachable!("handled before the session starts"),
        RunnerCommands::Manager { command } => super::manager::run(o, command),
    }
}

pub(super) fn clean(s: &str) -> String {
    sanitize_text(s).into_owned()
}

fn serve() -> Result<i32> {
    let mut cfg = runner_config()?;
    if std::env::var_os(daemon::ENV_CLEAN).is_none() {
        use std::os::unix::process::CommandExt;
        let err = std::process::Command::new(&cfg.self_exe)
            .args(std::env::args_os().skip(1))
            .env_clear()
            .envs(daemon::daemon_env())
            .env(daemon::ENV_CLEAN, "1")
            .exec();
        return Err(Error::internal(format!("runner: {err}")));
    }
    cfg.relay = Some(crate::cmd::chat::transport::factory());
    cfg.pin_check = Some(std::sync::Arc::new(|pin| {
        let paths = tmgr_link::store::Paths::from_env().map_err(|e| e.to_string())?;
        tmgr_link::pin::verify_strong(&paths, pin)
            .map(|v| match v {
                tmgr_link::pin::Verdict::Ok => daemon::PinVerdict::Ok,
                tmgr_link::pin::Verdict::Wrong { left } => daemon::PinVerdict::Wrong { left },
                tmgr_link::pin::Verdict::Locked => daemon::PinVerdict::Locked,
                tmgr_link::pin::Verdict::Unset => daemon::PinVerdict::Unset,
                tmgr_link::pin::Verdict::TooShort => daemon::PinVerdict::TooShort,
            })
            .map_err(|e| e.to_string())
    }));
    daemon::serve(cfg).map_err(|e| Error::internal(format!("runner: {e}")))?;
    Ok(0)
}

fn start(o: &Opts) -> Result<i32> {
    let cfg = runner_config()?;
    let pid = daemon::start_background(&cfg).map_err(rerr)?;
    Ok(emit(
        o,
        json!({"pid": pid}),
        format!("runner is up (pid {pid})"),
    ))
}

fn stop(o: &Opts) -> Result<i32> {
    let cfg = runner_config()?;
    let mut c = match Client::connect(&cfg.dir) {
        Ok(c) => c,
        Err(e) if is_down(&e) => {
            return Ok(emit(o, json!({"stopped": false}), "runner is not running"))
        }
        Err(e) => return Err(rerr(e)),
    };
    let sessions = c.status().map_or(0, |st| st.sessions);
    c.stop_with("cli:runner-stop", "manual-stop")
        .map_err(rerr)?;
    let warning = super::restart::real_stop_warning(sessions);
    let mut human = "runner stopped".to_string();
    if let Some(w) = &warning {
        human.push_str(&format!("\nwarning: {w}"));
    }
    Ok(emit(
        o,
        json!({"stopped": true, "warnings": warning.into_iter().collect::<Vec<_>>()}),
        human,
    ))
}

fn status(o: &Opts) -> Result<i32> {
    let cfg = runner_config()?;
    let st = connect(&cfg)?.status().map_err(rerr)?;
    let (data, human) = status_report(&st, env!("CARGO_PKG_VERSION"), &super::bin())?;
    Ok(emit(o, data, human))
}

fn status_report(
    st: &tmgr_ipc::api::StatusInfo,
    installed: &str,
    bin: &str,
) -> Result<(serde_json::Value, String)> {
    let behind = super::restart::is_behind(&st.version, installed);
    let mut human = format!(
        "runner is up (pid {}, version {}, up {}, {} session{})",
        st.pid,
        clean(&st.version),
        span(st.uptime_s),
        st.sessions,
        if st.sessions == 1 { "" } else { "s" }
    );
    if behind {
        human.push_str(&format!(
            "\nthe runner is older than this tmgr ({installed}); run `{bin} runner restart`"
        ));
    }
    let mut data = serde_json::to_value(st).map_err(|e| Error::internal(e.to_string()))?;
    data["version_behind"] = json!(behind);
    Ok((data, human))
}

pub(super) fn resolve_exe(name: &str) -> Result<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let base = std::env::current_dir().ok();
    exe::resolve_exe(name, &path, base.as_deref())
        .map(|p| p.display().to_string())
        .map_err(Error::not_found)
}

pub(super) fn terminal_size() -> (u16, u16) {
    if std::io::stdout().is_terminal() {
        if let Ok(size) = ratatui::crossterm::terminal::size() {
            return size;
        }
    }
    (120, 40)
}

pub(super) fn run_create_req(
    argv: Vec<String>,
    cwd: String,
    name: Option<String>,
    cols: u16,
    rows: u16,
) -> CreateReq {
    CreateReq {
        argv,
        cwd,
        name,
        profile: None,
        cols,
        rows,
        env_pass: Vec::new(),
        task: None,
    }
}

pub(super) fn run_create_run(
    profile: String,
    cwd: String,
    name: Option<String>,
    model: Option<String>,
    (cols, rows): (u16, u16),
    trust: bool,
) -> RunCreateReq {
    RunCreateReq {
        manager: false,
        team: None,
        finish_marker: false,
        parent_session: None,
        spawn_card: None,
        prompt: None,
        clones: Vec::new(),
        profile,
        task: None,
        cwd,
        name,
        model,
        cols,
        rows,
        bundle: None,
        bundle_sha256: None,
        cwd_pin: None,
        origin: None,
        permission_mode: None,
        start_key: None,
        clone_of: None,
        trust_cwd: trust.then_some(true),
        trust_via_repo: None,
        agent_work: false,
        cloud: None,
        unattended: false,
        exe_pin: None,
        argv_sha256: None,
        no_sandbox: None,
        external_resume: None,
        permission_cards: false,
        checkpoints: false,
    }
}

pub(super) fn elevated(
    mut req: RunCreateReq,
    mode: Option<super::PermissionMode>,
    no_sandbox: bool,
) -> RunCreateReq {
    req.permission_mode = mode.map(|m| m.as_str().to_string());
    req.no_sandbox = super::privilege::request(no_sandbox);
    req
}

fn cards_choice(
    on: bool,
    off: bool,
    config: Option<bool>,
    agent: &str,
    bypass: bool,
) -> (bool, bool) {
    if off {
        return (false, false);
    }
    if on {
        return (true, true);
    }
    match config {
        Some(v) => (v && !bypass, v && !bypass),
        None => (
            tmgr_runner::permit_hook::supported_profile(agent) && !bypass,
            false,
        ),
    }
}

fn run(o: &Opts, a: &RunArgs) -> Result<i32> {
    if a.trust && !(crate::interact::is_interactive() && std::io::stdout().is_terminal()) {
        return Err(Error::usage("--trust needs an interactive terminal")
            .hint("run it yourself in a terminal; it is never accepted from scripts or agents"));
    }
    let cwd = match &a.cwd {
        Some(p) => std::path::absolute(p),
        None => std::env::current_dir(),
    }
    .map_err(|e| Error::usage(format!("bad --cwd: {e}")))?;
    let cwd_str = cwd.display().to_string();
    let (cols, rows) = terminal_size();
    let raw = match &a.agent_cmd {
        Some(line) => {
            let mut argv = shell_words::split(line)
                .map_err(|e| Error::usage(format!("cannot parse --agent-cmd: {e}")))?;
            if argv.is_empty() {
                return Err(Error::usage("--agent-cmd is empty"));
            }
            argv[0] = resolve_exe(&argv[0])?;
            Some(argv)
        }
        None => None,
    };
    if !o.json && !o.quiet {
        match &raw {
            Some(argv) => eprintln!(
                "starting {} in {}",
                clean(&argv[0]),
                clean(&cwd.display().to_string())
            ),
            None => eprintln!(
                "starting agent {} in {}",
                clean(a.agent.as_deref().unwrap_or_default()),
                clean(&cwd.display().to_string())
            ),
        }
    }
    let bypass = a.mode == Some(super::PermissionMode::Bypass);
    if raw.is_none() {
        super::privilege::confirm(bypass, a.no_sandbox, false, false)?;
        if !a.no_sandbox {
            login_preflight(a.agent.as_deref().unwrap_or_default())?;
        }
    }
    let cfg = runner_config()?;
    daemon::start_background(&cfg).map_err(rerr)?;
    if !o.json && !o.quiet {
        for line in candidate_lines(&cfg) {
            eprintln!("{line}");
        }
    }
    let mut client = connect(&cfg)?;
    super::privilege::check_caps(&client.welcome().caps, bypass, a.no_sandbox)?;
    let info = match raw {
        Some(argv) => client.create(run_create_req(argv, cwd_str, a.name.clone(), cols, rows)),
        None => {
            let mut req = run_create_run(
                a.agent.clone().unwrap_or_default(),
                cwd_str,
                a.name.clone(),
                a.model.clone(),
                (cols, rows),
                a.trust,
            );
            let mut made = None;
            if super::session_wt::wanted(a.worktree, a.no_worktree, a.trust, a.no_sandbox, &cwd) {
                let taken: Vec<String> = client
                    .list()
                    .map_err(rerr)?
                    .into_iter()
                    .map(|s| s.name)
                    .collect();
                let caps = client.welcome().caps.clone();
                let sc = super::session_wt::start(&mut req, &taken, &caps).map_err(|e| {
                    Error::usage(e).hint(format!(
                        "run it in a git repository, or pass --no-worktree to start in {}",
                        clean(&cwd.display().to_string())
                    ))
                })?;
                if !o.json && !o.quiet {
                    eprintln!("{}", super::session_wt::started_note(&sc, &cwd));
                }
                made = Some(sc);
            }
            let cfg_cards = config::config_dir()
                .ok()
                .and_then(|d| Config::load(&d).ok())
                .and_then(|c| c.attach.permission_cards);
            let (cards, explicit) = cards_choice(
                a.permission_cards,
                a.no_permission_cards,
                cfg_cards,
                a.agent.as_deref().unwrap_or_default(),
                bypass,
            );
            req.permission_cards = cards;
            if cards && !explicit && !super::privilege::has_cards_cap(&client.welcome().caps) {
                req.permission_cards = false;
                if !o.json && !o.quiet {
                    eprintln!("approvals are off: the running runner is older than this tmgr");
                }
            }
            super::privilege::check_cards_cap(&client.welcome().caps, req.permission_cards)?;
            let started = client.create_run(elevated(req, a.mode, a.no_sandbox));
            if let (Err(_), Some(sc)) = (&started, &made) {
                tmgr_runner::sessionwt::abandon(sc);
            }
            started
        }
    }
    .map_err(rerr)?;
    super::checkpoints::enable_new(&mut client, &info.id, a.checkpoints_flag())?;
    if !a.no_attach && !o.json && std::io::stdout().is_terminal() {
        return attach::run(&cfg, &info.id);
    }
    let bin = super::bin();
    let human = format!(
        "started {} ({}); attach with: {bin} attach {}",
        clean(&info.name),
        clean(&info.id),
        clean(&info.id)
    );
    Ok(emit(o, &info, human))
}

pub(super) fn list_or_empty(cfg: &RunnerConfig) -> Result<Vec<SessionInfo>> {
    match Client::connect(&cfg.dir) {
        Ok(mut c) => c.list().map_err(rerr),
        Err(e) if is_down(&e) => Ok(Vec::new()),
        Err(e) => Err(rerr(e)),
    }
}

pub(super) fn list_agents_json() -> Result<serde_json::Value> {
    let cfg = runner_config()?;
    let sessions = list_or_empty(&cfg)?;
    let origins = tmgr_link::store::Paths::from_env()
        .map(|p| tmgr_link::ownership::origin_labels(&p))
        .unwrap_or_default();
    let count = |k: &[StateKind]| {
        sessions
            .iter()
            .filter(|s| k.contains(&s.state.kind))
            .count()
    };
    let summary = json!({
        "working": count(&[StateKind::Working, StateKind::Starting]),
        "waiting": count(&[StateKind::Waiting]),
        "blocked": count(&[StateKind::Blocked]),
        "exited": count(&[StateKind::Exited]),
    });
    let tagged: Vec<serde_json::Value> = sessions
        .iter()
        .map(|s| {
            let mut v = serde_json::to_value(s).unwrap_or_default();
            if let (Some(origin), Some(m)) = (origins.get(&s.id), v.as_object_mut()) {
                m.insert("origin".into(), json!(origin));
            }
            if let Some(m) = v.as_object_mut() {
                m.insert(
                    "unrestricted".into(),
                    json!(super::manager::is_unrestricted(s)),
                );
            }
            v
        })
        .collect();
    Ok(json!({"sessions": tagged, "summary": summary}))
}

pub fn span(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs % 86400 / 3600, secs % 3600 / 60);
    match (d, h, m) {
        (0, 0, 0) => format!("{secs}s"),
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m:02}m"),
        (d, h, _) => format!("{d}d {h:02}h"),
    }
}

fn state_label(s: &SessionInfo) -> &'static str {
    match s.state.kind {
        StateKind::Starting => "starting",
        StateKind::Working => "working",
        StateKind::Waiting => "waiting",
        StateKind::Blocked => "blocked",
        StateKind::Exited if s.state.exit_code == Some(0) => "exited",
        StateKind::Exited => "failed",
    }
}

fn badge(s: &SessionInfo) -> char {
    match s.state.kind {
        StateKind::Working => '●',
        StateKind::Waiting => '◌',
        StateKind::Blocked => '◆',
        StateKind::Exited if s.state.exit_code == Some(0) => '✓',
        StateKind::Exited => '✗',
        StateKind::Starting => '○',
    }
}

fn paint_badge(o: &Opts, s: &SessionInfo) -> String {
    let text = badge(s).to_string();
    match s.state.kind {
        StateKind::Working => o.style.accent(&text),
        StateKind::Blocked => o.style.bold(&o.style.accent(&text)),
        StateKind::Exited if s.state.exit_code == Some(0) => o.style.good(&text),
        _ => o.style.muted(&text),
    }
}

pub(super) fn short_cwd(cwd: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return cwd.to_string();
    }
    if cwd == home {
        return "~".into();
    }
    cwd.strip_prefix(&format!("{home}/"))
        .map_or_else(|| cwd.to_string(), |rest| format!("~/{rest}"))
}

fn command_line(s: &SessionInfo) -> String {
    let base = s.argv.first().map_or("", |a| {
        Path::new(a)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(a)
    });
    let full = std::iter::once(base)
        .chain(s.argv.iter().skip(1).map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ");
    let (cut, more) = tmgr_core::text::truncate_chars(&full, 40);
    tmgr_core::text::sanitize_line(&if more { format!("{cut}…") } else { cut })
}

pub(super) fn login_preflight(profile: &str) -> Result<()> {
    let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
    let (Some(p), Some(home)) = (set.get(profile), std::env::var_os("HOME")) else {
        return Ok(());
    };
    match login::login_problem(p, Path::new(&home), &super::bin()) {
        Some(msg) => Err(Error::usage(clean(&msg))),
        None => Ok(()),
    }
}

fn credential_target(profile: &str) -> Result<login::ResolvedSecretFile> {
    let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
    let p = set.get(profile).ok_or_else(|| {
        Error::not_found(format!("no agent profile {profile:?}"))
            .hint(format!("{} agents", super::bin()))
    })?;
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| Error::usage("HOME is not set"))?;
    let mut files = login::resolve(p, &home, &[])
        .map_err(Error::usage)?
        .secret_files;
    match (files.pop(), files.is_empty()) {
        (Some(f), true) => Ok(f),
        _ => Err(Error::usage(format!(
            "profile {profile} must declare exactly one [[secrets.files]] entry to log in"
        ))),
    }
}

fn read_token() -> Result<String> {
    let line = if std::io::stdin().is_terminal() {
        rpassword::prompt_password("Token (input hidden): ")
            .map_err(|e| Error::usage(format!("cannot read the token: {e}")))?
    } else {
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .map_err(|e| Error::usage(format!("cannot read the token: {e}")))?;
        line
    };
    Ok(line.trim().to_string())
}

fn agent_login(o: &Opts, profile: &str, replace: bool) -> Result<i32> {
    let target = credential_target(profile)?;
    let token = read_token()?;
    let bytes = login::render_credential(&target, &token, now_ms()).map_err(Error::usage)?;
    login::write_credential(&target, &bytes, replace).map_err(Error::usage)?;
    let path = target.from.display().to_string();
    Ok(emit(
        o,
        json!({"path": path}),
        format!("Wrote {path} (mode 600).\nNext session will be logged in."),
    ))
}

fn agent_logout(o: &Opts, profile: &str) -> Result<i32> {
    let target = credential_target(profile)?;
    let removed = login::remove_credential(&target).map_err(Error::usage)?;
    let path = target.from.display().to_string();
    let human = if removed {
        format!("Removed {path}.")
    } else {
        format!("{path} does not exist; nothing to remove.")
    };
    Ok(emit(o, json!({"path": path, "removed": removed}), human))
}

fn pending_candidates(cfg: &RunnerConfig) -> Vec<CandidateInfo> {
    Client::connect(&cfg.dir)
        .and_then(|mut c| c.candidates())
        .unwrap_or_else(|_| seedguard::pending(&cfg.dir))
}

fn candidate_lines(cfg: &RunnerConfig) -> Vec<String> {
    pending_candidates(cfg)
        .iter()
        .map(|c| {
            let profile = clean(&c.profile);
            let bin = super::bin();
            format!(
                "{profile} refreshed its login inside a session; run `{bin} agents sync {profile}` to apply it to {}",
                tmgr_core::text::sanitize_line(&short_cwd(&c.source))
            )
        })
        .collect()
}

fn in_session() -> bool {
    std::env::var_os("TMGR_SESSION_ID").is_some()
}

fn need_terminal(what: &str) -> Result<()> {
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        return Ok(());
    }
    Err(
        Error::needs_confirmation(format!("{what} needs an interactive terminal"))
            .hint("run it in a terminal: this confirmation never accepts --yes"),
    )
}

fn ask(prompt: &str) -> Result<String> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|_| Error::new(Kind::Interrupted, "could not read the answer"))?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn cancelled() -> Error {
    Error::new(Kind::Interrupted, "cancelled, nothing was changed")
}

fn agent_sync(o: &Opts, profile: &str, discard: bool, auto: Option<AutoMode>) -> Result<i32> {
    if !profile::valid_profile_id(profile) {
        return Err(Error::usage(format!("bad profile id {profile:?}")));
    }
    if discard {
        let n = seedguard::discard(&runner_config()?.dir, profile)
            .map_err(|e| Error::internal(format!("cannot discard: {e}")))?;
        return Ok(emit(
            o,
            json!({"profile": profile, "discarded": n}),
            format!("Discarded {n} pending login(s) for {profile}."),
        ));
    }
    if in_session() {
        return Err(Error::new(
            Kind::Forbidden,
            "this command cannot run inside an agent session",
        ));
    }
    if let Some(AutoMode::Off) = auto {
        seedguard::set_autosync(profile, false)
            .map_err(|e| Error::internal(format!("cannot turn auto mode off: {e}")))?;
        return Ok(emit(
            o,
            json!({"profile": profile, "auto": false}),
            format!("Auto mode for {profile} is off."),
        ));
    }
    if o.json {
        return Err(Error::usage(
            "this command is interactive; --json is not supported",
        ));
    }
    match auto {
        Some(_) => agent_auto_on(profile),
        None => agent_apply(profile),
    }
}

fn agent_auto_on(profile: &str) -> Result<i32> {
    need_terminal("turning on auto mode")?;
    let (set, _) = ProfileSet::load(profile::user_dir().as_deref());
    if set.get(profile).is_none() {
        return Err(Error::not_found(format!("no agent profile {profile:?}"))
            .hint(format!("{} agents", super::bin())));
    }
    println!(
        "Risk: an agent in a session can replace your {profile} login with another account's tokens.\n\
         TMGR cannot verify them offline. With auto mode your normal {profile} would then use that account."
    );
    if ask("Type I AGREE to turn on auto mode: ")? != "I AGREE" {
        return Err(cancelled());
    }
    seedguard::set_autosync(profile, true)
        .map_err(|e| Error::internal(format!("cannot turn auto mode on: {e}")))?;
    let bin = super::bin();
    println!(
        "Auto mode for {profile} is on. Turn it off with: {bin} agents sync {profile} --auto off"
    );
    Ok(0)
}

fn agent_apply(profile: &str) -> Result<i32> {
    need_terminal("applying a refreshed login")?;
    let cfg = runner_config()?;
    let list = seedguard::entries(&cfg.dir, profile);
    if list.is_empty() {
        println!("No pending refreshed login for {profile}.");
        return Ok(0);
    }
    for (index, _) in list {
        println!("Refreshed {profile} login captured inside a session:");
        let mut reviewed = String::new();
        match seedguard::summary(&cfg.dir, profile, index, now_ms()) {
            Ok((lines, sha)) => {
                lines.iter().for_each(|l| println!("  {l}"));
                reviewed = sha;
            }
            Err(e) => println!("  the candidate cannot be read: {e}"),
        }
        if ask("Type apply to replace your file with it: ")? != "apply" {
            return Err(cancelled());
        }
        let done = seedguard::apply(&cfg.dir, profile, index, &reviewed)
            .map_err(|e| Error::new(Kind::Conflict, e))?;
        println!("{done}");
    }
    Ok(0)
}

pub(super) fn leader_markers(
    paths: &tmgr_link::store::Paths,
) -> std::collections::HashMap<String, String> {
    tmgr_link::registry::attached_leaders(paths)
        .into_iter()
        .map(|(run, leaders)| {
            let text = leaders
                .iter()
                .map(|l| {
                    format!(
                        "{} attached ({})",
                        tmgr_core::text::sanitize_line(&l.link),
                        if l.input { "control" } else { "view" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            (run, text)
        })
        .collect()
}

fn agents(o: &Opts) -> Result<i32> {
    let cfg = runner_config()?;
    let sessions = list_or_empty(&cfg)?;
    let origins = tmgr_link::store::Paths::from_env()
        .map(|p| tmgr_link::ownership::origin_labels(&p))
        .unwrap_or_default();
    let count = |k: &[StateKind]| {
        sessions
            .iter()
            .filter(|s| k.contains(&s.state.kind))
            .count()
    };
    let summary = json!({
        "working": count(&[StateKind::Working, StateKind::Starting]),
        "waiting": count(&[StateKind::Waiting]),
        "blocked": count(&[StateKind::Blocked]),
        "exited": count(&[StateKind::Exited]),
    });
    if o.json {
        let tagged: Vec<serde_json::Value> = sessions
            .iter()
            .map(|s| {
                let mut v = serde_json::to_value(s).unwrap_or_default();
                if let (Some(origin), Some(m)) = (origins.get(&s.id), v.as_object_mut()) {
                    m.insert("origin".into(), json!(origin));
                }
                if let Some(m) = v.as_object_mut() {
                    m.insert(
                        "unrestricted".into(),
                        json!(super::manager::is_unrestricted(s)),
                    );
                }
                v
            })
            .collect();
        return Ok(emit(o, json!({"sessions": tagged, "summary": summary}), ""));
    }
    let attached = tmgr_link::store::Paths::from_env()
        .map(|p| leader_markers(&p))
        .unwrap_or_default();
    let show_origin = sessions
        .iter()
        .any(|s| origins.contains_key(&s.id) || attached.contains_key(&s.id));
    let restorable = super::restore::count(&cfg, &sessions);
    let hint = || {
        if restorable > 0 {
            println!(
                "{restorable} session{} stopped by a reboot or logout can be restored: {} agents restore",
                if restorable == 1 { "" } else { "s" },
                super::bin()
            );
        }
    };
    if sessions.is_empty() {
        let bin = super::bin();
        println!("No agent sessions yet. Start one with: {bin} run --agent <profile>");
        for line in candidate_lines(&cfg) {
            println!("{line}");
        }
        hint();
        return Ok(0);
    }
    let now = now_ms();
    let mut head = vec!["", "NAME", "STATE", "ID", "COMMAND", "CWD"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    if show_origin {
        head.push("ORIGIN".into());
    }
    let mut rows = vec![head];
    for s in &sessions {
        let since = span(now.saturating_sub(s.state.since_ms) / 1000);
        let mut row = vec![
            badge(s).to_string(),
            agents_name(s),
            format!("{} {since}", state_label(s)),
            clean(&s.id),
            command_line(s),
            tmgr_core::text::sanitize_line(&short_cwd(&s.cwd)),
        ];
        if show_origin {
            let mut origin = origins.get(&s.id).map_or("-".into(), |o| clean(o));
            if let Some(marker) = attached.get(&s.id) {
                origin = if origin == "-" {
                    clean(marker)
                } else {
                    format!("{origin}, {}", clean(marker))
                };
            }
            row.push(origin);
        }
        rows.push(row);
    }
    for (i, line) in table(&rows).lines().enumerate() {
        match i.checked_sub(1).map(|k| &sessions[k]) {
            Some(s) => {
                let rest = line.strip_prefix(badge(s)).unwrap_or(line);
                println!("{}{rest}", paint_badge(o, s));
            }
            None => println!("{}", o.style.muted(line)),
        }
    }
    println!();
    println!(
        "{} session{} · {} working · {} waiting · {} blocked · {} exited",
        sessions.len(),
        if sessions.len() == 1 { "" } else { "s" },
        summary["working"],
        summary["waiting"],
        summary["blocked"],
        summary["exited"]
    );
    for line in candidate_lines(&cfg) {
        println!("{line}");
    }
    hint();
    Ok(0)
}

fn agents_name(s: &SessionInfo) -> String {
    let name = tmgr_core::text::sanitize_line(&s.name);
    if super::manager::is_unrestricted(s) {
        format!("[UNRESTRICTED] {name}")
    } else {
        name
    }
}

fn newest(sessions: &[SessionInfo], f: impl Fn(&SessionInfo) -> bool) -> Option<&SessionInfo> {
    sessions
        .iter()
        .filter(|s| f(s))
        .max_by_key(|s| (s.created_ms, &s.id))
}

pub(super) fn resolve<'a>(sessions: &'a [SessionInfo], key: &str) -> Result<&'a SessionInfo> {
    newest(sessions, |s| s.id == key)
        .or_else(|| {
            newest(sessions, |s| {
                s.name == key && s.state.kind != StateKind::Exited
            })
        })
        .or_else(|| newest(sessions, |s| s.name == key))
        .or_else(|| {
            let mut hits = sessions.iter().filter(|s| s.id.starts_with(key));
            hits.next().filter(|_| hits.next().is_none())
        })
        .ok_or_else(|| {
            Error::not_found(format!("no session matches {key:?}"))
                .hint(format!("{} agents", super::bin()))
        })
}

fn attach_target<'a>(
    sessions: &'a [SessionInfo],
    key: Option<&str>,
    host: Option<&str>,
) -> Result<&'a SessionInfo> {
    match key {
        Some(key) => {
            let target = resolve(sessions, key)?;
            if host == Some(target.id.as_str()) {
                return Err(Error::usage("this terminal is that session"));
            }
            Ok(target)
        }
        None => newest(sessions, |s| {
            host != Some(s.id.as_str()) && s.state.kind != StateKind::Exited
        })
        .or_else(|| newest(sessions, |s| host != Some(s.id.as_str())))
        .ok_or_else(|| {
            Error::not_found("no sessions to attach to").hint(format!("{} run", super::bin()))
        }),
    }
}

fn attach_cmd(a: &AttachArgs) -> Result<i32> {
    let cfg = runner_config()?;
    let sessions = connect(&cfg)?.list().map_err(rerr)?;
    let target = attach_target(&sessions, a.session.as_deref(), super::host_session())?;
    attach::run_with(&cfg, &target.id, !a.no_mouse, !a.no_links)
}

pub(super) fn with_session(key: &str) -> Result<(Client, SessionInfo)> {
    let cfg = runner_config()?;
    let mut c = connect(&cfg)?;
    let sessions = c.list().map_err(rerr)?;
    let s = resolve(&sessions, key)?.clone();
    Ok((c, s))
}

fn send(o: &Opts, a: &SendArgs) -> Result<i32> {
    let (mut c, s) = with_session(&a.session)?;
    let mut text = a.text.clone();
    if !a.no_enter {
        text.push('\r');
    }
    c.send(&s.id, &text).map_err(rerr)?;
    Ok(emit(
        o,
        json!({"id": s.id}),
        format!("sent to {}", clean(&s.name)),
    ))
}

pub(super) fn wait_exit(c: &mut Client, id: &str, limit: Duration) -> Result<bool> {
    let end = Instant::now() + limit;
    loop {
        let list = c.list().map_err(rerr)?;
        if list
            .iter()
            .find(|s| s.id == id)
            .is_none_or(|s| s.state.kind == StateKind::Exited)
        {
            return Ok(true);
        }
        if Instant::now() >= end {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn halt(o: &Opts, a: &HaltArgs) -> Result<i32> {
    let (mut c, s) = with_session(&a.session)?;
    if s.state.kind == StateKind::Exited {
        return halt_exited(o, &mut c, &s, a.kill);
    }
    let mut signal = if a.kill { "kill" } else { "int" };
    c.kill(&s.id, signal).map_err(rerr)?;
    let mut exited = wait_exit(&mut c, &s.id, Duration::from_secs(10))?;
    if !exited && !a.kill {
        signal = "term";
        c.kill(&s.id, signal).map_err(rerr)?;
        exited = wait_exit(&mut c, &s.id, Duration::from_secs(5))?;
    }
    if !exited {
        return Err(
            Error::conflict(format!("{} is still running", clean(&s.name)))
                .hint(format!("{} halt --kill", super::bin())),
        );
    }
    Ok(emit(
        o,
        json!({"id": s.id, "signal": signal, "exited": true}),
        format!("{} stopped", clean(&s.name)),
    ))
}

fn halt_exited(o: &Opts, c: &mut Client, s: &SessionInfo, kill: bool) -> Result<i32> {
    let name = clean(&s.name);
    let leftover = || restore::group_may_run(s.child_pid, None, None);
    let gone = || {
        emit(
            o,
            json!({"id": s.id, "signal": null, "exited": true}),
            format!("{name} has already exited"),
        )
    };
    if !leftover() {
        return Ok(gone());
    }
    if !kill {
        return Ok(emit(
            o,
            json!({"id": s.id, "signal": null, "exited": true, "background": true}),
            format!(
                "{name} has already exited; background processes may still be running (stop them with {} halt --kill)",
                super::bin()
            ),
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut sent = false;
    let mut busy: Option<String> = None;
    loop {
        match c.kill_leftovers(&s.id) {
            Ok(()) => sent = true,
            Err(e) if e.to_string().starts_with("not_running") => {
                if e.to_string().contains("no background processes are left") {
                    break;
                }
                if !sent && leftover() {
                    return Err(Error::new(
                        Kind::Conflict,
                        "the running runner is older than this tmgr and cannot stop background processes",
                    )
                    .hint(format!("{} runner restart", super::bin())));
                }
                if !leftover() {
                    break;
                }
            }
            Err(e) if e.to_string().starts_with("busy") => {
                let msg = rerr(e).to_string();
                if msg.contains("no longer controls") {
                    return Err(Error::conflict(msg));
                }
                busy = Some(msg);
            }
            Err(e) => return Err(rerr(e)),
        }
        if Instant::now() >= deadline {
            return Err(Error::conflict(busy.unwrap_or_else(|| {
                format!("{name} has exited, but background processes are still running")
            })));
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(if sent {
        emit(
            o,
            json!({"id": s.id, "signal": "kill", "exited": true}),
            format!("{name}: background processes killed"),
        )
    } else {
        gone()
    })
}

fn work_log(o: &Opts, key: &str) -> Result<i32> {
    let (mut c, s) = with_session(key)?;
    let w = c.worklog(&s.id).map_err(rerr)?;
    let mut lines = vec![format!("{} ({})", clean(&s.name), s.id)];
    if w.started_ms == 0 {
        lines.push("no work log: the session started before the runner kept one".into());
    } else {
        let end = if w.ended_ms.is_some() {
            "ended"
        } else {
            "running"
        };
        lines.push(format!(
            "{end}, {} total: working {}, waiting {}, blocked {}",
            span(w.duration_s),
            span(w.working_s),
            span(w.waiting_s),
            span(w.blocked_s)
        ));
        if let Some(a) = &w.agent {
            lines.push(format!("agent: {}", clean(a)));
        }
        if let Some(b) = &w.branch {
            lines.push(format!("branch: {}", clean(b)));
        }
        if let Some(t) = &w.trust {
            lines.push(format!("trust: {}", clean(t)));
        }
        if let Some(e) = &w.exit {
            lines.push(match (e.code, e.signal) {
                (Some(code), _) => format!("exit code: {code}"),
                (None, Some(sig)) => format!("killed by signal {sig}"),
                _ => "exit: unknown".into(),
            });
        }
        if !w.commits.is_empty() {
            lines.push(format!("commits ({}):", w.commits.len()));
            for c in &w.commits {
                lines.push(format!(
                    "  {} {}",
                    clean(c.sha.get(..7).unwrap_or(&c.sha)),
                    clean(&c.subject)
                ));
            }
        }
        if w.truncated {
            lines.push("the log hit its size limit; later changes are not recorded".into());
        }
    }
    Ok(emit(
        o,
        json!({"id": s.id, "name": s.name, "summary": w}),
        lines.join("\n"),
    ))
}

fn rename(o: &Opts, a: &RenameArgs) -> Result<i32> {
    let (mut c, s) = with_session(&a.session)?;
    c.rename(&s.id, &a.name).map_err(rerr)?;
    let name = a.name.trim();
    Ok(emit(
        o,
        json!({"id": s.id, "name": name}),
        format!("{} is now {}", clean(&s.name), clean(name)),
    ))
}

fn rm_checkout(o: &Opts, path: &str) -> Result<i32> {
    let real = std::fs::canonicalize(path)
        .map_err(|e| Error::not_found(format!("{}: {e}", clean(path))))?;
    let shown = real.display().to_string();
    let others: Vec<String> = connect(&runner_config()?)
        .ok()
        .and_then(|mut c| c.list().ok())
        .map(|l| l.into_iter().map(|x| x.cwd).collect())
        .unwrap_or_default();
    let note = super::session_wt::offer_removal(
        &shown,
        &others,
        !o.json && crate::interact::is_interactive(),
    )
    .ok_or_else(|| {
        Error::usage(format!(
            "{} is not a checkout made by tmgr run --worktree",
            clean(&shown)
        ))
    })?;
    let deleted = note.ends_with(" deleted");
    emit(o, json!({"worktree": note}), note.clone());
    Ok(if deleted { 0 } else { 1 })
}

fn rm(o: &Opts, a: &RmArgs) -> Result<i32> {
    let (mut c, s) = match with_session(&a.session) {
        Ok(found) => found,
        Err(_) if a.session.contains('/') => return rm_checkout(o, &a.session),
        Err(e) => return Err(e),
    };
    c.remove(&s.id).map_err(rerr)?;
    let others: Vec<String> = c
        .list()
        .map(|l| l.into_iter().map(|x| x.cwd).collect())
        .unwrap_or_default();
    let note = super::session_wt::offer_removal(
        &s.cwd,
        &others,
        !o.json && crate::interact::is_interactive(),
    );
    let mut human = format!("removed {}", clean(&s.name));
    if let Some(n) = &note {
        human.push('\n');
        human.push_str(n);
    }
    Ok(emit(o, json!({"id": s.id, "worktree": note}), human))
}

fn resume_report(r: &RestoredRun, bin: &str) -> String {
    let line = |s: &str| tmgr_core::text::sanitize_line(&clean(s));
    let (name, id) = (line(&r.session.name), line(&r.session.id));
    let how = match r.via.as_deref() {
        Some("id" | "continue") => "resumed",
        Some("rerun") => "rerun",
        Some(_) => "started fresh",
        None if r.resumed => "resumed",
        None => "started fresh",
    };
    let conversation = r
        .session
        .agent_session_id
        .as_deref()
        .map(|c| format!(" conversation {}", line(c)))
        .unwrap_or_default();
    format!("{how} {name} ({id}){conversation}; attach with: {bin} attach {id}")
}

fn refuse_unresumable_without_terminal(a: &ResumeArgs) -> Result<()> {
    if a.fork
        || crate::interact::is_interactive()
        || (valid_resume_id(&a.session) && !super::resume_any::is_tmgr_session(&a.session)?)
    {
        return Ok(());
    }
    match with_session(&a.session) {
        Ok((_, s)) => match super::resume_any::refusal_before_start(&s, a.no_sandbox) {
            Some(e) => Err(e),
            None => Ok(()),
        },
        Err(_) => Ok(()),
    }
}

fn resume(o: &Opts, a: &ResumeArgs) -> Result<i32> {
    refuse_unresumable_without_terminal(a)?;
    tmgr_link::privileged::guard()?;
    if valid_resume_id(&a.session) && !super::resume_any::is_tmgr_session(&a.session)? {
        return super::resume_any::external(o, a);
    }
    let (mut c, s) = with_session(&a.session)?;
    if a.fork {
        return super::resume_any::fork_tmgr(o, a, &s);
    }
    let flagged = a.mode.is_some() || a.no_sandbox;
    let s = super::resume_any::with_found_conversation(
        &s,
        a.no_sandbox,
        &super::resume_any::real_conversation,
    );
    let (warnings, known) = super::resume_any::tmgr_resume_checks(&s, a.no_sandbox)?;
    if let Some(e) =
        super::resume_any::unresumable(&s, a.no_sandbox, super::resume_any::log_id(&s).is_some())
            .or_else(|| {
                super::resume_any::unresumable_without_flag(
                    &s,
                    a.no_sandbox,
                    &super::resume_any::real_conversation,
                    &|x| super::resume_any::log_id(x).is_some(),
                )
            })
    {
        return super::resume_any::offer_fresh(o, a, &s, e);
    }
    for w in &warnings {
        eprintln!("{w}");
    }
    eprintln!(
        "{}",
        super::resume_any::tmgr_resume_header(&s, a.no_sandbox).join("\n")
    );
    let r = if flagged {
        let bypass = a.mode == Some(super::PermissionMode::Bypass);
        super::privilege::confirm(bypass, a.no_sandbox, false, false)?;
        super::resume_any::resume_flagged(&mut c, &s, known.as_deref(), a.mode, a.no_sandbox)?
    } else {
        crate::interact::confirm("Start it again?", false, false)?;
        c.resume(&s.id, s.cols, s.rows).map_err(rerr)?
    };
    if (flagged || a.attach) && !a.no_attach && !o.json && std::io::stdout().is_terminal() {
        return attach::run(&runner_config()?, &r.session.id);
    }
    let r = super::resume_any::clean_run(&r);
    Ok(emit(o, &r, resume_report(&r, &super::bin())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_default_on_for_supported_agents_outside_bypass() {
        assert_eq!(
            cards_choice(false, false, None, "claude-code", false),
            (true, false)
        );
        assert_eq!(
            cards_choice(false, false, None, "codex", false),
            (true, false)
        );
        assert_eq!(
            cards_choice(false, false, None, "opencode", false),
            (false, false)
        );
        assert_eq!(
            cards_choice(false, false, None, "claude-code", true),
            (false, false)
        );
    }

    #[test]
    fn cards_explicit_config_and_flags_win_over_the_default() {
        assert_eq!(
            cards_choice(false, false, Some(false), "claude-code", false),
            (false, false)
        );
        assert_eq!(
            cards_choice(false, false, Some(true), "claude-code", true),
            (false, false)
        );
        assert_eq!(
            cards_choice(true, false, None, "opencode", true),
            (true, true)
        );
        assert_eq!(
            cards_choice(false, true, Some(true), "claude-code", false),
            (false, false)
        );
        assert_eq!(
            cards_choice(true, false, Some(false), "claude-code", false),
            (true, true)
        );
    }

    fn restored(via: Option<&str>, resumed: bool) -> RestoredRun {
        serde_json::from_value(json!({
            "session": {
                "id": "s_bbbbbbbbbb", "name": "work\u{1b}[2J", "argv": ["/bin/sh"], "cwd": "/w",
                "profile": null, "state": {"kind": "working", "since_ms": 1},
                "created_ms": 1, "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2,
                "resumed_from": "s_aaaaaaaaaa"
            },
            "resumed": resumed,
            "via": via,
        }))
        .unwrap()
    }

    #[test]
    fn attach_never_targets_the_shell_it_runs_in() {
        let mut host = restored(None, false).session;
        host.id = "s_hhhhhhhhhh".into();
        host.created_ms = 9;
        let mut other = host.clone();
        other.id = "s_oooooooooo".into();
        other.created_ms = 1;
        let list = [other.clone(), host.clone()];
        let pick = |key, h| attach_target(&list, key, h).map(|s| s.id.clone());
        assert_eq!(pick(None, None).unwrap(), "s_hhhhhhhhhh");
        assert_eq!(pick(None, Some("s_hhhhhhhhhh")).unwrap(), "s_oooooooooo");
        assert!(pick(Some("s_hhhhhhhhhh"), Some("s_hhhhhhhhhh")).is_err());
        assert_eq!(
            pick(Some("s_oooooooooo"), Some("s_hhhhhhhhhh")).unwrap(),
            "s_oooooooooo"
        );
        assert!(attach_target(&[host], None, Some("s_hhhhhhhhhh")).is_err());
    }

    #[test]
    fn agents_marks_only_an_unsandboxed_manager_as_unrestricted() {
        let mut s = restored(None, false).session;
        assert_eq!(agents_name(&s), "work [2J");
        s.no_sandbox = true;
        assert_eq!(agents_name(&s), "work [2J");
        s.manager = true;
        assert_eq!(agents_name(&s), "[UNRESTRICTED] work [2J");
    }

    #[test]
    fn resume_report_names_what_happened_and_how_to_attach() {
        let say = |via, resumed| resume_report(&restored(via, resumed), "tmgr");
        let tail = "work?[2J (s_bbbbbbbbbb); attach with: tmgr attach s_bbbbbbbbbb";
        assert_eq!(say(Some("id"), true), format!("resumed {tail}"));
        assert_eq!(say(Some("continue"), true), format!("resumed {tail}"));
        assert_eq!(say(Some("rerun"), false), format!("rerun {tail}"));
        assert_eq!(say(Some("fresh"), false), format!("started fresh {tail}"));
        assert_eq!(say(None, true), format!("resumed {tail}"));
        assert_eq!(say(None, false), format!("started fresh {tail}"));
    }

    #[test]
    fn resume_report_names_the_conversation_that_was_resumed() {
        let mut r = restored(Some("id"), true);
        r.session.agent_session_id = Some("2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b".into());
        let text = resume_report(&r, "tmgr");
        assert!(
            text.contains("(s_bbbbbbbbbb) conversation 2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b;"),
            "{text}"
        );
    }

    #[test]
    fn runner_errors_lose_c1_and_bidi_characters() {
        let e = rerr(std::io::Error::other(
            "invalid_params: cwd must be given as its resolved path (/a\u{9b}b\u{202e})",
        ));
        assert_eq!(e.message, "cwd must be given as its resolved path (/a?b?)");
    }

    #[test]
    fn resume_json_keeps_the_runner_fields() {
        let v = serde_json::to_value(restored(Some("id"), true)).unwrap();
        assert_eq!(v["via"], "id");
        assert_eq!(v["resumed"], true);
        assert_eq!(v["session"]["id"], "s_bbbbbbbbbb");
        assert_eq!(v["session"]["resumed_from"], "s_aaaaaaaaaa");
    }

    fn st(version: &str) -> tmgr_ipc::api::StatusInfo {
        tmgr_ipc::api::StatusInfo {
            pid: 7,
            version: version.into(),
            proto: 1,
            uptime_s: 5,
            sessions: 1,
        }
    }

    #[test]
    fn status_hints_a_restart_when_the_runner_is_older() {
        let (data, human) = status_report(&st("1.0.12"), "1.0.13", "tmgr").unwrap();
        assert_eq!(data["version_behind"], true);
        assert!(human.contains("`tmgr runner restart`"));
    }

    #[test]
    fn status_is_quiet_when_equal_or_newer() {
        for v in ["1.0.13", "1.0.14"] {
            let (data, human) = status_report(&st(v), "1.0.13", "tmgr").unwrap();
            assert_eq!(data["version_behind"], false);
            assert!(!human.contains("restart"));
        }
    }
}
