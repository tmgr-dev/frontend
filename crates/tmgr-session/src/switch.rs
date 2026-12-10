use crate::git;
use crate::handoff::{build, build_screen, Opts as NoteOpts};
use crate::locate::{claude_pid_session, export_counted, find, load, newest, Roots};
use crate::packet::{
    build_packet, build_packet_screen, ChatMessage, HandoffPacket, PacketSource, PacketTo,
};
use crate::{Agent, Session};
use std::path::{Path, PathBuf};
use tmgr_ipc::api::SessionInfo;
use tmgr_usage::paths::Env;

const MAX_CHAIN: usize = 5;
const UNSUPPORTED: &str =
    "only claude-code, codex, opencode, agy, cursor-agent and aider sessions can be switched";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchError {
    Usage(String),
    NotFound(String),
    Conflict(String),
    Internal(String),
}

impl std::fmt::Display for SwitchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (SwitchError::Usage(m)
        | SwitchError::NotFound(m)
        | SwitchError::Conflict(m)
        | SwitchError::Internal(m)) = self;
        f.write_str(m)
    }
}

impl std::error::Error for SwitchError {}

type Result<T> = std::result::Result<T, SwitchError>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    ClaudeCode,
    Codex,
    OpenCode,
    Agy,
    CursorAgent,
    Aider,
}

impl Target {
    pub fn profile(self) -> &'static str {
        match self {
            Target::ClaudeCode => "claude-code",
            Target::Codex => "codex",
            Target::OpenCode => "opencode",
            Target::Agy => "agy",
            Target::CursorAgent => "cursor-agent",
            Target::Aider => "aider",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Target::ClaudeCode => "claude",
            other => other.profile(),
        }
    }

    pub fn agent(self) -> Option<Agent> {
        match self {
            Target::ClaudeCode => Some(Agent::Claude),
            Target::Codex => Some(Agent::Codex),
            Target::Agy => Some(Agent::Agy),
            Target::OpenCode | Target::CursorAgent | Target::Aider => None,
        }
    }

    pub fn rules(self) -> &'static [&'static str] {
        match self {
            Target::ClaudeCode => &["CLAUDE.md"],
            Target::Codex | Target::OpenCode | Target::Aider => &["AGENTS.md"],
            Target::Agy => &["AGENTS.md", "GEMINI.md"],
            Target::CursorAgent => &["AGENTS.md", "CLAUDE.md"],
        }
    }

    pub fn of_profile(profile: Option<&str>) -> Option<Target> {
        match profile? {
            "claude-code" => Some(Target::ClaudeCode),
            "codex" => Some(Target::Codex),
            "opencode" => Some(Target::OpenCode),
            "agy" => Some(Target::Agy),
            "cursor-agent" => Some(Target::CursorAgent),
            "aider" => Some(Target::Aider),
            _ => None,
        }
    }
}

pub fn target_for(profile: Option<&str>, to: Option<Target>) -> Result<Target> {
    let from = Target::of_profile(profile).ok_or_else(|| SwitchError::Usage(UNSUPPORTED.into()))?;
    match (to, from) {
        (Some(t), _) if t == from => Err(SwitchError::Usage(format!(
            "the session already runs {}",
            from.profile()
        ))),
        (Some(t), _) => Ok(t),
        (None, Target::ClaudeCode) => Ok(Target::Codex),
        (None, Target::Codex) => Ok(Target::ClaudeCode),
        (None, _) => Err(SwitchError::Usage(format!(
            "pass --to to say which agent to continue in; a {} session has no conversation log to pick a default from",
            from.profile()
        ))),
    }
}

pub fn refusal(s: &SessionInfo) -> Option<&'static str> {
    if s.task.is_some_and(|t| t.workspace_id >= 0) {
        return Some("the switch works for tasks of local workspaces only");
    }
    if s.origin.is_some() {
        return Some("a session started from a link or the queue cannot be switched");
    }
    if s.managed {
        return Some("a session started by the queue or as part of a batch cannot be switched");
    }
    if s.team.is_some() {
        return Some("a team member cannot be switched");
    }
    None
}

pub fn ancestors<'a>(sessions: &'a [SessionInfo], from: &'a SessionInfo) -> Vec<&'a SessionInfo> {
    let mut out: Vec<&SessionInfo> = Vec::new();
    let mut next = from.handoff_from.as_deref();
    while let Some(id) = next {
        if out.len() >= MAX_CHAIN {
            break;
        }
        let Some(s) = sessions.iter().find(|s| s.id == id) else {
            break;
        };
        if s.manager || out.iter().any(|o| o.id == s.id) {
            break;
        }
        out.push(s);
        next = s.handoff_from.as_deref();
    }
    out.reverse();
    out
}

pub(crate) fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}

#[cfg(unix)]
fn homes_dir() -> std::io::Result<PathBuf> {
    tmgr_ipc::dirs::homes_dir()
}

#[cfg(not(unix))]
fn homes_dir() -> std::io::Result<PathBuf> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "the runner is not available on this platform",
    ))
}

fn roots_of(s: &SessionInfo) -> Result<Roots> {
    if s.no_sandbox {
        return Ok(Roots::from_env(&Env::from_process()));
    }
    let home = homes_dir()
        .map_err(|e| SwitchError::Internal(format!("the runner homes folder is unavailable: {e}")))?
        .join(&s.id);
    if !home.is_dir() {
        return Err(SwitchError::NotFound(format!(
            "the folder of session {} is gone, so its conversation cannot be read",
            s.id
        )));
    }
    Ok(Roots::for_home(&home))
}

pub fn log_of(s: &SessionInfo, agent: Agent) -> Result<PathBuf> {
    log_in(s, agent, &roots_of(s)?)
}

fn log_in(s: &SessionInfo, agent: Agent, roots: &Roots) -> Result<PathBuf> {
    if s.no_sandbox {
        let id = s.agent_session_id.as_deref().filter(|i| is_uuid(i));
        if let Some((_, path)) = id.and_then(|id| find(roots, id).ok()) {
            return Ok(path);
        }
        if agent == Agent::Claude {
            if let Some(pid_id) = claude_pid_session(roots, s.child_pid, s.created_ms) {
                if let Ok((_, path)) = find(roots, &pid_id) {
                    return Ok(path);
                }
            }
        }
        return Err(SwitchError::NotFound(format!(
            "the conversation of session {} cannot be told apart from your other sessions",
            s.id
        )));
    }
    if let Some(id) = s.agent_session_id.as_deref().filter(|i| is_uuid(i)) {
        if let Ok((_, path)) = find(roots, id) {
            return Ok(path);
        }
    }
    if agent == Agent::Claude {
        if let Some(id) = claude_pid_session(roots, s.child_pid, s.created_ms) {
            if let Ok((_, path)) = find(roots, &id) {
                return Ok(path);
            }
        }
    }
    newest(roots, agent).ok_or_else(|| {
        SwitchError::NotFound(format!(
            "no conversation file of session {} was found",
            s.id
        ))
    })
}

fn agent_of(s: &SessionInfo) -> Result<Agent> {
    Target::of_profile(s.profile.as_deref())
        .and_then(|t| t.agent())
        .ok_or_else(|| SwitchError::Usage(UNSUPPORTED.into()))
}

pub fn has_log(s: &SessionInfo) -> bool {
    agent_of(s).is_ok()
}

fn lookup_hint(old: &Session) -> Option<String> {
    let dir = match old.agent {
        Agent::Claude => "~/.claude/projects/handoff/",
        Agent::Codex => "~/.codex/sessions/handoff/",
        Agent::Agy => "~/.gemini/antigravity-cli/brain/handoff/",
        Agent::OpenCode => return None,
    };
    Some(format!(
        "A masked copy of session {id} is under your home in {dir}; `tmgr session` finds it there. If `tmgr` is not available, read that file directly.",
        id = old.id
    ))
}

pub fn rules_files(cwd: &Path, target: Target, source: Target) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in target.rules().iter().chain(source.rules()) {
        if cwd.join(f).is_file() && !out.iter().any(|o| o == f) {
            out.push((*f).to_string());
        }
    }
    out
}

#[derive(Debug)]
pub struct Note {
    pub text: String,
    pub exports: Vec<(Agent, PathBuf)>,
    pub task_ref: Option<String>,
}

pub fn check(s: &SessionInfo, to: Option<Target>) -> Result<Target> {
    if let Some(why) = refusal(s) {
        return Err(SwitchError::Usage(why.into()));
    }
    target_for(s.profile.as_deref(), to)
}

pub fn ensure_readable(s: &SessionInfo) -> Result<()> {
    let Ok(agent) = agent_of(s) else {
        return Target::of_profile(s.profile.as_deref())
            .map(drop)
            .ok_or_else(|| SwitchError::Usage(UNSUPPORTED.into()));
    };
    let path = log_of(s, agent)?;
    load(agent, &path).map(drop).map_err(SwitchError::Internal)
}

#[derive(Debug)]
pub struct Inputs {
    pub sessions: Vec<Session>,
    pub opts: NoteOpts,
    pub exports: Vec<(Agent, PathBuf)>,
    pub screen: Vec<String>,
    pub source: &'static str,
    pub task_ref: Option<String>,
}

pub fn prepare_inputs(
    s: &SessionInfo,
    sessions: &[SessionInfo],
    target: Target,
    task_ref: Option<&str>,
    screen: &[String],
) -> Result<Inputs> {
    let source_target = Target::of_profile(s.profile.as_deref())
        .ok_or_else(|| SwitchError::Usage(UNSUPPORTED.into()))?;
    let Some(source) = source_target.agent() else {
        return Ok(screen_inputs(s, source_target, target, task_ref, screen));
    };
    let own_log = log_of(s, source)?;
    let session = load(source, &own_log).map_err(SwitchError::Internal)?;
    Ok(assemble_inputs(
        s,
        sessions,
        source_target,
        target,
        task_ref,
        session,
        Some(own_log),
    ))
}

pub fn prepare_inputs_with_session(
    s: &SessionInfo,
    sessions: &[SessionInfo],
    target: Target,
    task_ref: Option<&str>,
    screen: &[String],
    preloaded: Option<(Session, Option<PathBuf>)>,
) -> Result<(Inputs, Option<String>)> {
    let source_target = Target::of_profile(s.profile.as_deref())
        .ok_or_else(|| SwitchError::Usage(UNSUPPORTED.into()))?;
    if let Some((session, export_path)) = preloaded {
        if !session.turns.is_empty() {
            return Ok((
                assemble_inputs(
                    s,
                    sessions,
                    source_target,
                    target,
                    task_ref,
                    session,
                    export_path,
                ),
                None,
            ));
        }
        return Ok((
            screen_inputs(s, source_target, target, task_ref, screen),
            Some(
                "the source transcript had no turns yet; used screen excerpt and chat history"
                    .into(),
            ),
        ));
    }
    let Some(source) = source_target.agent() else {
        return Ok((
            screen_inputs(s, source_target, target, task_ref, screen),
            None,
        ));
    };
    match log_of(s, source).and_then(|p| {
        load(source, &p)
            .map(|sess| (sess, p))
            .map_err(SwitchError::Internal)
    }) {
        Ok((session, own_log)) if !session.turns.is_empty() => Ok((
            assemble_inputs(
                s,
                sessions,
                source_target,
                target,
                task_ref,
                session,
                Some(own_log),
            ),
            None,
        )),
        Ok(_) => Ok((
            screen_inputs(s, source_target, target, task_ref, screen),
            Some(
                "the source transcript had no turns yet; used screen excerpt and chat history"
                    .into(),
            ),
        )),
        Err(e) => Ok((
            screen_inputs(s, source_target, target, task_ref, screen),
            Some(format!(
                "source transcript unavailable ({e}); used screen excerpt and chat history"
            )),
        )),
    }
}

fn screen_inputs(
    s: &SessionInfo,
    source_target: Target,
    target: Target,
    task_ref: Option<&str>,
    screen: &[String],
) -> Inputs {
    let cwd = Path::new(&s.cwd);
    let task_ref = task_ref.map(str::to_string);
    Inputs {
        sessions: Vec::new(),
        opts: NoteOpts {
            target: target.name(),
            task: task_ref.clone(),
            previous: Vec::new(),
            git: git::collect(cwd),
            rules_files: rules_files(cwd, target, source_target),
            lookup_hint: None,
        },
        exports: Vec::new(),
        screen: screen.to_vec(),
        source: source_target.name(),
        task_ref,
    }
}

fn assemble_inputs(
    s: &SessionInfo,
    sessions: &[SessionInfo],
    source_target: Target,
    target: Target,
    task_ref: Option<&str>,
    session: Session,
    own_log: Option<PathBuf>,
) -> Inputs {
    let cwd = Path::new(&s.cwd);
    let task_ref = task_ref.map(str::to_string);
    let mut previous = Vec::new();
    let mut exports: Vec<(Agent, PathBuf)> = Vec::new();
    let mut loaded: Vec<Session> = Vec::new();
    for p in ancestors(sessions, s) {
        let Ok(agent) = agent_of(p) else { continue };
        let Ok(path) = log_of(p, agent) else { continue };
        let Ok(prev) = load(agent, &path) else {
            continue;
        };
        previous.push(format!("{} ({})", prev.id, agent.name()));
        if agent != Agent::OpenCode {
            exports.push((agent, path));
        }
        loaded.push(prev);
    }
    if let Some(path) = own_log {
        if session.agent != Agent::OpenCode {
            exports.push((session.agent, path));
        }
    }
    let lookup = lookup_hint(&session);
    loaded.push(session);
    Inputs {
        sessions: loaded,
        opts: NoteOpts {
            target: target.name(),
            task: task_ref.clone(),
            previous,
            git: git::collect(cwd),
            rules_files: rules_files(cwd, target, source_target),
            lookup_hint: lookup,
        },
        exports,
        screen: Vec::new(),
        source: source_target.name(),
        task_ref,
    }
}

pub fn packet_for(
    inputs: &Inputs,
    src: &PacketSource,
    chat: &[ChatMessage],
    to: &PacketTo,
) -> Result<HandoffPacket> {
    let built = if inputs.sessions.is_empty() {
        build_packet_screen(src, &inputs.screen, chat, to, &inputs.opts)
    } else {
        build_packet(src, &inputs.sessions, chat, to, &inputs.opts)
    };
    built.map_err(|e| SwitchError::Internal(e.to_string()))
}

pub fn prepare_note(
    s: &SessionInfo,
    sessions: &[SessionInfo],
    target: Target,
    task_ref: Option<&str>,
    screen: &[String],
) -> Result<Note> {
    let inputs = prepare_inputs(s, sessions, target, task_ref, screen)?;
    let text = match inputs.sessions.last() {
        Some(session) => build(session, &inputs.opts),
        None => build_screen(inputs.source, &s.id, &inputs.screen, &inputs.opts, &s.cwd),
    };
    Ok(Note {
        text,
        exports: inputs.exports,
        task_ref: inputs.task_ref,
    })
}

pub fn export_all(new_session: &str, exports: &[(Agent, PathBuf)]) -> Option<String> {
    let home = homes_dir().ok()?.join(new_session);
    export_all_at(&home, exports)
}

pub fn export_all_at(home: &Path, exports: &[(Agent, PathBuf)]) -> Option<String> {
    let mut failed: Vec<String> = Vec::new();
    let mut skipped = 0;
    for (agent, path) in exports {
        match export_counted(path, *agent, home) {
            Ok((_, n)) => skipped += n,
            Err(e) => failed.push(e),
        }
    }
    if !failed.is_empty() {
        return Some(format!(
            "the old conversation could not be copied for lookup ({}); the note still carries the essentials",
            failed.join("; ")
        ));
    }
    (skipped > 0).then(|| {
        format!("{skipped} unreadable lines of the old conversation were left out of the copy")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tmgr_ipc::api::{Origin, State, StateKind, TaskRef};

    fn info(id: &str, profile: &str) -> SessionInfo {
        SessionInfo {
            kind: None,
            program_status: None,
            shell: None,
            manager: false,
            id: id.into(),
            name: "n".into(),
            argv: vec![],
            cwd: "/w".into(),
            profile: Some(profile.into()),
            state: State {
                kind: StateKind::Exited,
                since_ms: 0,
                detail: None,
                exit_code: Some(0),
            },
            created_ms: 0,
            cols: 80,
            rows: 24,
            shim_pid: 1,
            child_pid: 2,
            task: Some(TaskRef {
                workspace_id: -3,
                task_id: 7,
            }),
            bundle_sha256: None,
            origin: None,
            permission_mode: None,
            resumed_from: None,
            human_s: None,
            no_sandbox: false,
            checkpoints: None,
            permission_cards: false,
            team: None,
            agent_session_id: None,
            limit: None,
            handoff_from: None,
            managed: false,
        }
    }

    #[test]
    fn the_target_is_the_other_agent_unless_named() {
        assert_eq!(
            target_for(Some("claude-code"), None).unwrap(),
            Target::Codex
        );
        assert_eq!(target_for(Some("codex"), None).unwrap(), Target::ClaudeCode);
        assert!(target_for(Some("codex"), Some(Target::Codex)).is_err());
        assert!(target_for(Some("shell"), None).is_err());
        assert!(target_for(None, None).is_err());
    }

    #[test]
    fn opencode_and_agy_are_targets_and_need_an_explicit_choice_as_sources() {
        assert_eq!(Target::of_profile(Some("opencode")), Some(Target::OpenCode));
        assert_eq!(Target::of_profile(Some("agy")), Some(Target::Agy));
        assert_eq!(Target::OpenCode.profile(), "opencode");
        assert_eq!(Target::Agy.profile(), "agy");
        assert_eq!(
            target_for(Some("claude-code"), Some(Target::Agy)).unwrap(),
            Target::Agy
        );
        assert_eq!(
            target_for(Some("codex"), Some(Target::OpenCode)).unwrap(),
            Target::OpenCode
        );
        assert_eq!(
            target_for(Some("agy"), Some(Target::ClaudeCode)).unwrap(),
            Target::ClaudeCode
        );
        assert!(matches!(
            target_for(Some("opencode"), None),
            Err(SwitchError::Usage(_))
        ));
        assert!(matches!(
            target_for(Some("agy"), None),
            Err(SwitchError::Usage(_))
        ));
        assert!(target_for(Some("agy"), Some(Target::Agy)).is_err());
    }

    #[test]
    fn rules_files_follow_the_target() {
        assert_eq!(Target::ClaudeCode.rules(), ["CLAUDE.md"]);
        assert_eq!(Target::Codex.rules(), ["AGENTS.md"]);
        assert_eq!(Target::OpenCode.rules(), ["AGENTS.md"]);
        assert_eq!(Target::Agy.rules(), ["AGENTS.md", "GEMINI.md"]);
        assert!(Target::OpenCode.agent().is_none());
        assert_eq!(Target::Codex.agent(), Some(Agent::Codex));
    }

    #[test]
    fn only_plain_local_sessions_can_switch() {
        assert!(refusal(&info("a", "codex")).is_none());
        let mut s = info("a", "codex");
        s.task = None;
        assert!(refusal(&s).is_none());
        s.managed = true;
        assert!(refusal(&s).is_some());
        let mut s = info("a", "codex");
        s.task = Some(TaskRef {
            workspace_id: 56,
            task_id: 1,
        });
        assert!(refusal(&s).unwrap().contains("local"));
        let mut s = info("a", "codex");
        s.origin = Some(Origin {
            link: "l".into(),
            generation: 1,
        });
        assert!(refusal(&s).is_some());
    }

    #[test]
    fn queue_and_batch_sessions_are_refused() {
        let mut s = info("a", "codex");
        s.managed = true;
        assert!(refusal(&s).unwrap().contains("queue"));
    }

    const MAIN: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const OTHER: &str = "bbbbbbbb-0000-4000-8000-000000000002";

    fn project(home: &Path) -> PathBuf {
        let p = home.join(".claude/projects/p");
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write_at(path: &Path, body: &str, secs: u64) {
        std::fs::write(path, body).unwrap();
        let f = std::fs::File::options().write(true).open(path).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    }

    fn pid_file(home: &Path, pid: u32, body: &str, secs: u64) {
        let d = home.join(".claude/sessions");
        std::fs::create_dir_all(&d).unwrap();
        write_at(&d.join(format!("{pid}.json")), body, secs);
    }

    const LINE: &str = "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n";

    #[test]
    fn the_pid_file_picks_the_main_conversation_over_a_fresher_one() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let p = project(home);
        write_at(&p.join(format!("{MAIN}.jsonl")), LINE, 1000);
        write_at(&p.join(format!("{OTHER}.jsonl")), LINE, 2000);
        pid_file(
            home,
            2,
            &format!("{{\"pid\":2,\"sessionId\":\"{MAIN}\"}}"),
            1000,
        );
        let mut s = info("a", "claude-code");
        s.created_ms = 1_000_000;
        let roots = Roots::for_home(home);
        let got = log_in(&s, Agent::Claude, &roots).unwrap();
        assert!(got.ends_with(format!("{MAIN}.jsonl")));
    }

    #[test]
    fn a_stale_or_mismatched_pid_file_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let p = project(home);
        write_at(&p.join(format!("{MAIN}.jsonl")), LINE, 1000);
        write_at(&p.join(format!("{OTHER}.jsonl")), LINE, 2000);
        let mut s = info("a", "claude-code");
        s.created_ms = 1_000_000;
        let roots = Roots::for_home(home);
        pid_file(
            home,
            2,
            &format!("{{\"pid\":2,\"sessionId\":\"{MAIN}\"}}"),
            500,
        );
        assert!(log_in(&s, Agent::Claude, &roots)
            .unwrap()
            .ends_with(format!("{OTHER}.jsonl")));
        pid_file(
            home,
            2,
            &format!("{{\"pid\":3,\"sessionId\":\"{MAIN}\"}}"),
            1000,
        );
        assert!(log_in(&s, Agent::Claude, &roots)
            .unwrap()
            .ends_with(format!("{OTHER}.jsonl")));
    }

    #[test]
    fn an_unsandboxed_session_without_a_conversation_id_is_refused() {
        let mut s = info("a", "codex");
        s.no_sandbox = true;
        assert!(log_of(&s, Agent::Codex).is_err());
    }

    #[test]
    fn an_unsandboxed_session_whose_conversation_is_gone_never_falls_back_to_the_newest() {
        let mut s = info("a", "codex");
        s.no_sandbox = true;
        s.agent_session_id = Some("99999999-aaaa-bbbb-cccc-000000000009".into());
        assert!(matches!(
            log_of(&s, Agent::Codex),
            Err(SwitchError::NotFound(_))
        ));
    }

    #[test]
    fn the_chain_lists_earlier_sessions_oldest_first_and_stops_at_loops() {
        let a = info("a", "claude-code");
        let mut b = info("b", "codex");
        b.handoff_from = Some("a".into());
        let mut c = info("c", "claude-code");
        c.handoff_from = Some("b".into());
        let all = vec![a, b, c.clone()];
        let ids: Vec<&str> = ancestors(&all, &c).iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b"]);
        let mut x = info("x", "codex");
        x.handoff_from = Some("y".into());
        let mut y = info("y", "claude-code");
        y.handoff_from = Some("x".into());
        let all = vec![x.clone(), y];
        assert_eq!(ancestors(&all, &x).len(), 2);
    }

    #[test]
    fn the_chain_skips_manager_sessions() {
        let mut m = info("m", "claude-code");
        m.manager = true;
        let mut a = info("a", "codex");
        a.handoff_from = Some("m".into());
        let all = vec![m, a.clone()];
        assert!(ancestors(&all, &a).is_empty());
    }

    fn screen_source() -> PacketSource {
        PacketSource {
            machine: "m".into(),
            session: "old".into(),
            name: "n".into(),
            agent: "opencode",
            profile: Some("opencode".into()),
            cwd: "/w".into(),
            permission_mode: None,
            no_sandbox: false,
            carried_mode: Some("ask".into()),
            fell_back: false,
            bypass_dropped: false,
            logs: vec![],
            summary_override: None,
            background: vec![],
            limit_hit: None,
            created_ms: 5,
            random: [7; 10],
            limits: crate::packet::Limits::default(),
        }
    }

    #[test]
    fn a_screen_source_yields_inputs_without_sessions_and_the_same_note() {
        let s = info("old", "opencode");
        let screen = vec!["building".to_string(), "done".to_string()];
        let inputs = prepare_inputs(&s, &[], Target::Codex, Some("#7"), &screen).unwrap();
        assert!(inputs.sessions.is_empty());
        assert_eq!(inputs.source, "opencode");
        assert_eq!(inputs.opts.target, "codex");
        assert_eq!(inputs.screen, screen);
        assert!(inputs.exports.is_empty());
        let note = prepare_note(&s, &[], Target::Codex, Some("#7"), &screen).unwrap();
        let again = build_screen("opencode", "old", &screen, &inputs.opts, "/w");
        assert_eq!(note.text, again);
        assert_eq!(note.task_ref.as_deref(), Some("#7"));
    }

    #[test]
    fn packet_for_uses_the_screen_builder_without_a_log_and_the_log_builder_with_one() {
        let s = info("old", "opencode");
        let screen = vec!["screen-marker-line".to_string()];
        let inputs = prepare_inputs(&s, &[], Target::Codex, None, &screen).unwrap();
        let to = PacketTo {
            agent: "codex",
            profile: "codex".into(),
        };
        let p = packet_for(&inputs, &screen_source(), &[], &to).unwrap();
        assert_eq!(p.from.agent, "opencode");
        assert_eq!(p.to.agent, "codex");
        assert!(p.summary.contains("screen-marker-line"));
        assert!(p.todos.is_empty());

        let session = crate::claude::parse(
            std::io::BufReader::new(&include_bytes!("../tests/fixtures/claude.jsonl")[..]),
            "fallback",
        );
        let with_log = Inputs {
            sessions: vec![session],
            screen: Vec::new(),
            ..inputs
        };
        let mut src = screen_source();
        src.agent = "claude";
        let p = packet_for(&with_log, &src, &[], &to).unwrap();
        assert!(!p.summary.contains("screen-marker-line"));
        assert!(!p.messages.is_empty());
    }

    #[test]
    fn cursor_agent_and_aider_are_supported_targets() {
        assert_eq!(
            Target::of_profile(Some("cursor-agent")),
            Some(Target::CursorAgent)
        );
        assert_eq!(Target::of_profile(Some("aider")), Some(Target::Aider));
        assert_eq!(
            target_for(Some("claude-code"), Some(Target::CursorAgent)).unwrap(),
            Target::CursorAgent
        );
        assert_eq!(
            target_for(Some("agy"), Some(Target::Aider)).unwrap(),
            Target::Aider
        );
        assert_eq!(Target::CursorAgent.rules(), ["AGENTS.md", "CLAUDE.md"]);
        assert_eq!(Target::Aider.rules(), ["AGENTS.md"]);
    }

    #[test]
    fn unsandboxed_claude_resolves_via_matching_pid_file() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let p = project(home);
        write_at(&p.join(format!("{MAIN}.jsonl")), LINE, 1000);
        pid_file(
            home,
            42,
            &format!("{{\"pid\":42,\"sessionId\":\"{MAIN}\"}}"),
            1000,
        );
        let mut s = info("a", "claude-code");
        s.no_sandbox = true;
        s.child_pid = 42;
        s.created_ms = 1_000_000;
        let roots = Roots::for_home(home);
        let got = log_in(&s, Agent::Claude, &roots).unwrap();
        assert!(got.ends_with(format!("{MAIN}.jsonl")));
    }

    #[test]
    fn prepare_inputs_with_session_falls_back_to_screen_when_transcript_missing_or_empty() {
        let mut s = info("old", "claude-code");
        s.no_sandbox = true;
        let screen = vec!["working on auth.rs".to_string()];
        let (inputs, warn) =
            prepare_inputs_with_session(&s, &[], Target::Codex, None, &screen, None).unwrap();
        assert!(inputs.sessions.is_empty());
        assert_eq!(inputs.screen, screen);
        assert!(warn.unwrap().contains("screen excerpt"));

        let empty_sess = Session {
            agent: Agent::Agy,
            id: "conv-empty".into(),
            cwd: Some("/w".into()),
            branch: None,
            plan: None,
            skipped: 0,
            turns: Vec::new(),
            todos: Vec::new(),
        };
        let (inputs2, warn2) = prepare_inputs_with_session(
            &info("old", "agy"),
            &[],
            Target::ClaudeCode,
            None,
            &screen,
            Some((empty_sess, None)),
        )
        .unwrap();
        assert!(inputs2.sessions.is_empty());
        assert!(warn2.unwrap().contains("no turns"));
    }

    #[test]
    fn agy_transcript_builds_structured_handoff_packet_for_claude_and_codex() {
        let log = concat!(
            "{\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"content\":\"<USER_REQUEST>Refactor billing service</USER_REQUEST>\"}\n",
            "{\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"content\":\"Updated billing.rs\",\"tool_calls\":[{\"name\":\"edit_file\",\"args\":{\"Path\":\"/w/src/billing.rs\"}}]}\n",
            "{\"source\":\"MODEL\",\"type\":\"TOOL_RESULT\",\"status\":\"DONE\",\"content\":\"ok\"}\n"
        );
        let sess = crate::agy::parse(std::io::BufReader::new(log.as_bytes()), "conv-agy-1");
        let s = info("old", "agy");
        let (inputs, warn) =
            prepare_inputs_with_session(&s, &[], Target::ClaudeCode, None, &[], Some((sess, None)))
                .unwrap();
        assert!(warn.is_none());
        assert_eq!(inputs.sessions.len(), 1);
        let mut src = screen_source();
        src.agent = "agy";
        let to = PacketTo {
            agent: "claude",
            profile: "claude-code".into(),
        };
        let p = packet_for(&inputs, &src, &[], &to).unwrap();
        assert_eq!(p.from.agent, "agy");
        assert_eq!(p.to.agent, "claude");
        assert!(p.files.edited.contains(&"src/billing.rs".to_string()));
        assert!(p
            .messages
            .iter()
            .any(|m| m.text.contains("Refactor billing service")));
        let rendered = crate::packet::render_prompt_limited(&p, 4096);
        assert!(rendered.contains("Refactor billing service"));
        assert!(rendered.contains("src/billing.rs"));
    }
}
