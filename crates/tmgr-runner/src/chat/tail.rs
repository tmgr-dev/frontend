use super::{lock, Chat};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tmgr_ipc::api::{SessionInfo, StateKind};
use tmgr_ipc::chat::{
    limits, ActivityState, Author, AuthorKind, ChatActivity, ChatMessage, MessageKind, RoomRef,
    SessionMeta, CHAT_V,
};
use tmgr_ipc::chat::{CaptureAgent, CaptureBlocked, CaptureState};
use tmgr_session::{switch, tail, Agent};
use tmgr_usage::consent::{capture_off_line, ConsentAgent, LogConsent, ReadLogs};

use crate::attach::{AskPoll, Format, StatusScan, TitleScan};

const RESOLVE_EVERY: Duration = Duration::from_secs(30);
const BACKFILL_BYTES: u64 = 4 << 20;
const BACKFILL_TURNS: usize = 30;
const PID_FILE_SLACK_MS: u64 = 2000;
const BACKFILL_TRIES: u32 = 3;
const NO_LOG_WARN_MS: u64 = 120_000;
const FINISHED_ACTIVITY_HOLD: Duration = Duration::from_secs(12);

fn tried() -> &'static Mutex<HashMap<String, u32>> {
    static T: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    T.get_or_init(Mutex::default)
}

fn warn_once(key: String, msg: &str) {
    static W: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    if lock(W.get_or_init(Mutex::default)).insert(key) {
        crate::daemon::log(msg);
    }
}

pub struct Tail {
    path: PathBuf,
    offset: u64,
    resolve_at: Instant,
    pub(super) meta: SessionMeta,
    title: Option<TitleScan>,
    status: Option<StatusScan>,
    sent: Option<ChatActivity>,
    finished_activity_until: Option<Instant>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    path: PathBuf,
    offset: u64,
    #[serde(default)]
    backfilled: bool,
}

impl Tail {
    pub(super) fn file_len(&self) -> Option<u64> {
        tail::len(&self.path).ok()
    }

    #[cfg(test)]
    pub(crate) fn placeholder() -> Tail {
        Tail {
            path: PathBuf::new(),
            offset: 0,
            resolve_at: Instant::now(),
            meta: SessionMeta::default(),
            title: None,
            status: None,
            sent: None,
            finished_activity_until: None,
        }
    }

    pub(super) fn asking(&self) -> bool {
        self.status.as_ref().is_some_and(StatusScan::is_asking)
    }

    pub(super) fn asking_poll(&self) -> Option<&AskPoll> {
        self.status.as_ref().and_then(StatusScan::asking_poll)
    }
}

pub(crate) fn agent_named(profile: Option<&str>, argv0: &str) -> Option<Agent> {
    match profile {
        Some("claude-code") => Some(Agent::Claude),
        Some("codex") => Some(Agent::Codex),
        Some(_) => None,
        None => match Path::new(argv0).file_name()?.to_str()? {
            "claude" => Some(Agent::Claude),
            "codex" => Some(Agent::Codex),
            _ => None,
        },
    }
}

fn agent_of(s: &SessionInfo) -> Option<Agent> {
    agent_named(
        s.profile.as_deref(),
        s.argv.first().map_or("", String::as_str),
    )
}

pub fn consent_agent_of(s: &SessionInfo) -> Option<ConsentAgent> {
    match agent_of(s) {
        Some(Agent::Claude) => return Some(ConsentAgent::Claude),
        Some(Agent::Codex) => return Some(ConsentAgent::Codex),
        _ => {}
    }
    let argv0 = s.argv.first().map_or("", String::as_str);
    if super::agy::agy_named(s.profile.as_deref(), argv0) {
        Some(ConsentAgent::Agy)
    } else if super::opencode::is_opencode(s) {
        Some(ConsentAgent::Opencode)
    } else {
        None
    }
}

pub(crate) const CONSENT_TTL: Duration = Duration::from_secs(1);

pub(crate) fn capture_block(agent: ConsentAgent, c: &LogConsent) -> Option<CaptureBlocked> {
    if agent.allowed(c) {
        return None;
    }
    let wire = match agent {
        ConsentAgent::Claude => CaptureAgent::Claude,
        ConsentAgent::Codex => CaptureAgent::Codex,
        ConsentAgent::Agy => CaptureAgent::Agy,
        ConsentAgent::Opencode => CaptureAgent::Opencode,
    };
    let state = match c.state {
        ReadLogs::Unset => CaptureState::Unset,
        ReadLogs::Denied => CaptureState::Denied,
        ReadLogs::Granted => CaptureState::Granted,
    };
    Some(CaptureBlocked { agent: wire, state })
}

fn capture_off_warning(
    chat: &Chat,
    s: &SessionInfo,
    agent: ConsentAgent,
    c: &LogConsent,
) -> Option<String> {
    capture_block(agent, c)?;
    lock(&chat.capture_warned)
        .insert(s.id.clone())
        .then(|| capture_off_line(agent, c.state))
}

fn state_path(dir: &Path, session: &str) -> PathBuf {
    dir.join(format!("tail-{session}.json"))
}

fn load(dir: &Path, session: &str) -> Option<Saved> {
    serde_json::from_slice(&fs::read(state_path(dir, session)).ok()?).ok()
}

fn save(dir: &Path, session: &str, t: &Tail) {
    let saved = Saved {
        path: t.path.clone(),
        offset: t.offset,
        backfilled: true,
    };
    let path = state_path(dir, session);
    let tmp = path.with_extension("json.tmp");
    let write = || -> std::io::Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        f.write_all(&serde_json::to_vec(&saved).unwrap_or_default())?;
        fs::rename(&tmp, &path)
    };
    if let Err(e) = write() {
        crate::daemon::log(&format!("chat: tail state of {session} not saved: {e}"));
    }
}

fn clip(text: String) -> String {
    if text.len() <= limits::MAX_BODY {
        return text;
    }
    let mut end = limits::MAX_BODY;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

fn update_meta(meta: &mut SessionMeta, profile: Option<&str>, usage: &tail::Usage) {
    meta.agent = profile.map(str::to_string);
    if let Some(model) = usage
        .model
        .as_deref()
        .filter(|m| m.len() <= limits::MAX_MODEL && m.bytes().all(|b| b.is_ascii_graphic()))
    {
        meta.model = Some(model.to_string());
    }
    if let Some(effort) = usage.effort.as_deref() {
        meta.effort = Some(effort.to_string());
    }
    if let Some(tokens) = usage.context_tokens {
        meta.context_tokens = Some(tokens);
        meta.context_pct = Some(match usage.context_window {
            Some(window) => ((tokens * 100 + window / 2) / window).min(100) as u8,
            None => crate::attach::status::ctx_percent(tokens),
        });
    }
}

pub(super) fn room_of(chat: &Chat, s: &SessionInfo) -> RoomRef {
    if s.manager {
        chat.manager_room()
    } else {
        chat.session_room(&s.id)
    }
}

const MANAGER_DEDUPE: u32 = 50;
const MIRROR_WINDOW_MS: u64 = 300_000;

pub(super) fn post(
    chat: &Chat,
    room: &RoomRef,
    s: &SessionInfo,
    meta: &SessionMeta,
    turn: tail::Turn,
) -> Result<(), String> {
    post_with_activity(chat, room, s, meta, turn, None)
}

pub(super) fn post_with_activity(
    chat: &Chat,
    room: &RoomRef,
    s: &SessionInfo,
    meta: &SessionMeta,
    turn: tail::Turn,
    pre_activity: Option<super::OrderedActivity>,
) -> Result<(), String> {
    let text = clip(turn.text);
    chat.mention_observe(room, turn.user, &text, Some(turn.end));
    if turn.user && chat.take_sent(&s.id, &text) {
        return Ok(());
    }
    let ts_ms = turn
        .ts
        .as_deref()
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .and_then(|t| u64::try_from(t.timestamp_millis()).ok())
        .unwrap_or_else(super::now_ms);
    if s.manager {
        if turn.user {
            return Ok(());
        }
        let since = ts_ms.saturating_sub(MIRROR_WINDOW_MS);
        let posted = chat
            .history(room, None, Some(MANAGER_DEDUPE))
            .unwrap_or_default()
            .iter()
            .any(|m| {
                m.author.kind == AuthorKind::Manager
                    && m.ts_ms >= since
                    && super::same_reply(&m.body_md, &text)
            });
        if posted {
            return Ok(());
        }
    }

    chat.append_with_activity(
        ChatMessage {
            secret_drop: None,
            artifact: None,
            dialog_ref: None,
            poll: None,
            v: CHAT_V,
            id: chat.mint_id(),
            room: room.clone(),
            author: Author {
                kind: AuthorKind::Session,
                id: s.id.clone(),
                machine: Some(chat.machine().to_string()),
                device: None,
                agent: s.profile.clone(),
            },
            ts_ms,
            kind: MessageKind::Text,
            body_md: text,
            attachments: Vec::new(),
            reply_to: None,
            decision: None,
            session_meta: Some(meta.clone()),
            user_turn: turn.user,
            mention: None,
        },
        pre_activity,
    )
    .map(|_| ())
}

fn turn_asked_s(ts: Option<&str>, fallback_s: u64) -> u64 {
    ts.and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .and_then(|t| u64::try_from(t.timestamp()).ok())
        .unwrap_or(fallback_s)
}

fn poll_turn_key(tool_use_id: &str) -> u64 {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(tool_use_id.as_bytes());
    u64::from_le_bytes(hash[..8].try_into().unwrap_or([0; 8]))
}

fn backfill(
    chat: &Chat,
    s: &SessionInfo,
    agent: Agent,
    t: &mut Tail,
    end: u64,
    legacy: bool,
    allow_questions: bool,
) -> bool {
    let room = room_of(chat, s);
    let Ok(start) = tail::backfill_start(&t.path, end, BACKFILL_BYTES) else {
        return false;
    };
    if start >= end {
        return true;
    }
    let window = usize::try_from(end - start).unwrap_or(usize::MAX);
    let Ok(batch) = tail::read_new(&t.path, agent, start, window) else {
        return false;
    };
    update_meta(&mut t.meta, s.profile.as_deref(), &batch.usage);
    let known: HashSet<String> = chat
        .history(&room, None, Some(200))
        .unwrap_or_default()
        .into_iter()
        .filter(|m| matches!(m.author.kind, AuthorKind::Session | AuthorKind::Owner))
        .map(|m| super::normalize(&m.body_md))
        .collect();
    let skip = batch.turns.len().saturating_sub(BACKFILL_TURNS);
    let profile = match agent {
        Agent::Claude => "claude-code",
        Agent::Codex => "codex",
        Agent::Agy => "agy",
        Agent::OpenCode => "opencode",
    };
    let now_s = super::now_ms() / 1000;
    let mut trailing_assistant: Option<crate::questions::TurnInput> = None;
    for turn in batch.turns.into_iter().skip(skip) {
        if allow_questions {
            if turn.user {
                chat.record_question_user(&s.id, profile, &turn.text);
                trailing_assistant = None;
            } else {
                trailing_assistant = Some(crate::questions::TurnInput {
                    user: chat.last_question_user(&s.id),
                    text: turn.text.clone(),
                    asked: Vec::new(),
                    turn: turn.end,
                    asked_s: turn_asked_s(turn.ts.as_deref(), now_s),
                });
            }
        }
        if known.contains(&super::normalize(&clip(turn.text.clone()))) {
            continue;
        }
        if post(chat, &room, s, &t.meta, turn).is_err() {
            return false;
        }
    }
    let next_offset = if legacy {
        end.max(batch.offset)
    } else {
        batch.offset
    };
    if allow_questions && trailing_assistant.is_some() {
        let q_turns: Vec<_> = trailing_assistant.into_iter().collect();
        if let Err(e) =
            chat.record_question_batch(&s.id, &q_turns, Some((&t.path, next_offset)), now_s)
        {
            crate::daemon::log(&format!(
                "questions: failed to record backfill for {}: {e}",
                s.id
            ));
            if e.kind() != std::io::ErrorKind::PermissionDenied {
                return false;
            }
        }
    }
    t.offset = next_offset;
    true
}

pub fn resolve_log(s: &SessionInfo, agent: Agent, home: &Path) -> Option<PathBuf> {
    switch::log_of(s, agent).ok().or_else(|| {
        if !s.no_sandbox {
            return None;
        }
        match agent {
            Agent::Claude => crate::attach::locate_unsandboxed_claude(
                home,
                &s.cwd,
                s.child_pid,
                s.created_ms.saturating_sub(PID_FILE_SLACK_MS),
            )
            .map(|(path, _)| path),
            Agent::Codex => {
                #[cfg(target_os = "macos")]
                // A resumed session can keep an old rollout open while newer sessions share its cwd.
                let open =
                    crate::questions::tail::locate_codex_rollout_for_pid(home, s.child_pid, &s.cwd);
                #[cfg(not(target_os = "macos"))]
                let open: Option<PathBuf> = None;
                open.or_else(|| crate::questions::tail::locate_codex_rollout(home, None, &s.cwd))
            }
            .filter(|p| {
                std::fs::metadata(p)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .is_some_and(|d| {
                        d.as_millis() as u64 >= s.created_ms.saturating_sub(PID_FILE_SLACK_MS)
                    })
            }),
            Agent::Agy | Agent::OpenCode => None,
        }
    })
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

fn is_unsandboxed_codex_without_id(s: &SessionInfo) -> bool {
    agent_of(s) == Some(Agent::Codex) && s.no_sandbox && s.agent_session_id.is_none()
}

fn born_after_ms(p: &Path, since: u64) -> bool {
    fs::metadata(p)
        .and_then(|m| m.created().or_else(|_| m.modified()))
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .is_some_and(|d| d.as_millis() as u64 >= since)
}

fn same_cwd_codex<'a>(
    s: &'a SessionInfo,
    sessions: &'a [SessionInfo],
) -> impl Iterator<Item = &'a SessionInfo> {
    sessions.iter().filter(move |p| {
        p.id != s.id && agent_of(p) == Some(Agent::Codex) && p.no_sandbox && p.cwd == s.cwd
    })
}

fn claimed_codex_rollouts(home: &Path, s: &SessionInfo, sessions: &[SessionInfo]) -> Vec<PathBuf> {
    same_cwd_codex(s, sessions)
        .filter_map(|p| p.agent_session_id.as_deref())
        .filter_map(|id| crate::questions::tail::locate_codex_rollout(home, Some(id), &s.cwd))
        .collect()
}

#[cfg_attr(target_os = "macos", allow(unused_variables))]
pub(crate) fn codex_conversation_id(
    home: &Path,
    s: &SessionInfo,
    sessions: &[SessionInfo],
) -> Option<String> {
    if agent_of(s) != Some(Agent::Codex) || !s.no_sandbox || s.state.kind == StateKind::Exited {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        crate::questions::tail::locate_codex_rollout_for_pid(home, s.child_pid, &s.cwd)
            .and_then(|open| codex_rollout_id(&open))
    }
    #[cfg(not(target_os = "macos"))]
    {
        sole_new_rollout_id(home, s, sessions)
    }
}

pub(crate) fn claude_conversation_id(home: &Path, s: &SessionInfo) -> Option<String> {
    if agent_of(s) != Some(Agent::Claude) || !s.no_sandbox || s.state.kind == StateKind::Exited {
        return None;
    }
    crate::attach::locate_unsandboxed_claude(
        home,
        &s.cwd,
        s.child_pid,
        s.created_ms.saturating_sub(PID_FILE_SLACK_MS),
    )
    .map(|(_, id)| id)
}

#[cfg(not(target_os = "macos"))]
fn sole_new_rollout_id(home: &Path, s: &SessionInfo, sessions: &[SessionInfo]) -> Option<String> {
    if same_cwd_codex(s, sessions).any(|p| p.agent_session_id.is_none()) {
        return None;
    }
    let claimed = claimed_codex_rollouts(home, s, sessions);
    let since = s.created_ms.saturating_sub(PID_FILE_SLACK_MS);
    let mut ids: Vec<String> = crate::questions::tail::locate_codex_rollouts_in_cwd(home, &s.cwd)
        .into_iter()
        .filter(|p| born_after_ms(p, since) && !claimed.iter().any(|c| same_file(c, p)))
        .filter_map(|p| codex_rollout_id(&p))
        .collect();
    ids.dedup();
    (ids.len() == 1).then(|| ids.remove(0))
}

fn assign_codex_rollout(
    home: &Path,
    s: &SessionInfo,
    sessions: &[SessionInfo],
    pinned: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<Option<PathBuf>> {
    if !is_unsandboxed_codex_without_id(s) || s.state.kind == StateKind::Exited {
        return None;
    }
    let mut group: Vec<&SessionInfo> = sessions
        .iter()
        .filter(|p| is_unsandboxed_codex_without_id(p) && p.cwd == s.cwd)
        .collect();
    group.sort_by(|a, b| (a.created_ms, &a.id).cmp(&(b.created_ms, &b.id)));
    let claimed = claimed_codex_rollouts(home, s, sessions);
    let live = group
        .iter()
        .filter(|p| p.state.kind != StateKind::Exited)
        .count();
    if live < 2 && (live == 0 || claimed.is_empty()) {
        return None;
    }
    #[cfg(target_os = "macos")]
    if let Some(open) =
        crate::questions::tail::locate_codex_rollout_for_pid(home, s.child_pid, &s.cwd)
    {
        return Some(Some(open));
    }
    let since = group[0].created_ms.saturating_sub(PID_FILE_SLACK_MS);
    let mut free: Vec<PathBuf> = crate::questions::tail::locate_codex_rollouts_in_cwd(home, &s.cwd)
        .into_iter()
        .filter(|p| born_after_ms(p, since) && !claimed.iter().any(|c| same_file(c, p)))
        .collect();
    let mut bound: Vec<(&str, PathBuf)> = Vec::new();
    for p in &group {
        if let Some(path) = pinned(&p.id)
            .filter(|path| path.is_file() && !bound.iter().any(|(_, b)| same_file(b, path)))
        {
            free.retain(|f| !same_file(f, &path));
            bound.push((p.id.as_str(), path));
        }
    }
    if let Some((_, path)) = bound.iter().find(|(id, _)| *id == s.id) {
        return Some(Some(path.clone()));
    }
    let mut free = free.into_iter();
    for p in group
        .iter()
        .filter(|p| p.state.kind != StateKind::Exited)
        .filter(|p| !bound.iter().any(|(id, _)| *id == p.id))
    {
        let next = free.next();
        if p.id == s.id {
            return Some(next);
        }
    }
    Some(None)
}

pub(crate) fn resolve_pinned_for_switch(
    s: &SessionInfo,
    agent: Agent,
    chat_dir: &Path,
) -> Option<tmgr_session::locate::PinnedFile> {
    let open_confined = |path: &Path| -> Option<tmgr_session::locate::PinnedFile> {
        if s.no_sandbox {
            tmgr_session::locate::PinnedFile::open(path).ok()
        } else {
            let jail = tmgr_ipc::dirs::homes_dir().ok()?.join(&s.id);
            tmgr_session::locate::PinnedFile::open_under(&jail, path).ok()
        }
    };
    if let Some(saved) = load(chat_dir, &s.id) {
        if let Some(pinned) = open_confined(&saved.path) {
            return Some(pinned);
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let path = resolve_log(s, agent, &home)?;
    open_confined(&path)
}

pub fn capture(chat: &Chat, sessions: &[SessionInfo]) -> Vec<(String, String)> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    capture_in(
        chat,
        sessions,
        &tmgr_usage::paths::Env::from_process(),
        home.as_deref(),
    )
}

fn capture_in(
    chat: &Chat,
    sessions: &[SessionInfo],
    env: &tmgr_usage::paths::Env,
    home: Option<&Path>,
) -> Vec<(String, String)> {
    let consent = tmgr_usage::consent::consent_read_only(env);
    chat.set_consent_snapshot(consent.unwrap_or_default(), Instant::now());
    for s in sessions
        .iter()
        .filter(|s| s.state.kind != StateKind::Exited)
    {
        let Some(agent) = consent_agent_of(s) else {
            continue;
        };
        let c = consent.unwrap_or_default();
        if capture_block(agent, &c).is_none() {
            lock(&chat.capture_warned).remove(&s.id);
        } else if let Some(line) = capture_off_warning(chat, s, agent, &c) {
            crate::daemon::log(&line);
        }
    }
    lock(&chat.capture_warned).retain(|id| {
        sessions
            .iter()
            .any(|s| s.id == *id && s.state.kind != StateKind::Exited)
    });
    let claude_allowed = consent
        .as_ref()
        .is_some_and(|c| c.allows(tmgr_usage::Tool::Claude, false));
    let codex_allowed = consent
        .as_ref()
        .is_some_and(|c| c.allows(tmgr_usage::Tool::Codex, false));
    let agy_allowed = consent.as_ref().is_some_and(|c| c.allows_agy());
    let opencode_allowed = consent.as_ref().is_some_and(|c| c.allows_opencode());
    chat.clear_denied_question_users(claude_allowed, codex_allowed, agy_allowed, opencode_allowed);
    let live_ids: Vec<&str> = sessions
        .iter()
        .filter(|s| s.state.kind != StateKind::Exited)
        .map(|s| s.id.as_str())
        .collect();
    chat.prune_question_users(&live_ids);
    let mut titles = capture_consenting_with_extra(
        chat,
        sessions,
        &|s, a| resolve_log(s, a, home?),
        &|agent| match agent {
            Agent::Claude => claude_allowed,
            Agent::Codex => codex_allowed,
            Agent::Agy => agy_allowed,
            Agent::OpenCode => opencode_allowed,
        },
        agy_allowed || opencode_allowed,
    );
    super::agy::capture(chat, sessions, agy_allowed);
    titles.extend(super::agy::titles(chat, sessions, agy_allowed));
    super::opencode::capture(chat, sessions, opencode_allowed);
    post_consent_hints(chat, sessions, &consent.unwrap_or_default());
    titles
}

pub fn conversation_ids(chat: &Chat, sessions: &[SessionInfo]) -> Vec<(String, String)> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let consent = tmgr_usage::consent::consent_read_only(&tmgr_usage::paths::Env::from_process());
    let codex_allowed = consent
        .as_ref()
        .is_some_and(|c| c.allows(tmgr_usage::Tool::Codex, false));
    let opencode_allowed = consent.as_ref().is_some_and(|c| c.allows_opencode());
    let claude_allowed = consent
        .as_ref()
        .is_some_and(|c| c.allows(tmgr_usage::Tool::Claude, false));
    conversation_ids_in(
        chat,
        sessions,
        &home,
        (codex_allowed, opencode_allowed, claude_allowed),
    )
}

fn conversation_ids_in(
    chat: &Chat,
    sessions: &[SessionInfo],
    home: &Path,
    (codex_allowed, opencode_allowed, claude_allowed): (bool, bool, bool),
) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for s in sessions
        .iter()
        .filter(|s| s.no_sandbox && s.state.kind != StateKind::Exited)
    {
        if s.agent_session_id.is_some() {
            if claude_allowed {
                if let Some(id) = claude_conversation_id(home, s)
                    .filter(|id| s.agent_session_id.as_deref() != Some(id))
                {
                    found.push((s.id.clone(), id));
                }
            }
            continue;
        }
        let argv0 = s.argv.first().map_or("", String::as_str);
        let id = if super::agy::agy_named(s.profile.as_deref(), argv0) {
            super::agy::presence_conversation_id(home, s.child_pid)
        } else if codex_allowed && agent_of(s) == Some(Agent::Codex) {
            codex_conversation_id(home, s, sessions)
        } else if claude_allowed {
            claude_conversation_id(home, s)
        } else {
            None
        };
        if let Some(id) = id {
            found.push((s.id.clone(), id));
        }
    }
    found.extend(super::opencode::conversation_ids(
        chat,
        sessions,
        opencode_allowed,
    ));
    found
}

fn post_consent_hints(chat: &Chat, sessions: &[SessionInfo], c: &tmgr_usage::consent::LogConsent) {
    use tmgr_usage::consent::ReadLogs;
    if c.state == ReadLogs::Denied {
        return;
    }
    for s in sessions
        .iter()
        .filter(|s| s.state.kind != StateKind::Exited)
    {
        let (kind, name, flag, allowed) = match s.profile.as_deref() {
            Some("agy") => ("agy", "Antigravity", "agy-allow", c.allows_agy()),
            Some("opencode") => (
                "opencode",
                "OpenCode",
                "opencode-allow",
                c.allows_opencode(),
            ),
            _ => continue,
        };
        if allowed {
            continue;
        }
        let steps = if c.state == ReadLogs::Granted {
            format!("`tmgr usage consent {flag}`")
        } else if c.claude || c.codex {
            format!("`tmgr usage consent allow` and `tmgr usage consent {flag}`")
        } else {
            format!(
                "`tmgr usage consent allow` (it also turns on Claude Code and Codex reading) and `tmgr usage consent {flag}`"
            )
        };
        let mut text = format!(
            "Replies are not mirrored to Manager chat because reading {name} transcripts is off. Run {steps} to turn it on."
        );
        if kind == "opencode" {
            text.push_str(" OpenCode is linked to a session only after you send one message to it from Manager chat.");
        }
        let digest = sha2::Sha256::digest(format!("consent-hint:{kind}:{}", s.id).as_bytes());
        let id = format!(
            "m_{}",
            digest[..16]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let _ = chat.system_once(&room_of(chat, s), &id, super::now_ms(), &text);
    }
}

fn activity_of(room: &RoomRef, s: &SessionInfo, scan: Option<&StatusScan>) -> ChatActivity {
    let working = s.state.kind == StateKind::Working;
    let short = |label: &str| crate::attach::status::mask_secrets(label);
    let current = scan
        .filter(|_| working)
        .and_then(|sc| sc.current_event().map(str::to_string))
        .map(|l| short(&l));
    ChatActivity {
        v: 1,
        room: room.clone(),
        state: if working {
            ActivityState::Working
        } else {
            ActivityState::Idle
        },
        current,
        used: scan.map_or_else(Vec::new, |sc| sc.used().iter().map(|l| short(l)).collect()),
        calls: scan.map_or_else(Vec::new, StatusScan::calls),
    }
}

fn retain_finished_activity(t: &mut Tail, event: ChatActivity, now: Instant) -> ChatActivity {
    let finished =
        event.state == ActivityState::Idle && (!event.used.is_empty() || !event.calls.is_empty());
    if finished {
        t.finished_activity_until = Some(now + FINISHED_ACTIVITY_HOLD);
        return event;
    }
    let blank = event.current.is_none() && event.used.is_empty() && event.calls.is_empty();
    if blank && t.finished_activity_until.is_some_and(|until| now < until) {
        if let Some(previous) = t.sent.as_ref().filter(|previous| {
            previous.state == ActivityState::Idle
                && (!previous.used.is_empty() || !previous.calls.is_empty())
        }) {
            return previous.clone();
        }
    }
    t.finished_activity_until = None;
    event
}

pub(crate) fn codex_rollout_id(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_suffix(".jsonl")?;
    if !stem.starts_with("rollout-") {
        return None;
    }
    let bytes = stem.as_bytes();
    if bytes.len() <= 37 || bytes[bytes.len() - 37] != b'-' {
        return None;
    }
    let candidate = stem.get(stem.len() - 36..)?;
    crate::resume::valid_resume_id(candidate).then(|| candidate.to_string())
}

fn codex_dir_of(path: &Path) -> Option<PathBuf> {
    let sessions = path
        .parent()?
        .ancestors()
        .find(|dir| dir.file_name().and_then(|n| n.to_str()) == Some("sessions"))?;
    let codex_dir = sessions.parent()?;
    (!codex_dir.as_os_str().is_empty()).then(|| codex_dir.to_path_buf())
}

fn codex_title_id(path: &Path, agent_session_id: Option<&str>) -> Option<String> {
    let from_path = codex_rollout_id(path);
    let from_session = agent_session_id
        .filter(|id| crate::resume::valid_resume_id(id))
        .map(str::to_string);
    match (from_path, from_session) {
        (Some(p), Some(s)) if p != s => None,
        (Some(p), _) => Some(p),
        (None, Some(s)) => Some(s),
        (None, None) => None,
    }
}

fn codex_title_target(
    path: &Path,
    agent_session_id: Option<&str>,
) -> Option<(PathBuf, PathBuf, String)> {
    let id = codex_title_id(path, agent_session_id)?;
    let root = codex_dir_of(path)?;
    let index = root.join("session_index.jsonl");
    Some((root, index, id))
}

fn title_scan(agent: Agent, path: &Path) -> Option<TitleScan> {
    if agent != Agent::Claude {
        return None;
    }
    let root = path.parent()?.to_path_buf();
    Some(TitleScan::new(
        Format::Claude,
        root,
        path.to_path_buf(),
        None,
    ))
}

pub fn capture_with(
    chat: &Chat,
    sessions: &[SessionInfo],
    resolve: &dyn Fn(&SessionInfo, Agent) -> Option<PathBuf>,
) -> Vec<(String, String)> {
    capture_consenting(chat, sessions, resolve, &|_| false)
}

pub fn capture_consenting(
    chat: &Chat,
    sessions: &[SessionInfo],
    resolve: &dyn Fn(&SessionInfo, Agent) -> Option<PathBuf>,
    reading_allowed: &dyn Fn(Agent) -> bool,
) -> Vec<(String, String)> {
    capture_consenting_with_extra(chat, sessions, resolve, reading_allowed, false)
}

fn capture_consenting_with_extra(
    chat: &Chat,
    sessions: &[SessionInfo],
    resolve: &dyn Fn(&SessionInfo, Agent) -> Option<PathBuf>,
    reading_allowed: &dyn Fn(Agent) -> bool,
    extra_allowed: bool,
) -> Vec<(String, String)> {
    chat.set_claude_read(reading_allowed(Agent::Claude));
    chat.set_activity_consent(
        reading_allowed(Agent::Claude) || reading_allowed(Agent::Codex) || extra_allowed,
    );
    let mut titles = Vec::new();
    let Some(store) = chat.store.as_ref() else {
        return titles;
    };
    let dir = store.dir();
    let mut tails = lock(&chat.tails);
    for s in sessions {
        let Some(agent) = agent_of(s) else {
            continue;
        };
        let exited = s.state.kind == StateKind::Exited;
        if exited && !tails.contains_key(&s.id) {
            continue;
        }
        let room = room_of(chat, s);
        if room.validate().is_err() {
            continue;
        }
        let due = tails
            .get(&s.id)
            .is_none_or(|t| t.resolve_at <= Instant::now());
        if due && !exited {
            let resolved = match std::env::var_os("HOME") {
                Some(home) => assign_codex_rollout(Path::new(&home), s, sessions, &|id| {
                    tails
                        .get(id)
                        .map(|t| t.path.clone())
                        .or_else(|| load(dir, id).map(|saved| saved.path))
                }),
                None => None,
            }
            .unwrap_or_else(|| resolve(s, agent));
            if let Some(path) = resolved {
                let changed = tails.get(&s.id).is_none_or(|t| t.path != path);
                if changed {
                    let (offset, backfill_from) = match load(dir, &s.id) {
                        Some(saved) if saved.path == path && saved.backfilled => {
                            (saved.offset, None)
                        }
                        Some(saved) if saved.path == path => {
                            (saved.offset, Some((saved.offset, true)))
                        }
                        _ => {
                            let end = tail::len(&path).unwrap_or(0);
                            (end, Some((end, false)))
                        }
                    };
                    let mut t = Tail {
                        title: None,
                        status: None,
                        sent: None,
                        finished_activity_until: None,
                        path,
                        offset,
                        resolve_at: Instant::now() + RESOLVE_EVERY,
                        meta: SessionMeta::default(),
                    };
                    if let Some((end, legacy)) = backfill_from {
                        if backfill(chat, s, agent, &mut t, end, legacy, reading_allowed(agent)) {
                            lock(tried()).remove(&s.id);
                        } else {
                            let n = {
                                let mut m = lock(tried());
                                let n = m.entry(s.id.clone()).or_insert(0);
                                *n += 1;
                                *n
                            };
                            warn_once(
                                format!("backfill-{}", s.id),
                                &format!("chat: history of session {} not read, will retry", s.id),
                            );
                            if n < BACKFILL_TRIES {
                                continue;
                            }
                            lock(tried()).remove(&s.id);
                        }
                    }
                    save(dir, &s.id, &t);
                    tails.insert(s.id.clone(), t);
                } else if let Some(t) = tails.get_mut(&s.id) {
                    t.resolve_at = Instant::now() + RESOLVE_EVERY;
                }
            } else if let Some(t) = tails.get_mut(&s.id) {
                t.resolve_at = Instant::now() + RESOLVE_EVERY;
            } else if super::now_ms().saturating_sub(s.created_ms) > NO_LOG_WARN_MS {
                warn_once(
                    format!("nolog-{}", s.id),
                    &format!("chat: no conversation file found for session {}", s.id),
                );
            }
        }
        let Some(t) = tails.get_mut(&s.id) else {
            continue;
        };
        if agent == Agent::Claude {
            if !reading_allowed(Agent::Claude) {
                t.title = None;
            } else if t.title.is_none() {
                t.title = title_scan(agent, &t.path);
            }
        }
        if agent == Agent::Codex {
            if reading_allowed(Agent::Codex) {
                match codex_title_target(&t.path, s.agent_session_id.as_deref()) {
                    Some((root, index, id)) => {
                        if !t
                            .title
                            .as_ref()
                            .is_some_and(|scan| scan.is_for(&index, Some(id.as_str())))
                        {
                            t.title = Some(TitleScan::new(Format::Codex, root, index, Some(id)));
                        }
                    }
                    None => t.title = None,
                }
            } else {
                t.title = None;
            }
        }
        if let Some(scan) = t.title.as_mut() {
            scan.poll();
            if let Some(found) = scan.title("").filter(|_| scan.caught_up()) {
                titles.push((s.id.clone(), found.text));
            }
        }
        if reading_allowed(agent) {
            if t.status.is_none() {
                t.status = t.path.parent().and_then(|root| {
                    let mut scan = match agent {
                        Agent::Claude => StatusScan::new(root.to_path_buf(), t.path.clone()),
                        Agent::Codex => StatusScan::new_codex(root.to_path_buf(), t.path.clone()),
                        Agent::Agy | Agent::OpenCode => return None,
                    };
                    scan.poll();
                    scan.take_finished();
                    Some(scan)
                });
            }
            let finished = t.status.as_mut().and_then(|scan| {
                scan.poll();
                scan.take_finished()
                    .map(|done| (done, scan.take_finished_calls()))
            });
            let event = match finished {
                Some((done, finished_calls)) => ChatActivity {
                    v: 1,
                    room: room.clone(),
                    state: ActivityState::Idle,
                    current: None,
                    used: done
                        .iter()
                        .map(|l| crate::attach::status::mask_secrets(l))
                        .collect(),
                    calls: finished_calls,
                },
                None => activity_of(&room, s, t.status.as_ref()),
            };
            let event = retain_finished_activity(t, event, Instant::now());
            if t.sent.as_ref() != Some(&event) {
                chat.publish_activity(&event);
                t.sent = Some(event);
            }
        } else {
            t.status = None;
            t.finished_activity_until = None;
            if t.sent
                .take()
                .is_some_and(|prev| prev != super::activity::blank_idle(&room))
            {
                chat.retire_activity(&room);
            }
        }
        let Ok(batch) = tail::read_new(&t.path, agent, t.offset, tail::WINDOW) else {
            continue;
        };
        update_meta(&mut t.meta, s.profile.as_deref(), &batch.usage);
        let allow_questions = reading_allowed(agent);
        let profile = match agent {
            Agent::Claude => "claude-code",
            Agent::Codex => "codex",
            Agent::Agy => "agy",
            Agent::OpenCode => "opencode",
        };
        let now_s = super::now_ms() / 1000;
        let mut q_turns = Vec::new();
        let mut failed = false;
        for turn in batch.turns {
            if allow_questions {
                if turn.user {
                    chat.record_question_user(&s.id, profile, &turn.text);
                } else {
                    q_turns.push(crate::questions::TurnInput {
                        user: chat.last_question_user(&s.id),
                        text: turn.text.clone(),
                        asked: Vec::new(),
                        turn: turn.end,
                        asked_s: turn_asked_s(turn.ts.as_deref(), now_s),
                    });
                }
            }
            if post(chat, &room, s, &t.meta, turn).is_err() {
                failed = true;
                break;
            }
        }
        if !failed && allow_questions {
            if let Some(poll) = t.asking_poll() {
                let asked: Vec<String> = poll
                    .questions
                    .iter()
                    .map(|q| q.question.clone())
                    .filter(|q| !q.trim().is_empty())
                    .collect();
                if !asked.is_empty() {
                    q_turns.push(crate::questions::TurnInput {
                        user: chat.last_question_user(&s.id),
                        text: String::new(),
                        asked,
                        turn: poll_turn_key(&poll.tool_use_id),
                        asked_s: now_s,
                    });
                }
            }
            if !q_turns.is_empty() {
                if let Err(e) = chat.record_question_batch(
                    &s.id,
                    &q_turns,
                    Some((&t.path, batch.offset)),
                    now_s,
                ) {
                    crate::daemon::log(&format!(
                        "questions: failed to record batch for {}: {e}",
                        s.id
                    ));
                    if e.kind() != std::io::ErrorKind::PermissionDenied {
                        failed = true;
                    }
                }
            }
        }
        if !failed && batch.offset != t.offset {
            t.offset = batch.offset;
            save(dir, &s.id, t);
        }
        let caught_up = !failed && tail::len(&t.path).is_ok_and(|len| len <= t.offset);
        chat.mention_pass(&room, caught_up);
    }
    tails.retain(|id, _| {
        sessions
            .iter()
            .any(|s| s.id == *id && s.state.kind != StateKind::Exited)
    });
    titles
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    fn info(id: &str, profile: &str, kind: &str) -> SessionInfo {
        serde_json::from_value(json!({
            "id": id, "name": "work", "argv": [profile], "cwd": "/x", "profile": profile,
            "state": {"kind": kind, "since_ms": 0, "detail": null},
            "created_ms": 1, "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2,
        }))
        .unwrap()
    }

    fn line(text: &str) -> String {
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}})
            .to_string()
            + "\n"
    }

    fn append(p: &Path, s: &str) {
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .unwrap();
        f.write_all(s.as_bytes()).unwrap();
    }

    fn bodies(chat: &Chat, id: &str) -> Vec<String> {
        chat.history(&chat.session_room(id), None, None)
            .unwrap()
            .into_iter()
            .map(|m| m.body_md)
            .collect()
    }

    const SID: &str = "s_abcdefghij";

    #[test]
    fn consent_hint_is_posted_once_per_session_without_granting() {
        use tmgr_usage::consent::{LogConsent, ReadLogs};
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let granted = LogConsent {
            state: ReadLogs::Granted,
            claude: true,
            codex: true,
            ..LogConsent::default()
        };
        let s = [
            info("s_opencode01", "opencode", "working"),
            info("s_agy0000001", "agy", "waiting"),
            info("s_claude0001", "claude-code", "working"),
            info("s_codex00001", "codex", "working"),
            info("s_exited0001", "opencode", "exited"),
        ];
        post_consent_hints(&chat, &s, &granted);
        post_consent_hints(&chat, &s, &granted);
        let oc = bodies(&chat, "s_opencode01");
        assert_eq!(oc.len(), 1);
        assert!(
            oc[0].contains("OpenCode") && oc[0].contains("`tmgr usage consent opencode-allow`")
        );
        assert!(!oc[0].contains("consent allow"));
        let agy = bodies(&chat, "s_agy0000001");
        assert_eq!(agy.len(), 1);
        assert!(agy[0].contains("agy-allow"));
        assert!(bodies(&chat, "s_claude0001").is_empty());
        assert!(bodies(&chat, "s_codex00001").is_empty());
        assert!(bodies(&chat, "s_exited0001").is_empty());
    }

    #[test]
    fn consent_hint_is_skipped_when_the_flag_is_on_or_reading_is_denied() {
        use tmgr_usage::consent::{LogConsent, ReadLogs};
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let s = [info("s_opencode01", "opencode", "working")];
        let on = LogConsent {
            state: ReadLogs::Granted,
            opencode: true,
            ..LogConsent::default()
        };
        post_consent_hints(&chat, &s, &on);
        let denied = LogConsent {
            state: ReadLogs::Denied,
            ..LogConsent::default()
        };
        post_consent_hints(&chat, &s, &denied);
        assert!(bodies(&chat, "s_opencode01").is_empty());
    }

    #[test]
    fn consent_hint_names_allow_when_reading_is_not_granted_yet() {
        use tmgr_usage::consent::LogConsent;
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let s = [info("s_opencode01", "opencode", "working")];
        post_consent_hints(&chat, &s, &LogConsent::default());
        let b = bodies(&chat, "s_opencode01");
        assert_eq!(b.len(), 1);
        assert!(b[0].contains("`tmgr usage consent allow`") && b[0].contains("opencode-allow"));
        assert!(b[0].contains("after you send one message"));
    }

    #[test]
    fn the_agent_title_follows_the_transcript_and_a_custom_one_wins() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        let granted = |_: Agent| true;
        assert!(capture_consenting(&chat, &s, &resolve, &granted).is_empty());
        append(
            &log,
            "{\"type\":\"ai-title\",\"aiTitle\":\"Fix the build\"}\n",
        );
        assert_eq!(
            capture_consenting(&chat, &s, &resolve, &granted),
            [(SID.to_string(), "Fix the build".to_string())]
        );
        append(
            &log,
            "{\"type\":\"custom-title\",\"customTitle\":\"Mine\"}\n",
        );
        assert_eq!(
            capture_consenting(&chat, &s, &resolve, &granted),
            [(SID.to_string(), "Mine".to_string())]
        );
    }

    #[test]
    fn capture_block_follows_each_agents_own_flag_and_the_global_state() {
        use tmgr_ipc::chat::{CaptureAgent, CaptureBlocked, CaptureState};
        use tmgr_usage::consent::{ConsentAgent, LogConsent, ReadLogs};
        let all = |state, on| LogConsent {
            state,
            claude: on,
            codex: on,
            agy: on,
            opencode: on,
            decided_at: None,
        };
        let blocked = |agent, state| Some(CaptureBlocked { agent, state });
        let cases = [
            (ConsentAgent::Claude, CaptureAgent::Claude),
            (ConsentAgent::Codex, CaptureAgent::Codex),
            (ConsentAgent::Agy, CaptureAgent::Agy),
            (ConsentAgent::Opencode, CaptureAgent::Opencode),
        ];
        for (agent, wire) in cases {
            assert_eq!(
                capture_block(agent, &all(ReadLogs::Unset, true)),
                blocked(wire, CaptureState::Unset)
            );
            assert_eq!(
                capture_block(agent, &all(ReadLogs::Denied, true)),
                blocked(wire, CaptureState::Denied)
            );
            assert_eq!(
                capture_block(agent, &all(ReadLogs::Granted, false)),
                blocked(wire, CaptureState::Granted)
            );
            assert_eq!(capture_block(agent, &all(ReadLogs::Granted, true)), None);
        }
        let other_on = LogConsent {
            state: ReadLogs::Granted,
            claude: true,
            codex: false,
            agy: true,
            opencode: false,
            decided_at: None,
        };
        assert_eq!(
            capture_block(ConsentAgent::Codex, &other_on),
            blocked(CaptureAgent::Codex, CaptureState::Granted)
        );
        assert_eq!(capture_block(ConsentAgent::Agy, &other_on), None);
    }

    #[test]
    fn consent_agent_comes_from_the_profile_or_a_profile_less_argv0() {
        use tmgr_usage::consent::ConsentAgent;
        let named = |profile: &str| info("s_detect0001", profile, "working");
        assert_eq!(
            consent_agent_of(&named("claude-code")),
            Some(ConsentAgent::Claude)
        );
        assert_eq!(consent_agent_of(&named("codex")), Some(ConsentAgent::Codex));
        assert_eq!(consent_agent_of(&named("agy")), Some(ConsentAgent::Agy));
        assert_eq!(
            consent_agent_of(&named("opencode")),
            Some(ConsentAgent::Opencode)
        );
        assert_eq!(consent_agent_of(&named("my-custom")), None);
        let bare: SessionInfo = serde_json::from_value(json!({
            "id": "s_detect0002", "name": "work", "argv": ["/usr/local/bin/opencode"],
            "cwd": "/x", "profile": null,
            "state": {"kind": "working", "since_ms": 0, "detail": null},
            "created_ms": 1, "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2,
        }))
        .unwrap();
        assert_eq!(consent_agent_of(&bare), Some(ConsentAgent::Opencode));
    }

    #[test]
    fn capture_off_warning_is_once_per_session_and_a_grant_applies_on_the_next_tick() {
        use tmgr_usage::consent::{ConsentAgent, ReadLogs};
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("usage");
        std::fs::create_dir_all(&dir).unwrap();
        let env = tmgr_usage::paths::Env {
            home: Some(t.path().to_path_buf()),
            vars: [("TMGR_USAGE_DIR".to_string(), dir.display().to_string())]
                .into_iter()
                .collect(),
        };
        let chat = Chat::open(&t.path().join("run"));
        let codex = [info(SID, "codex", "working")];
        let before = |s: &SessionInfo| {
            let c = chat.consent_snapshot().unwrap_or_default();
            capture_off_warning(&chat, s, consent_agent_of(s).unwrap(), &c)
        };
        assert_eq!(capture_in(&chat, &codex, &env, None), Vec::new());
        assert_eq!(chat.consent_snapshot().unwrap().state, ReadLogs::Unset);
        assert_eq!(
            before(&codex[0]),
            None,
            "capture_in already warned for this session"
        );
        assert!(capture_off_warning(
            &chat,
            &info("s_other00001", "agy", "working"),
            ConsentAgent::Agy,
            &chat.consent_snapshot().unwrap(),
        )
        .is_some());

        let store = tmgr_usage::store::Store::open(&tmgr_usage::paths::db_path(&dir)).unwrap();
        store
            .grant_agent(ConsentAgent::Codex, chrono::Utc::now())
            .unwrap();
        capture_in(&chat, &codex, &env, None);
        let c = chat.consent_snapshot().unwrap();
        assert_eq!(capture_block(ConsentAgent::Codex, &c), None);
    }

    #[test]
    fn a_grant_clears_the_block_after_the_ttl_without_a_capture_tick() {
        use tmgr_usage::consent::ConsentAgent;
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("usage");
        std::fs::create_dir_all(&dir).unwrap();
        let env = tmgr_usage::paths::Env {
            home: Some(t.path().to_path_buf()),
            vars: [("TMGR_USAGE_DIR".to_string(), dir.display().to_string())]
                .into_iter()
                .collect(),
        };
        let chat = Chat::open(&t.path().join("run"));
        let codex = [info(SID, "codex", "working")];
        capture_in(&chat, &codex, &env, None);
        let c = chat.consent_snapshot().unwrap();
        assert!(capture_block(ConsentAgent::Codex, &c).is_some());

        let store = tmgr_usage::store::Store::open(&tmgr_usage::paths::db_path(&dir)).unwrap();
        store
            .grant_agent(ConsentAgent::Codex, chrono::Utc::now())
            .unwrap();
        let now = Instant::now();
        chat.refresh_consent(&env, now);
        assert!(capture_block(ConsentAgent::Codex, &chat.consent_snapshot().unwrap()).is_some());
        chat.refresh_consent(&env, now + CONSENT_TTL + Duration::from_millis(1));
        assert_eq!(
            capture_block(ConsentAgent::Codex, &chat.consent_snapshot().unwrap()),
            None
        );
    }

    #[test]
    fn a_grant_forgets_the_warning_and_a_later_revoke_warns_again() {
        use tmgr_usage::consent::{ConsentChange, ReadLogs};
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("usage");
        std::fs::create_dir_all(&dir).unwrap();
        let env = tmgr_usage::paths::Env {
            home: Some(t.path().to_path_buf()),
            vars: [("TMGR_USAGE_DIR".to_string(), dir.display().to_string())]
                .into_iter()
                .collect(),
        };
        let chat = Chat::open(&t.path().join("run"));
        let codex = [info(SID, "codex", "working")];
        let store = tmgr_usage::store::Store::open(&tmgr_usage::paths::db_path(&dir)).unwrap();
        let set = |state| {
            store
                .change_log_consent(
                    &ConsentChange {
                        state: Some(state),
                        claude: None,
                        codex: None,
                        agy: None,
                        opencode: None,
                    },
                    chrono::Utc::now(),
                )
                .unwrap();
        };
        capture_in(&chat, &codex, &env, None);
        assert!(lock(&chat.capture_warned).contains(SID));
        set(ReadLogs::Granted);
        capture_in(&chat, &codex, &env, None);
        assert!(!lock(&chat.capture_warned).contains(SID));
        set(ReadLogs::Denied);
        capture_in(&chat, &codex, &env, None);
        assert!(lock(&chat.capture_warned).contains(SID));
        capture_in(&chat, &[], &env, None);
        assert!(lock(&chat.capture_warned).is_empty());
    }

    #[test]
    fn the_claude_title_is_read_only_with_log_consent() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        append(
            &log,
            "{\"type\":\"custom-title\",\"customTitle\":\"Secret\"}\n",
        );
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        let denied = |_: Agent| false;
        let granted = |_: Agent| true;
        assert!(capture_consenting(&chat, &s, &resolve, &denied).is_empty());
        assert!(capture_consenting(&chat, &s, &resolve, &denied).is_empty());
        assert!(lock(&chat.tails).get(SID).unwrap().title.is_none());
        let found = [(SID.to_string(), "Secret".to_string())];
        assert_eq!(capture_consenting(&chat, &s, &resolve, &granted), found);
        assert_eq!(capture_consenting(&chat, &s, &resolve, &granted), found);
        assert!(capture_consenting(&chat, &s, &resolve, &denied).is_empty());
        assert!(lock(&chat.tails).get(SID).unwrap().title.is_none());
        assert_eq!(capture_consenting(&chat, &s, &resolve, &granted), found);
    }

    fn tool_line(id: &str, name: &str, input: serde_json::Value) -> String {
        json!({"type": "assistant", "message": {"id": format!("m{id}"), "content": [
            {"type": "tool_use", "id": id, "name": name, "input": input}]}})
        .to_string()
            + "\n"
    }

    fn drain(rx: &super::super::ActivityRx) -> Vec<ChatActivity> {
        rx.take(Duration::ZERO)
    }

    #[test]
    fn finished_tools_survive_the_relay_flush_window_then_clear() {
        let mut tail = Tail::placeholder();
        let now = Instant::now();
        let room = RoomRef::manager("mx_1111111111111111");
        let finished = ChatActivity {
            v: 1,
            room: room.clone(),
            state: ActivityState::Idle,
            current: None,
            used: vec!["Bash: ls".into()],
            calls: Vec::new(),
        };
        assert_eq!(
            retain_finished_activity(&mut tail, finished.clone(), now),
            finished
        );
        tail.sent = Some(finished.clone());
        let blank = ChatActivity {
            used: Vec::new(),
            ..finished.clone()
        };
        assert_eq!(
            retain_finished_activity(&mut tail, blank.clone(), now + Duration::from_secs(3)),
            finished
        );
        let settling = ChatActivity {
            state: ActivityState::Working,
            ..blank.clone()
        };
        assert_eq!(
            retain_finished_activity(&mut tail, settling, now + Duration::from_secs(4)),
            finished
        );
        assert_eq!(
            retain_finished_activity(&mut tail, blank.clone(), now + Duration::from_secs(13)),
            blank
        );
    }

    #[test]
    fn activity_needs_consent_and_a_revoked_one_drops_the_scan() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        let allowed = Cell::new(false);
        let consent = |_: Agent| allowed.get();
        capture_consenting(&chat, &s, &resolve, &consent);
        append(&log, &tool_line("a", "Bash", json!({"command": "ls"})));
        capture_consenting(&chat, &s, &resolve, &consent);
        assert!(drain(&rx).is_empty());
        assert!(lock(&chat.tails).get(SID).unwrap().status.is_none());

        allowed.set(true);
        capture_consenting(&chat, &s, &resolve, &consent);
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].room, chat.session_room(SID));
        assert_eq!(got[0].state, ActivityState::Working);
        assert_eq!(got[0].current.as_deref(), Some("Bash: ls"));
        assert_eq!(got[0].used, ["Bash: ls"]);
        capture_consenting(&chat, &s, &resolve, &consent);
        assert!(drain(&rx).is_empty());

        allowed.set(false);
        capture_consenting(&chat, &s, &resolve, &consent);
        assert!(lock(&chat.tails).get(SID).unwrap().status.is_none());
        let last = drain(&rx);
        assert_eq!(last.len(), 1);
        assert!(last[0].current.is_none() && last[0].used.is_empty());
        append(&log, &tool_line("b", "Bash", json!({"command": "rm"})));
        capture_consenting(&chat, &s, &resolve, &consent);
        assert!(drain(&rx).is_empty());
    }

    #[test]
    fn codex_tool_calls_reach_chat_activity_without_becoming_chat_messages() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("rollout.jsonl");
        let sid = "s_codextools";
        append(
            &log,
            &(json!({"type":"event_msg","payload":{"type":"task_started"}}).to_string() + "\n"),
        );
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        let working = [info(sid, "codex", "working")];
        capture_consenting(&chat, &working, &resolve, &|_| true);
        drain(&rx);

        append(
            &log,
            &(json!({"type":"response_item","payload":{
                "type":"function_call","call_id":"call-1","name":"exec_command",
                "arguments":r#"{"cmd":"printf 'private customer text'"}"#
            }})
            .to_string()
                + "\n"),
        );
        capture_consenting(&chat, &working, &resolve, &|_| true);
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].state, ActivityState::Working);
        assert_eq!(got[0].current.as_deref(), Some("exec_command: printf"));
        assert_eq!(got[0].calls.len(), 1);
        assert_eq!(got[0].calls[0].name, "exec_command");
        assert!(got[0].calls[0].running);
        assert_eq!(got[0].calls[0].summary, "printf 'private customer text'");
        assert!(bodies(&chat, sid).is_empty());

        append(
            &log,
            &(json!({"type":"response_item","payload":{
                "type":"function_call_output","call_id":"call-1","output":"SECRET_CODEX_OUTPUT"
            }})
            .to_string()
                + "\n"),
        );
        capture_consenting(&chat, &working, &resolve, &|_| true);
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        assert!(!got[0].calls[0].running);
        assert!(got[0].calls[0].result.is_none());
        assert!(!format!("{got:?}").contains("SECRET_CODEX_OUTPUT"));
        assert!(bodies(&chat, sid).is_empty());
    }

    #[test]
    fn codex_exec_shows_nested_tool_name_and_keeps_finished_activity_briefly() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("rollout.jsonl");
        let sid = "s_codexnested";
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        let working = [info(sid, "codex", "working")];
        append(
            &log,
            &(json!({"type":"event_msg","payload":{"type":"task_started"}}).to_string() + "\n"),
        );
        capture_consenting(&chat, &working, &resolve, &|_| true);
        drain(&rx);
        append(
            &log,
            &(json!({"type":"response_item","payload":{
                "type":"custom_tool_call","call_id":"call-2","name":"exec",
                "input":"const secret = 'private-value'; await tools.exec_command({cmd: secret});"
            }})
            .to_string()
                + "\n"),
        );
        capture_consenting(&chat, &working, &resolve, &|_| true);
        let live = drain(&rx);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].current.as_deref(), Some("exec_command"));
        assert_eq!(live[0].calls.len(), 1);
        assert_eq!(live[0].calls[0].name, "exec_command");
        assert!(live[0].calls[0].summary.is_empty());
        assert!(live[0].calls[0].running);
        assert!(!format!("{live:?}").contains("private-value"));

        append(
            &log,
            &(json!({"type":"response_item","payload":{
                "type":"custom_tool_call_output","call_id":"call-2",
                "output":[{"type":"text","text":"private-value in tool result"}]
            }})
            .to_string()
                + "\n"),
        );
        append(
            &log,
            &(json!({"type":"event_msg","payload":{"type":"task_complete"}}).to_string() + "\n"),
        );
        let waiting = [info(sid, "codex", "waiting")];
        capture_consenting(&chat, &waiting, &resolve, &|_| true);
        let done = drain(&rx);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].state, ActivityState::Idle);
        assert_eq!(done[0].calls.len(), 1);
        assert!(!done[0].calls[0].running);
        assert!(!format!("{done:?}").contains("private-value"));
        assert!(bodies(&chat, sid).is_empty());
    }

    #[test]
    fn codex_exec_cells_and_patches_show_what_they_run_with_secrets_masked() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("rollout.jsonl");
        let sid = "s_codexdetail";
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        let working = [info(sid, "codex", "working")];
        append(
            &log,
            &(json!({"type":"event_msg","payload":{"type":"task_started"}}).to_string() + "\n"),
        );
        capture_consenting(&chat, &working, &resolve, &|_| true);
        drain(&rx);
        let tok = format!("{}_{}", "ghp", "1234567890abcdef");
        let cell = format!(
            r#"const r = await tools.exec_command({{"cmd":"GITHUB_TOKEN={tok} cargo test -p tmgr-runner","workdir":"/w"}}); text(r.output);"#
        );
        let patch = "*** Begin Patch\n*** Update File: /Users/someone/p/src/a.rs\n@@\n-SECRET_OLD\n+SECRET_NEW\n*** End Patch";
        for (id, name, input) in [("c1", "exec", cell.as_str()), ("c2", "apply_patch", patch)] {
            append(
                &log,
                &(json!({"type":"response_item","payload":{
                    "type":"custom_tool_call","call_id":id,"name":name,"input":input
                }})
                .to_string()
                    + "\n"),
            );
        }
        capture_consenting(&chat, &working, &resolve, &|_| true);
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        let calls = &got[0].calls;
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "exec_command");
        assert_eq!(calls[0].summary, "GITHUB_TOKEN=… cargo test -p tmgr-runner");
        assert_eq!(calls[1].name, "apply_patch");
        assert_eq!(calls[1].summary, "Update ~/p/src/a.rs");
        assert_eq!(got[0].current.as_deref(), Some("apply_patch: a.rs"));
        let wire = format!("{got:?}");
        for leaked in [&tok, "SECRET_OLD", "SECRET_NEW", "someone"] {
            assert!(!wire.contains(leaked), "{leaked}");
        }
        assert!(bodies(&chat, sid).is_empty());
    }

    #[test]
    fn activity_is_never_a_chat_message_and_never_reaches_chat_subscribers() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let pushes = chat.subscribe();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_consenting(&chat, &s, &resolve, &|_| true);
        let before = bodies(&chat, SID);
        let rx = chat.subscribe_activity();
        append(&log, &tool_line("a", "Bash", json!({"command": "ls"})));
        capture_consenting(&chat, &s, &resolve, &|_| true);
        assert_eq!(drain(&rx).len(), 1);
        assert_eq!(bodies(&chat, SID), before);
        assert!(pushes.try_iter().all(|p| p.message.body_md != "Bash: ls"));
        assert_eq!(pushes.try_iter().count(), 0);
    }

    #[test]
    fn the_idle_state_has_no_current_tool_and_codex_ignores_claude_lines() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        let claude = [info(SID, "claude-code", "working")];
        append(&log, &tool_line("a", "Bash", json!({"command": "ls"})));
        capture_consenting(&chat, &claude, &resolve, &|_| true);
        drain(&rx);
        let waiting = [info(SID, "claude-code", "waiting")];
        capture_consenting(&chat, &waiting, &resolve, &|_| true);
        let got = drain(&rx);
        assert_eq!(got[0].state, ActivityState::Idle);
        assert_eq!(got[0].current, None);

        let codex_id = "s_codexcodex";
        let codex = [info(codex_id, "codex", "working")];
        capture_consenting(&chat, &codex, &resolve, &|_| true);
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].state, ActivityState::Working);
        assert_eq!(got[0].current, None);
        assert!(got[0].used.is_empty());
        assert!(lock(&chat.tails).get(codex_id).unwrap().status.is_some());
    }

    #[test]
    fn activity_labels_are_short_masked_and_carry_contents_only_in_the_edit_diff() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_consenting(&chat, &s, &resolve, &|_| true);
        let long = "x".repeat(500);
        append(
            &log,
            &tool_line(
                "a",
                "Bash",
                json!({"command": format!("curl -H 'Authorization: Bearer abc123' {long}")}),
            ),
        );
        append(
            &log,
            &tool_line(
                "b",
                "Write",
                json!({"file_path": "/x/notes.txt", "content": "FILECONTENTS"}),
            ),
        );
        append(
            &log,
            &(json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "b", "content": "TOOLOUTPUT"}]}})
            .to_string()
                + "\n"),
        );
        capture_consenting(&chat, &s, &resolve, &|_| true);
        let mut got = drain(&rx);
        assert_eq!(got[0].calls[1].diff.as_deref(), Some("+FILECONTENTS"));
        for c in &mut got[0].calls {
            c.diff = None;
        }
        let wire = serde_json::to_string(&got).unwrap();
        for leaked in ["abc123", "FILECONTENTS", "TOOLOUTPUT"] {
            assert!(!wire.contains(leaked), "{leaked}");
        }
        assert!(got[0].used.len() == 2 && got[0].used[1] == "Write: notes.txt");
        assert!(got[0]
            .used
            .iter()
            .all(|l| l.chars().count() <= crate::attach::status::ACTIVITY_MAX));
    }

    #[test]
    fn calls_carry_masked_summaries_and_results_only_for_listing_tools() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_consenting(&chat, &s, &resolve, &|_| true);
        append(&log, &tool_line("a", "Bash", json!({"command": "ls -la"})));
        append(
            &log,
            &tool_line("b", "Read", json!({"file_path": "/x/notes.txt"})),
        );
        append(
            &log,
            &(json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "a", "content": "file1\nfile2"},
                {"type": "tool_result", "tool_use_id": "b", "content": "FILECONTENTS"}]}})
            .to_string()
                + "\n"),
        );
        append(&log, &tool_line("c", "Grep", json!({"pattern": "fn main"})));
        capture_consenting(&chat, &s, &resolve, &|_| true);
        let got = drain(&rx);
        let calls = &got[0].calls;
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].summary, "ls -la");
        assert_eq!(calls[0].result.as_deref(), Some("file1\nfile2"));
        assert!(!calls[0].running);
        assert_eq!(calls[1].summary, "/x/notes.txt");
        assert_eq!(calls[1].result, None);
        assert!(calls[2].running && calls[2].result.is_none());
        assert_eq!(calls.iter().map(|c| c.n).collect::<Vec<_>>(), [1, 2, 3]);
        let wire = serde_json::to_string(&got).unwrap();
        assert!(!wire.contains("FILECONTENTS"));
    }

    #[test]
    fn edits_and_writes_carry_a_masked_diff_and_failed_or_sensitive_ones_do_not() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_consenting(&chat, &s, &resolve, &|_| true);
        append(
            &log,
            &tool_line(
                "a",
                "Edit",
                json!({"file_path": "/Users/bob/p/a.rs", "old_string": "fn a() {\n    1\n}",
                       "new_string": "fn a() {\n    let token = \"ghp_abcdefghijklmnop1234\";\n}"}),
            ),
        );
        append(
            &log,
            &tool_line(
                "b",
                "Write",
                json!({"file_path": "/p/b.md", "content": "# B\nbody"}),
            ),
        );
        append(
            &log,
            &tool_line(
                "c",
                "Edit",
                json!({"file_path": "/p/.env", "old_string": "A=1", "new_string": "A=2"}),
            ),
        );
        append(
            &log,
            &tool_line(
                "d",
                "Edit",
                json!({"file_path": "/p/d.rs", "old_string": "x", "new_string": "y"}),
            ),
        );
        append(
            &log,
            &(json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "a", "content": "updated"},
                {"type": "tool_result", "tool_use_id": "b", "content": "created"},
                {"type": "tool_result", "tool_use_id": "c", "content": "updated"},
                {"type": "tool_result", "tool_use_id": "d", "content": "no match", "is_error": true}]}})
            .to_string()
                + "\n"),
        );
        capture_consenting(&chat, &s, &resolve, &|_| true);
        let got = drain(&rx);
        let calls = &got.last().unwrap().calls;
        let diff = calls[0].diff.as_deref().unwrap();
        assert!(
            diff.starts_with(" fn a() {\n-    1\n+    let token"),
            "{diff}"
        );
        assert!(diff.ends_with("\n }"), "{diff}");
        assert!(!diff.contains("abcdefghijklmnop1234"), "{diff}");
        assert_eq!(calls[0].result, None);
        assert_eq!(calls[1].diff.as_deref(), Some("+# B\n+body"));
        assert_eq!(calls[2].diff, None);
        assert!(calls[3].error);
        assert_eq!(calls[3].diff, None);
    }

    #[test]
    fn revoking_consent_sends_one_blank_idle_event_and_nothing_else() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        let allowed = Cell::new(true);
        let consent = |_: Agent| allowed.get();
        capture_consenting(&chat, &s, &resolve, &consent);
        append(&log, &tool_line("a", "Bash", json!({"command": "ls"})));
        capture_consenting(&chat, &s, &resolve, &consent);
        allowed.set(false);
        capture_consenting(&chat, &s, &resolve, &consent);
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].room, chat.session_room(SID));
        assert_eq!(got[0].state, ActivityState::Idle);
        assert_eq!(got[0].current, None);
        assert!(got[0].used.is_empty());
        capture_consenting(&chat, &s, &resolve, &consent);
        assert!(drain(&rx).is_empty());
    }

    #[test]
    fn tools_and_the_final_answer_in_one_window_still_report_the_finished_turns_tools() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_consenting(&chat, &s, &resolve, &|_| true);
        drain(&rx);
        let mut chunk = tool_line("a", "Bash", json!({"command": "cargo test -p x"}));
        chunk += &(json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "a", "content": "ok"}]}})
        .to_string()
            + "\n");
        chunk += &(json!({"type": "assistant", "message": {"id": "fin", "stop_reason": "end_turn",
            "content": [{"type": "text", "text": "done"}]}})
        .to_string()
            + "\n");
        append(&log, &chunk);
        capture_consenting(&chat, &s, &resolve, &|_| true);
        let got = drain(&rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].state, ActivityState::Idle);
        assert_eq!(got[0].current, None);
        assert_eq!(got[0].used, ["Bash: cargo test"]);
        capture_consenting(&chat, &s, &resolve, &|_| true);
        let after = drain(&rx);
        assert!(after.iter().all(|e| e.used.is_empty()));
    }

    #[test]
    fn a_finished_turn_already_in_the_log_when_the_scan_starts_is_not_replayed() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let rx = chat.subscribe_activity();
        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        append(&log, &tool_line("a", "Bash", json!({"command": "ls"})));
        append(
            &log,
            &(json!({"type": "assistant", "message": {"id": "fin", "stop_reason": "end_turn",
                "content": [{"type": "text", "text": "done"}]}})
            .to_string()
                + "\n"),
        );
        let s = [info(SID, "claude-code", "waiting")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_consenting(&chat, &s, &resolve, &|_| true);
        assert!(drain(&rx).iter().all(|e| e.used.is_empty()));
    }

    fn manager_info() -> SessionInfo {
        let mut s = info(SID, "claude-code", "working");
        s.manager = true;
        s
    }

    fn manager_bodies(chat: &Chat) -> Vec<String> {
        chat.history(&chat.manager_room(), None, None)
            .unwrap()
            .into_iter()
            .map(|m| m.body_md)
            .collect()
    }

    #[test]
    fn a_manager_sessions_replies_land_in_the_manager_room_without_user_turns() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("old"));
        let s = [manager_info()];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        append(
            &log,
            &(json!({"type": "user", "message": {"content": "do it"}}).to_string() + "\n"),
        );
        append(&log, &line("done"));
        capture_with(&chat, &s, &resolve);
        assert_eq!(manager_bodies(&chat), ["old", "done"]);
        assert!(bodies(&chat, SID).is_empty());
    }

    #[test]
    fn a_manager_reply_already_posted_with_post_message_is_not_duplicated() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("old"));
        let s = [manager_info()];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        chat.post(
            chat.manager_room(),
            Author {
                kind: AuthorKind::Manager,
                id: "manager".into(),
                machine: None,
                device: None,
                agent: None,
            },
            "All sessions are idle".into(),
            None,
            Vec::new(),
        )
        .unwrap();
        append(&log, &line("All sessions are idle"));
        capture_with(&chat, &s, &resolve);
        assert_eq!(manager_bodies(&chat), ["old", "All sessions are idle"]);
    }

    fn post_as_manager(chat: &Chat, body: &str) {
        chat.post(
            chat.manager_room(),
            Author {
                kind: AuthorKind::Manager,
                id: "manager".into(),
                machine: None,
                device: None,
                agent: None,
            },
            body.into(),
            None,
            Vec::new(),
        )
        .unwrap();
    }

    #[test]
    fn a_mirrored_reply_with_emphasis_and_an_extra_line_is_not_a_second_message() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("old"));
        let s = [manager_info()];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        let posted = "**All three sessions are idle right now.** Nothing is waiting for your approval.\n\nNotify: no";
        post_as_manager(&chat, posted);
        append(
            &log,
            &line("All three sessions are idle right now. Nothing is waiting for your approval.\n\nMirrored into the UI room.\n\nNotify: no"),
        );
        capture_with(&chat, &s, &resolve);
        assert_eq!(manager_bodies(&chat), ["old", posted]);
    }

    #[test]
    fn an_intermediate_mirrored_line_does_not_hide_an_earlier_post() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("old"));
        let s = [manager_info()];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        let posted = "All sessions are idle and nothing is waiting for approval.";
        post_as_manager(&chat, posted);
        append(&log, &line("Checking one more thing."));
        append(&log, &line(posted));
        capture_with(&chat, &s, &resolve);
        assert_eq!(
            manager_bodies(&chat),
            ["old", posted, "Checking one more thing."]
        );
    }

    #[test]
    fn an_owner_message_between_the_post_and_its_mirror_does_not_show_the_reply_twice() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("old"));
        let s = [manager_info()];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        let posted = "All sessions are idle and nothing is waiting for approval.";
        post_as_manager(&chat, posted);
        chat.post(
            chat.manager_room(),
            Chat::owner(),
            "status?".into(),
            None,
            Vec::new(),
        )
        .unwrap();
        append(&log, &line(posted));
        capture_with(&chat, &s, &resolve);
        assert_eq!(manager_bodies(&chat), ["old", posted, "status?"]);
    }

    #[test]
    fn a_repeated_manager_reply_is_kept() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("old"));
        let s = [manager_info()];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        append(&log, &line("Done."));
        capture_with(&chat, &s, &resolve);
        append(&log, &line("Done."));
        capture_with(&chat, &s, &resolve);
        assert_eq!(manager_bodies(&chat), ["old", "Done.", "Done."]);
    }

    #[test]
    fn a_raw_claude_command_without_a_profile_still_gets_its_history() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("first"));
        let mut s = info(SID, "claude-code", "working");
        s.profile = None;
        s.argv = vec![
            "/usr/local/bin/claude".into(),
            "--permission-mode".into(),
            "bypassPermissions".into(),
        ];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &[s], &resolve);
        assert_eq!(bodies(&chat, SID), ["first"]);
    }

    #[test]
    fn a_session_without_the_sandbox_is_read_through_its_pid_file() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let id = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
        let cwd = "/work/app";
        let proj = home.join(".claude/projects").join("-work-app");
        fs::create_dir_all(&proj).unwrap();
        fs::create_dir_all(home.join(".claude/sessions")).unwrap();
        fs::write(
            home.join(".claude/sessions/2.json"),
            json!({"pid": 2, "sessionId": id}).to_string(),
        )
        .unwrap();
        append(&proj.join(format!("{id}.jsonl")), &line("hello"));
        let mut s = info(SID, "claude-code", "working");
        s.no_sandbox = true;
        s.cwd = cwd.into();
        let chat = Chat::open(&t.path().join("run"));
        capture_with(&chat, &[s.clone()], &|s, a| resolve_log(s, a, &home));
        append(&proj.join(format!("{id}.jsonl")), &line("more"));
        capture_with(&chat, &[s], &|s, a| resolve_log(s, a, &home));
        assert_eq!(bodies(&chat, SID), ["hello", "more"]);
    }

    #[test]
    fn a_codex_session_without_the_sandbox_is_read_through_its_rollout() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let day = home.join(".codex/sessions/2026/11/24");
        fs::create_dir_all(&day).unwrap();
        let rollout =
            day.join("rollout-2026-11-24T20-00-00-0199a213-81c0-7800-8aa1-bbab2a035a53.jsonl");
        let reply = |text: &str| {
            json!({"type": "response_item", "payload": {"type": "message", "role": "assistant",
                "content": [{"type": "output_text", "text": text}]}})
            .to_string()
                + "\n"
        };
        append(
            &rollout,
            &(json!({"type": "session_meta", "payload": {"cwd": "/work/app"}}).to_string() + "\n"),
        );
        append(&rollout, &reply("hello"));
        let mut s = info(SID, "codex", "working");
        s.no_sandbox = true;
        s.cwd = "/work/app".into();
        let chat = Chat::open(&t.path().join("run"));
        capture_with(&chat, &[s.clone()], &|s, a| resolve_log(s, a, &home));
        append(&rollout, &reply("more"));
        capture_with(&chat, &[s], &|s, a| resolve_log(s, a, &home));
        assert_eq!(bodies(&chat, SID), ["hello", "more"]);
    }

    fn codex_rollout(home: &Path, name: &str, cwd: &str, reply: &str) -> PathBuf {
        let day = home.join(".codex/sessions/2026/12/07");
        fs::create_dir_all(&day).unwrap();
        let path = day.join(name);
        append(
            &path,
            &(json!({"type": "session_meta", "payload": {"cwd": cwd}}).to_string() + "\n"),
        );
        append(
            &path,
            &(json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": reply}]}}).to_string() + "\n"),
        );
        path
    }

    fn unsandboxed_codex(id: &str, created_ms: u64) -> SessionInfo {
        let mut s = info(id, "codex", "working");
        s.no_sandbox = true;
        s.cwd = "/work/app".into();
        s.created_ms = created_ms;
        s
    }

    const R1: &str = "rollout-2026-12-07T16-54-22-01a2516d-87e2-7101-b369-8d8bdf103657.jsonl";
    const R2: &str = "rollout-2026-12-07T16-54-44-01a2516d-ddb9-7f10-9ad3-bbe99b2c3f58.jsonl";

    fn assigned(
        home: &Path,
        s: &SessionInfo,
        all: &[SessionInfo],
        pins: &[(&str, &Path)],
    ) -> Option<Option<PathBuf>> {
        assign_codex_rollout(home, s, all, &|id| {
            pins.iter()
                .find(|(p, _)| *p == id)
                .map(|(_, path)| path.to_path_buf())
        })
    }

    #[test]
    fn two_unsandboxed_codex_sessions_in_one_folder_get_their_own_rollouts_in_any_order() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let first = codex_rollout(&home, R1, "/work/app", "reply of the first");
        let a = unsandboxed_codex("s_aaaaaaaaaa", 1);
        let b = unsandboxed_codex("s_bbbbbbbbbb", 2);
        for all in [[a.clone(), b.clone()], [b.clone(), a.clone()]] {
            assert_eq!(assigned(&home, &a, &all, &[]), Some(Some(first.clone())));
            assert_eq!(assigned(&home, &b, &all, &[]), Some(None));
        }
        let second = codex_rollout(&home, R2, "/work/app", "reply of the second");
        let all = [b.clone(), a.clone()];
        assert_eq!(assigned(&home, &a, &all, &[]), Some(Some(first)));
        assert_eq!(assigned(&home, &b, &all, &[]), Some(Some(second)));
    }

    #[test]
    fn a_saved_binding_is_kept_and_counts_as_a_claim_after_a_restart() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let first = codex_rollout(&home, R1, "/work/app", "reply of the first");
        let second = codex_rollout(&home, R2, "/work/app", "reply of the second");
        let a = unsandboxed_codex("s_aaaaaaaaaa", 1);
        let b = unsandboxed_codex("s_bbbbbbbbbb", 2);
        let all = [b.clone(), a.clone()];
        let pins = [("s_aaaaaaaaaa", second.as_path())];
        assert_eq!(assigned(&home, &a, &all, &pins), Some(Some(second.clone())));
        assert_eq!(assigned(&home, &b, &all, &pins), Some(Some(first)));
    }

    #[test]
    fn two_sessions_saved_on_the_same_rollout_are_split_and_an_exited_peer_keeps_its_claim() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let first = codex_rollout(&home, R1, "/work/app", "reply of the first");
        let second = codex_rollout(&home, R2, "/work/app", "reply of the second");
        let a = unsandboxed_codex("s_aaaaaaaaaa", 1);
        let b = unsandboxed_codex("s_bbbbbbbbbb", 2);
        let all = [a.clone(), b.clone()];
        let pins = [
            ("s_aaaaaaaaaa", first.as_path()),
            ("s_bbbbbbbbbb", first.as_path()),
        ];
        assert_eq!(assigned(&home, &a, &all, &pins), Some(Some(first.clone())));
        assert_eq!(assigned(&home, &b, &all, &pins), Some(Some(second.clone())));
        let mut gone = unsandboxed_codex("s_gone000000", 0);
        gone.state.kind = StateKind::Exited;
        let c = unsandboxed_codex("s_cccccccccc", 3);
        let all = [gone, a, b, c.clone()];
        let pins = [
            ("s_gone000000", first.as_path()),
            ("s_aaaaaaaaaa", second.as_path()),
        ];
        assert_eq!(assigned(&home, &c, &all, &pins), Some(None));
    }

    #[test]
    fn a_single_unsandboxed_codex_session_or_one_with_an_id_uses_the_normal_lookup() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let a = unsandboxed_codex("s_aaaaaaaaaa", 1);
        assert_eq!(assigned(&home, &a, std::slice::from_ref(&a), &[]), None);
        let mut b = unsandboxed_codex("s_bbbbbbbbbb", 2);
        b.agent_session_id = Some("01a2516d-87e2-7101-b369-8d8bdf103657".into());
        assert_eq!(assigned(&home, &a, &[a.clone(), b.clone()], &[]), None);
        assert_eq!(assigned(&home, &b, &[a, b.clone()], &[]), None);
    }

    #[test]
    fn a_rollout_claimed_by_a_recorded_id_is_never_handed_to_a_sibling() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let first = codex_rollout(&home, R1, "/work/app", "reply of the first");
        let mut a = unsandboxed_codex("s_aaaaaaaaaa", 1);
        a.agent_session_id = Some("01a2516d-87e2-7101-b369-8d8bdf103657".into());
        let b = unsandboxed_codex("s_bbbbbbbbbb", 2);
        let all = [a.clone(), b.clone()];
        assert_eq!(assigned(&home, &b, &all, &[]), Some(None));
        let second = codex_rollout(&home, R2, "/work/app", "reply of the second");
        assert_eq!(assigned(&home, &b, &all, &[]), Some(Some(second)));
        assert_eq!(assigned(&home, &a, &all, &[]), None);
        assert!(first.is_file());
    }

    fn live_codex(id: &str, created_ms: u64, cwd: &str) -> SessionInfo {
        let mut s = unsandboxed_codex(id, created_ms);
        s.cwd = cwd.into();
        s
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_codex_conversation_id_comes_from_the_one_new_rollout_of_the_folder() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let a = live_codex("s_aaaaaaaaaa", 1, "/work/app");
        assert_eq!(
            codex_conversation_id(&home, &a, std::slice::from_ref(&a)),
            None
        );
        codex_rollout(&home, R1, "/work/app", "x");
        codex_rollout(
            &home,
            "rollout-2026-12-07T16-00-00-01a2516d-0000-7000-8000-000000000000.jsonl",
            "/elsewhere",
            "x",
        );
        assert_eq!(
            codex_conversation_id(&home, &a, std::slice::from_ref(&a)).as_deref(),
            Some("01a2516d-87e2-7101-b369-8d8bdf103657")
        );
        codex_rollout(&home, R2, "/work/app", "y");
        assert_eq!(
            codex_conversation_id(&home, &a, std::slice::from_ref(&a)),
            None
        );
        let mut peer = live_codex("s_bbbbbbbbbb", 2, "/work/app");
        peer.agent_session_id = Some("01a2516d-87e2-7101-b369-8d8bdf103657".into());
        assert_eq!(
            codex_conversation_id(&home, &a, &[a.clone(), peer]).as_deref(),
            Some("01a2516d-ddb9-7f10-9ad3-bbe99b2c3f58")
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_codex_conversation_id_is_never_guessed_between_live_siblings_or_for_old_rollouts() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        codex_rollout(&home, R1, "/work/app", "x");
        let a = live_codex("s_aaaaaaaaaa", 1, "/work/app");
        let b = live_codex("s_bbbbbbbbbb", 2, "/work/app");
        assert_eq!(
            codex_conversation_id(&home, &a, &[a.clone(), b.clone()]),
            None
        );
        let mut gone = b.clone();
        gone.state.kind = StateKind::Exited;
        assert_eq!(codex_conversation_id(&home, &a, &[a.clone(), gone]), None);
        let late = live_codex(
            "s_cccccccccc",
            super::super::now_ms() + 3_600_000,
            "/work/app",
        );
        assert_eq!(
            codex_conversation_id(&home, &late, std::slice::from_ref(&late)),
            None
        );
        let mut sandboxed = a.clone();
        sandboxed.no_sandbox = false;
        assert_eq!(
            codex_conversation_id(&home, &sandboxed, std::slice::from_ref(&sandboxed)),
            None
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_codex_conversation_id_on_macos_comes_only_from_the_rollout_the_process_holds() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let held = codex_rollout(&home, R1, "/work/app", "x");
        codex_rollout(&home, R2, "/work/app", "y");
        let _open = fs::File::open(&held).unwrap();
        let mut a = live_codex("s_aaaaaaaaaa", 1, "/work/app");
        a.child_pid = std::process::id();
        let b = live_codex("s_bbbbbbbbbb", 2, "/work/app");
        assert_eq!(
            codex_conversation_id(&home, &a, &[a.clone(), b.clone()]).as_deref(),
            Some("01a2516d-87e2-7101-b369-8d8bdf103657")
        );
        assert_eq!(codex_conversation_id(&home, &b, &[a, b.clone()]), None);
        let lone = live_codex("s_cccccccccc", 1, "/other");
        codex_rollout(&home, R2, "/other", "z");
        assert_eq!(
            codex_conversation_id(&home, &lone, std::slice::from_ref(&lone)),
            None
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_codex_rollout_of_a_pid_is_found_in_its_subtree_and_never_among_several() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let held = codex_rollout(&home, R1, "/work/app", "x");
        let other = codex_rollout(&home, R2, "/work/app", "y");
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("exec 3<'{}'; sleep 30", held.display()))
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let found = crate::questions::tail::locate_codex_rollout_for_pid(
            &home,
            std::process::id(),
            "/work/app",
        );
        let _open = fs::File::open(&other).unwrap();
        let both = crate::questions::tail::locate_codex_rollout_for_pid(
            &home,
            std::process::id(),
            "/work/app",
        );
        child.kill().unwrap();
        let _ = child.wait();
        assert_eq!(
            found.and_then(|p| codex_rollout_id(&p)).as_deref(),
            Some("01a2516d-87e2-7101-b369-8d8bdf103657")
        );
        assert_eq!(both, None);
    }

    #[test]
    fn conversation_ids_need_consent_for_codex_but_not_for_agy() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let presence = home.join(".gemini/antigravity-cli/presence");
        fs::create_dir_all(&presence).unwrap();
        let _held = fs::File::create(presence.join("Ab12Cd34ef.lock")).unwrap();
        codex_rollout(&home, R1, "/work/app", "x");
        let mut agy = info("s_agyagyagy", "agy", "working");
        agy.no_sandbox = true;
        agy.child_pid = std::process::id();
        let codex = live_codex("s_codexcodex", 1, "/work/app");
        let chat = Chat::open(&t.path().join("run"));
        let all = [agy.clone(), codex.clone()];
        assert_eq!(
            conversation_ids_in(&chat, &all, &home, (false, false, false)),
            [("s_agyagyagy".to_string(), "Ab12Cd34ef".to_string())]
        );
        let mut expected = vec![("s_agyagyagy".to_string(), "Ab12Cd34ef".to_string())];
        if !cfg!(target_os = "macos") {
            expected.push((
                "s_codexcodex".to_string(),
                "01a2516d-87e2-7101-b369-8d8bdf103657".to_string(),
            ));
        }
        assert_eq!(
            conversation_ids_in(&chat, &all, &home, (true, false, false)),
            expected
        );
        let mut known = agy.clone();
        known.agent_session_id = Some("Zz99Yy88xx".into());
        let mut sandboxed = codex.clone();
        sandboxed.no_sandbox = false;
        assert!(
            conversation_ids_in(&chat, &[known, sandboxed], &home, (true, true, true)).is_empty()
        );
    }

    #[test]
    fn a_claude_conversation_id_comes_from_the_pid_file_and_needs_consent() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let id = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
        let proj = home.join(".claude/projects").join("-work-app");
        fs::create_dir_all(&proj).unwrap();
        fs::create_dir_all(home.join(".claude/sessions")).unwrap();
        fs::write(
            home.join(".claude/sessions/2.json"),
            json!({"pid": 2, "sessionId": id}).to_string(),
        )
        .unwrap();
        let mut s = info(SID, "claude-code", "working");
        s.no_sandbox = true;
        s.cwd = "/work/app".into();
        let chat = Chat::open(&t.path().join("run"));
        let ids = |s: &SessionInfo, allowed| {
            conversation_ids_in(&chat, std::slice::from_ref(s), &home, (true, true, allowed))
        };
        assert!(ids(&s, true).is_empty());
        append(&proj.join(format!("{id}.jsonl")), &line("hello"));
        assert!(ids(&s, false).is_empty());
        assert_eq!(ids(&s, true), [(SID.to_string(), id.to_string())]);
        let mut sandboxed = s.clone();
        sandboxed.no_sandbox = false;
        assert!(ids(&sandboxed, true).is_empty());
        let mut known = s.clone();
        known.agent_session_id = Some(id.into());
        assert!(ids(&known, true).is_empty());
        known.agent_session_id = Some("0a0a0a0a-0000-4000-8000-000000000000".into());
        assert_eq!(ids(&known, true), [(SID.to_string(), id.to_string())]);
        assert!(ids(&known, false).is_empty());
        let mut codex_known = known.clone();
        codex_known.profile = Some("codex".into());
        assert!(ids(&codex_known, true).is_empty());
        let mut exited = s.clone();
        exited.state.kind = StateKind::Exited;
        assert!(ids(&exited, true).is_empty());
    }

    #[test]
    fn rollouts_older_than_the_sessions_are_not_assigned() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        codex_rollout(&home, R1, "/work/app", "old");
        let late = super::super::now_ms() + 3_600_000;
        let a = unsandboxed_codex("s_aaaaaaaaaa", late);
        let b = unsandboxed_codex("s_bbbbbbbbbb", late + 1);
        assert_eq!(assigned(&home, &a, &[a.clone(), b], &[]), Some(None));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_active_codex_rollout_is_found_after_newer_sessions_in_the_same_home() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let old_day = home.join(".codex/sessions/2026/11/27");
        fs::create_dir_all(&old_day).unwrap();
        let active =
            old_day.join("rollout-2026-11-27T17-24-15-01a21dd2-5e18-7f43-8a0b-73c0fcb2d657.jsonl");
        append(
            &active,
            &(json!({"type": "session_meta", "payload": {"cwd": "/work/app"}}).to_string() + "\n"),
        );
        append(
            &active,
            &(json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "right reply"}]}}).to_string() + "\n"),
        );
        let _open_by_agent = fs::File::open(&active).unwrap();
        let new_day = home.join(".codex/sessions/2026/11/29");
        fs::create_dir_all(&new_day).unwrap();
        for n in 0..25 {
            let path = new_day.join(format!(
                "rollout-2026-11-29T08-00-{n:02}-0199a213-81c0-7800-8aa1-bbab2a035a53.jsonl"
            ));
            append(
                &path,
                &(json!({"type": "session_meta", "payload": {"cwd": "/work/app"}}).to_string()
                    + "\n"),
            );
            append(
                &path,
                &(json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "wrong reply"}]}}).to_string() + "\n"),
            );
        }
        let mut session = info(SID, "codex", "waiting");
        session.no_sandbox = true;
        session.cwd = "/work/app".into();
        session.child_pid = std::process::id();
        assert_eq!(
            resolve_log(&session, Agent::Codex, &home),
            Some(fs::canonicalize(active).unwrap())
        );
        let chat = Chat::open(&t.path().join("run"));
        capture_with(&chat, &[session], &|s, a| resolve_log(s, a, &home));
        assert_eq!(bodies(&chat, SID), ["right reply"]);
    }

    #[test]
    fn a_codex_rollout_older_than_the_session_is_not_mirrored() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let day = home.join(".codex/sessions/2026/11/24");
        fs::create_dir_all(&day).unwrap();
        let rollout =
            day.join("rollout-2026-11-24T08-00-00-0199a213-81c0-7800-8aa1-bbab2a035a53.jsonl");
        append(
            &rollout,
            &(json!({"type": "session_meta", "payload": {"cwd": "/work/app"}}).to_string() + "\n"),
        );
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::options()
            .append(true)
            .open(&rollout)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        let mut s = info(SID, "codex", "working");
        s.no_sandbox = true;
        s.cwd = "/work/app".into();
        s.created_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        assert_eq!(resolve_log(&s, Agent::Codex, &home), None);
    }

    #[test]
    fn new_assistant_text_becomes_session_messages_once() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line("first"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        capture_with(&chat, &s, &resolve);
        assert_eq!(bodies(&chat, SID), ["first"]);
        append(&log, &line("second"));
        capture_with(&chat, &s, &resolve);
        assert_eq!(bodies(&chat, SID), ["first", "second"]);
        let m = chat
            .history(&chat.session_room(SID), None, None)
            .unwrap()
            .remove(0);
        assert_eq!(m.author.kind, AuthorKind::Session);
        assert_eq!(m.author.id, SID);
        assert_eq!(m.author.machine.as_deref(), Some(chat.machine()));
        assert_eq!(m.author.agent.as_deref(), Some("claude-code"));
        m.validate().unwrap();
    }

    #[test]
    fn session_messages_and_rooms_carry_the_session_meta() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        let turn = |text: &str, input: u64| {
            json!({"type": "assistant", "message": {"model": "claude-opus-4-1", "usage": {"input_tokens": input},
                "content": [{"type": "text", "text": text}]}})
            .to_string()
                + "\n"
        };
        append(&log, &turn("first", 40_000));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        let want = SessionMeta {
            context_pct: Some(20),
            context_tokens: Some(40_000),
            agent: Some("claude-code".into()),
            model: Some("claude-opus-4-1".into()),
            effort: None,
        };
        let m = chat
            .history(&chat.session_room(SID), None, None)
            .unwrap()
            .remove(0);
        assert_eq!(m.session_meta.as_ref(), Some(&want));
        m.validate().unwrap();
        let room = chat.rooms(&s, None).remove(1);
        assert_eq!(room.context_pct, Some(20));
        assert_eq!(room.context_tokens, Some(40_000));
        assert_eq!(room.model.as_deref(), Some("claude-opus-4-1"));
    }

    #[test]
    fn codex_context_uses_the_reported_window() {
        let mut meta = SessionMeta::default();
        let usage = tail::Usage {
            model: Some("gpt-x".into()),
            effort: Some("high".into()),
            context_tokens: Some(64_600),
            context_window: Some(258_400),
        };
        update_meta(&mut meta, Some("codex"), &usage);
        assert_eq!(meta.context_pct, Some(25));
        update_meta(&mut meta, Some("codex"), &tail::Usage::default());
        assert_eq!(meta.context_pct, Some(25));
        assert_eq!(meta.model.as_deref(), Some("gpt-x"));
        assert_eq!(meta.effort.as_deref(), Some("high"));
    }

    #[test]
    fn a_restart_resumes_at_the_saved_offset_without_duplicates() {
        let t = tempfile::tempdir().unwrap();
        let run = t.path().join("run");
        let log = t.path().join("log.jsonl");
        append(&log, &line("one"));
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&Chat::open(&run), &s, &resolve);
        append(&log, &line("two"));
        let again = Chat::open(&run);
        capture_with(&again, &s, &resolve);
        assert_eq!(bodies(&again, SID), ["one", "two"]);
    }

    fn user_line(text: &str) -> String {
        json!({"type": "user", "message": {"role": "user", "content": text}}).to_string() + "\n"
    }

    fn kinds(chat: &Chat, id: &str) -> Vec<(bool, String)> {
        chat.history(&chat.session_room(id), None, None)
            .unwrap()
            .into_iter()
            .map(|m| (m.user_turn, m.body_md))
            .collect()
    }

    #[test]
    fn user_prompts_are_captured_as_user_turns_in_order() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &(user_line("question") + &line("answer")));
        let s = [info(SID, "claude-code", "working")];
        capture_with(&chat, &s, &|_, _| Some(log.clone()));
        assert_eq!(
            kinds(&chat, SID),
            [
                (true, "question".to_string()),
                (false, "answer".to_string())
            ]
        );
        let m = chat
            .history(&chat.session_room(SID), None, None)
            .unwrap()
            .remove(0);
        assert_eq!(m.author.kind, AuthorKind::Session);
        m.validate().unwrap();
    }

    #[test]
    fn a_big_existing_log_backfills_only_the_last_turns() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        for _ in 0..16 {
            append(&log, &line(&"old ".repeat(80_000)));
        }
        for i in 0..40 {
            append(
                &log,
                &(user_line(&format!("q{i}")) + &line(&format!("a{i}"))),
            );
        }
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        let got = kinds(&chat, SID);
        assert_eq!(got.len(), BACKFILL_TURNS);
        assert_eq!(got.last().unwrap().1, "a39");
        assert_eq!(got[0].1, "q25");
        assert!(got.iter().all(|(_, b)| !b.starts_with("old")));
        capture_with(&chat, &s, &resolve);
        assert_eq!(kinds(&chat, SID).len(), BACKFILL_TURNS);
        append(&log, &line("fresh"));
        capture_with(&chat, &s, &resolve);
        assert_eq!(bodies(&chat, SID).last().unwrap(), "fresh");
    }

    #[test]
    fn a_log_over_the_window_starts_at_a_line_boundary_and_codex_user_turns_count() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line(&"x".repeat((BACKFILL_BYTES as usize) + 10)));
        append(&log, &(user_line("recent q") + &line("recent a")));
        capture_with(&chat, &[info(SID, "claude-code", "working")], &|_, _| {
            Some(log.clone())
        });
        assert_eq!(
            kinds(&chat, SID),
            [
                (true, "recent q".to_string()),
                (false, "recent a".to_string())
            ]
        );
        let codex_user =
            json!({"type": "response_item", "payload": {"type": "message", "role": "user",
            "content": [{"type": "input_text", "text": "codex q"}]}})
            .to_string()
                + "\n";
        let codex_log = t.path().join("codex.jsonl");
        append(&codex_log, &codex_user);
        let other = "s_zyxwvutsrq";
        capture_with(&chat, &[info(other, "codex", "working")], &|_, _| {
            Some(codex_log.clone())
        });
        assert_eq!(kinds(&chat, other), [(true, "codex q".to_string())]);
    }

    #[test]
    fn an_old_saved_state_without_backfill_gets_history_once_without_duplicates() {
        let t = tempfile::tempdir().unwrap();
        let run = t.path().join("run");
        let log = t.path().join("log.jsonl");
        append(&log, &(user_line("q1") + &line("a1")));
        let end = tail::len(&log).unwrap();
        append(&log, &line("a2"));
        let chat = Chat::open(&run);
        let dir = chat.store.as_ref().unwrap().dir().to_path_buf();
        fs::write(
            state_path(&dir, SID),
            serde_json::to_vec(&json!({"path": log, "offset": end})).unwrap(),
        )
        .unwrap();
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        assert_eq!(
            kinds(&chat, SID),
            [
                (true, "q1".to_string()),
                (false, "a1".to_string()),
                (false, "a2".to_string())
            ]
        );
        let again = Chat::open(&run);
        capture_with(&again, &s, &resolve);
        assert_eq!(kinds(&again, SID).len(), 3);
    }

    #[test]
    fn a_changed_transcript_path_backfills_instead_of_replaying_from_zero() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let first = t.path().join("first.jsonl");
        let second = t.path().join("second.jsonl");
        append(&first, &line("one"));
        append(&second, &line(&"old ".repeat(2_000_000)));
        append(&second, &line("two"));
        let s = [info(SID, "claude-code", "working")];
        capture_with(&chat, &s, &|_, _| Some(first.clone()));
        let tails_path = chat.store.as_ref().unwrap().dir().to_path_buf();
        lock(&chat.tails).get_mut(SID).unwrap().resolve_at = Instant::now();
        capture_with(&chat, &s, &|_, _| Some(second.clone()));
        assert_eq!(bodies(&chat, SID), ["one", "two"]);
        assert!(load(&tails_path, SID).unwrap().path == second);
    }

    #[test]
    fn an_old_saved_state_at_offset_zero_does_not_read_twice() {
        let t = tempfile::tempdir().unwrap();
        let log = t.path().join("log.jsonl");
        append(&log, &(user_line("q1") + &line("a1")));
        let chat = Chat::open(&t.path().join("run"));
        let dir = chat.store.as_ref().unwrap().dir().to_path_buf();
        fs::write(
            state_path(&dir, SID),
            serde_json::to_vec(&json!({"path": log, "offset": 0})).unwrap(),
        )
        .unwrap();
        let s = [info(SID, "claude-code", "working")];
        capture_with(&chat, &s, &|_, _| Some(log.clone()));
        assert_eq!(kinds(&chat, SID).len(), 2);
    }

    #[test]
    fn a_prompt_sent_from_chat_is_not_echoed_as_a_second_message() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        chat.remember_sent(SID, "run it\n");
        append(&log, &(user_line("run it") + &user_line("run it")));
        capture_with(&chat, &s, &resolve);
        assert_eq!(kinds(&chat, SID), [(true, "run it".to_string())]);
    }

    #[test]
    fn a_relayed_prompt_is_not_echoed_as_a_second_message() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        let s = [info(SID, "claude-code", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        capture_with(&chat, &s, &resolve);
        let typed = tmgr_ipc::manager::wrap_untrusted("a phone", "d_phone1", "run it");
        let m = crate::chat::Incoming {
            room: chat.session_room(SID),
            id: tmgr_ipc::chat::message_id_at(1, [7; 10]),
            ts_ms: 5,
            body_md: "run it".into(),
            reply_to: None,
            attachments: Vec::new(),
            device: Some("d_phone1".into()),
            owner_device: false,
            client: "relay".into(),
        };
        let typed_back = typed.clone();
        chat.ingest(
            m,
            5,
            |_| true,
            move |_| crate::chat::Delivery::Typed(typed_back),
        )
        .unwrap();
        append(&log, &user_line(&typed));
        capture_with(&chat, &s, &resolve);
        assert_eq!(kinds(&chat, SID), [(false, "run it".to_string())]);
    }

    #[test]
    fn other_profiles_and_unresolvable_logs_are_skipped_and_the_log_is_cached() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let calls = Cell::new(0);
        let resolve = |_: &SessionInfo, _: Agent| {
            calls.set(calls.get() + 1);
            None
        };
        let s = [
            info(SID, "claude-code", "working"),
            info("s_bcdefghijk", "opencode", "working"),
        ];
        capture_with(&chat, &s, &resolve);
        capture_with(&chat, &s, &resolve);
        assert_eq!(calls.get(), 2);
        assert!(bodies(&chat, "s_bcdefghijk").is_empty());

        let log = t.path().join("log.jsonl");
        append(&log, &line("hi"));
        let hit = Cell::new(0);
        let resolve = |_: &SessionInfo, _: Agent| {
            hit.set(hit.get() + 1);
            Some(log.clone())
        };
        let s = [info("s_cdefghijkl", "claude-code", "working")];
        for _ in 0..3 {
            capture_with(&chat, &s, &resolve);
        }
        assert_eq!(hit.get(), 1);
    }

    #[test]
    fn an_exited_session_is_drained_once_then_forgotten() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        let resolve = |_: &SessionInfo, _: Agent| Some(log.clone());
        append(&log, &line("a"));
        capture_with(&chat, &[info(SID, "claude-code", "working")], &resolve);
        append(&log, &line("last words"));
        let gone = [info(SID, "claude-code", "exited")];
        capture_with(&chat, &gone, &resolve);
        assert_eq!(bodies(&chat, SID), ["a", "last words"]);
        assert!(lock(&chat.tails).is_empty());
        append(&log, &line("ghost"));
        capture_with(&chat, &gone, &resolve);
        assert_eq!(bodies(&chat, SID).len(), 2);
    }

    #[test]
    fn an_oversized_reply_is_clipped_to_the_body_limit() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let log = t.path().join("log.jsonl");
        append(&log, &line(&"é".repeat(limits::MAX_BODY)));
        capture_with(&chat, &[info(SID, "claude-code", "working")], &|_, _| {
            Some(log.clone())
        });
        let b = bodies(&chat, SID);
        assert_eq!(b.len(), 1);
        assert!(b[0].len() <= limits::MAX_BODY);
    }

    #[test]
    fn codex_title_follows_session_index_for_matching_uuid_only() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let id = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
        let other = "01a15ccd-f5c8-7fb1-a084-4cb65bea8b61";
        let codex_dir = t.path().join(".codex");
        let day = codex_dir.join("sessions/2026/12/01");
        fs::create_dir_all(&day).unwrap();
        let rollout = day.join(format!("rollout-2026-12-01T10-00-00-{id}.jsonl"));
        let index = codex_dir.join("session_index.jsonl");
        append(
            &rollout,
            &(json!({"type":"event_msg","payload":{"type":"task_started"}}).to_string() + "\n"),
        );
        let s = [info(SID, "codex", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(rollout.clone());
        let allow = |agent: Agent| agent == Agent::Codex;

        assert!(capture_consenting(&chat, &s, &resolve, &allow).is_empty());

        append(
            &index,
            &format!(
                "{{\"id\":\"{other}\",\"thread_name\":\"Unrelated session\"}}\n\
                 {{\"id\":\"{id}\",\"thread_name\":\"Fix runner naming\"}}\n"
            ),
        );
        assert_eq!(
            capture_consenting(&chat, &s, &resolve, &allow),
            [(SID.to_string(), "Fix runner naming".to_string())]
        );

        append(
            &index,
            &format!(
                "{{\"id\":\"{other}\",\"thread_name\":\"Still unrelated\"}}\n\
                 {{\"id\":\"{id}\",\"thread_name\":\"\\u001b[31mRenamed\\u001b[0m  thread\"}}\n"
            ),
        );
        assert_eq!(
            capture_consenting(&chat, &s, &resolve, &allow),
            [(SID.to_string(), "Renamed thread".to_string())]
        );
    }

    #[test]
    fn codex_title_respects_consent_revoke_and_regrant() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(&t.path().join("run"));
        let id = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
        let codex_dir = t.path().join(".codex");
        let day = codex_dir.join("sessions/2026/12/01");
        fs::create_dir_all(&day).unwrap();
        let rollout = day.join(format!("rollout-2026-12-01T10-00-00-{id}.jsonl"));
        let index = codex_dir.join("session_index.jsonl");
        append(
            &rollout,
            &(json!({"type":"event_msg","payload":{"type":"task_started"}}).to_string() + "\n"),
        );
        append(
            &index,
            &format!("{{\"id\":\"{id}\",\"thread_name\":\"Initial title\"}}\n"),
        );
        let s = [info(SID, "codex", "working")];
        let resolve = |_: &SessionInfo, _: Agent| Some(rollout.clone());
        let allowed = Cell::new(false);
        let consent = |agent: Agent| agent == Agent::Codex && allowed.get();

        assert!(capture_consenting(&chat, &s, &resolve, &consent).is_empty());
        assert!(lock(&chat.tails).get(SID).unwrap().title.is_none());

        allowed.set(true);
        assert_eq!(
            capture_consenting(&chat, &s, &resolve, &consent),
            [(SID.to_string(), "Initial title".to_string())]
        );

        allowed.set(false);
        append(
            &index,
            &format!("{{\"id\":\"{id}\",\"thread_name\":\"Updated while revoked\"}}\n"),
        );
        assert!(capture_consenting(&chat, &s, &resolve, &consent).is_empty());
        assert!(lock(&chat.tails).get(SID).unwrap().title.is_none());

        allowed.set(true);
        assert_eq!(
            capture_consenting(&chat, &s, &resolve, &consent),
            [(SID.to_string(), "Updated while revoked".to_string())]
        );
    }

    #[test]
    fn codex_title_rejects_symlink_index_and_missing_or_conflicting_uuid() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let id = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
        let other = "01a15ccd-f5c8-7fb1-a084-4cb65bea8b61";
        let codex_dir = t.path().join(".codex");
        let day = codex_dir.join("sessions/2026/12/01");
        fs::create_dir_all(&day).unwrap();
        let rollout = day.join(format!("rollout-2026-12-01T10-00-00-{id}.jsonl"));
        append(
            &rollout,
            &(json!({"type":"event_msg","payload":{"type":"task_started"}}).to_string() + "\n"),
        );

        let outside_index = outside.path().join("session_index.jsonl");
        append(
            &outside_index,
            &format!("{{\"id\":\"{id}\",\"thread_name\":\"Host secret\"}}\n"),
        );
        std::os::unix::fs::symlink(&outside_index, codex_dir.join("session_index.jsonl")).unwrap();

        let chat = Chat::open(&t.path().join("run-symlink"));
        let s = [info(SID, "codex", "working")];
        let allow = |agent: Agent| agent == Agent::Codex;
        assert!(capture_consenting(&chat, &s, &|_, _| Some(rollout.clone()), &allow).is_empty());

        fs::remove_file(codex_dir.join("session_index.jsonl")).unwrap();
        append(
            &codex_dir.join("session_index.jsonl"),
            &format!(
                "{{\"id\":\"{id}\",\"thread_name\":\"Real title\"}}\n\
                 {{\"id\":\"{other}\",\"thread_name\":\"Other title\"}}\n"
            ),
        );

        // Missing UUID in filename and no agent_session_id -> never falls back to id: None.
        let bad_rollout = day.join("rollout-2026-12-01T10-00-00-not-a-uuid.jsonl");
        append(
            &bad_rollout,
            &(json!({"type":"event_msg","payload":{"type":"task_started"}}).to_string() + "\n"),
        );
        let chat_bad = Chat::open(&t.path().join("run-bad"));
        assert!(
            capture_consenting(&chat_bad, &s, &|_, _| Some(bad_rollout.clone()), &allow).is_empty()
        );

        // Conflicting rollout UUID vs agent_session_id -> fail closed, even after initial bind.
        let chat_conflict = Chat::open(&t.path().join("run-conflict"));
        assert_eq!(
            capture_consenting(&chat_conflict, &s, &|_, _| Some(rollout.clone()), &allow),
            [(SID.to_string(), "Real title".to_string())]
        );
        let mut conflicting = info(SID, "codex", "working");
        conflicting.agent_session_id = Some(other.into());
        assert!(capture_consenting(
            &chat_conflict,
            &[conflicting],
            &|_, _| Some(rollout.clone()),
            &allow
        )
        .is_empty());
        assert!(lock(&chat_conflict.tails).get(SID).unwrap().title.is_none());
    }

    #[test]
    fn codex_rollout_id_parses_only_valid_rollout_uuids() {
        let id = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";
        assert_eq!(
            codex_rollout_id(Path::new(&format!(
                "/tmp/.codex/sessions/2026/12/01/rollout-2026-12-01T10-00-00-{id}.jsonl"
            )))
            .as_deref(),
            Some(id)
        );
        assert_eq!(
            codex_rollout_id(Path::new(&format!("rollout-{id}.jsonl"))).as_deref(),
            Some(id)
        );
        assert_eq!(
            codex_rollout_id(Path::new(&format!("other-2026-{id}.jsonl"))),
            None
        );
        assert_eq!(
            codex_rollout_id(Path::new(&format!("rollout-2026_{id}.jsonl"))),
            None
        );
        assert_eq!(
            codex_rollout_id(Path::new(&format!("rollout-2026-{id}.txt"))),
            None
        );
        assert_eq!(
            codex_rollout_id(Path::new(&format!(
                "rollout-2026-{}.jsonl",
                id.to_ascii_uppercase()
            ))),
            None
        );
        assert_eq!(
            codex_rollout_id(Path::new("rollout-2026-юникод.jsonl")),
            None
        );
    }
}
