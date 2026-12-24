//! Read Antigravity CLI (`agy`) local JSONL transcripts for session & Manager chat.
//! Binds strictly via the running process's presence lock (or an explicit conversation id),
//! pins to `transcript_full.jsonl` with `O_NOFOLLOW`, and exposes sanitized tool names with masked one-line argument summaries (never thinking or tool output).
use super::{lock, tail, Chat};
use crate::attach::redact;
use crate::attach::status::event_label;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tmgr_ipc::api::{SessionInfo, StateKind};
use tmgr_ipc::chat::{
    limits, ActivityState, AuthorKind, ChatActivity, RoomRef, SessionMeta, ToolCall,
};
use tmgr_session::tail::{Turn, Usage};

const RESOLVE_EVERY: Duration = Duration::from_secs(30);
const UNBOUND_RESOLVE_EVERY: Duration = Duration::from_secs(5);
const FINISHED_ACTIVITY_HOLD: Duration = Duration::from_secs(12);
const STALE_TURN_TIMEOUT: Duration = Duration::from_secs(30);
const BACKFILL_BYTES: u64 = 4 << 20;
const BACKFILL_TURNS: usize = 30;
const WINDOW: usize = 1 << 20;
const MAX_LINE: usize = 1 << 20;
const MAX_USED: usize = 24;
const MAX_TOOL_NAME: usize = 48;
const MAX_SUBTREE_PIDS: usize = 32;
const MAX_SUBTREE_DEPTH: usize = 4;
const USER_REQUEST_OPEN: &str = "<USER_REQUEST>";
const USER_REQUEST_CLOSE: &str = "</USER_REQUEST>";
const ADDITIONAL_METADATA_OPEN: &str = "<ADDITIONAL_METADATA>";
const ADDITIONAL_METADATA_CLOSE: &str = "</ADDITIONAL_METADATA>";
const SYSTEM_MESSAGE_OPEN: &str = "<SYSTEM_MESSAGE>";
const SYSTEM_MESSAGE_CLOSE: &str = "</SYSTEM_MESSAGE>";
const SYSTEM_MESSAGE_PREAMBLE: &str = "The following is a <SYSTEM_MESSAGE>";
const USER_SETTINGS_CHANGE_OPEN: &str = "<USER_SETTINGS_CHANGE>";
const USER_SETTINGS_CHANGE_CLOSE: &str = "</USER_SETTINGS_CHANGE>";

pub(super) enum AgyEntry {
    Unbound { resolve_at: Instant },
    Bound(Box<AgyTail>),
}

impl AgyEntry {
    fn resolve_at(&self) -> Instant {
        match self {
            AgyEntry::Unbound { resolve_at } => *resolve_at,
            AgyEntry::Bound(t) => t.resolve_at,
        }
    }

    fn set_resolve_at(&mut self, at: Instant) {
        match self {
            AgyEntry::Unbound { resolve_at } => *resolve_at = at,
            AgyEntry::Bound(t) => t.resolve_at = at,
        }
    }

    fn bound(&self) -> Option<&AgyTail> {
        match self {
            AgyEntry::Bound(t) => Some(t),
            AgyEntry::Unbound { .. } => None,
        }
    }

    fn bound_mut(&mut self) -> Option<&mut AgyTail> {
        match self {
            AgyEntry::Bound(t) => Some(t),
            AgyEntry::Unbound { .. } => None,
        }
    }
}

pub(super) struct AgyTail {
    path: PathBuf,
    offset: u64,
    resolve_at: Instant,
    meta: SessionMeta,
    activity: AgyActivity,
    sent: Option<ChatActivity>,
    finished_activity_until: Option<Instant>,
}

#[derive(Clone, Default)]
struct AgyActivity {
    seq: u32,
    calls: Vec<ToolCall>,
    used: Vec<String>,
    pending: usize,
    turn_active: bool,
    awaiting_new_turn: bool,
    last_step_at: Option<Instant>,
    finished: Option<(Vec<String>, Vec<ToolCall>)>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    path: PathBuf,
    offset: u64,
    child_pid: u32,
    created_ms: u64,
    #[serde(default)]
    backfilled: bool,
}

fn is_agy(s: &SessionInfo) -> bool {
    agy_named(
        s.profile.as_deref(),
        s.argv.first().map_or("", String::as_str),
    )
}

pub(crate) fn agy_named(profile: Option<&str>, argv0: &str) -> bool {
    match profile {
        Some("agy") => true,
        Some(_) => false,
        None => Path::new(argv0).file_name().and_then(|n| n.to_str()) == Some("agy"),
    }
}

fn valid_id(id: &str) -> bool {
    crate::resume::valid_agy_id(id)
}

fn sanitize_tool_name(raw: &str) -> String {
    let name = raw.trim();
    if !name.is_empty()
        && name.len() <= MAX_TOOL_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
    {
        name.to_owned()
    } else {
        "tool".to_owned()
    }
}

fn agy_tool(tc: &Value) -> Option<(ToolCall, String)> {
    let raw = tc.get("name").and_then(Value::as_str)?;
    let name = sanitize_tool_name(raw);
    if name != raw.trim() {
        let call = ToolCall {
            n: 0,
            name: name.clone(),
            summary: String::new(),
            result: None,
            diff: None,
            running: false,
            error: false,
        };
        return Some((call, name));
    }
    let args = tc.get("args").unwrap_or(&Value::Null);
    let call = redact::tool_call(&name, args);
    let label = if call.name != name {
        call.name.clone()
    } else {
        redact::summary(&event_label(&name, args))
    };
    Some((call, label))
}

fn openat_dir(parent: &OwnedFd, name: &str) -> Option<OwnedFd> {
    let cname = CString::new(name).ok()?;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `parent` is a valid open directory fd and `cname` is a NUL-terminated string.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), cname.as_ptr(), flags) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_dir_root(path: &Path) -> Option<OwnedFd> {
    let cname = CString::new(path.as_os_str().as_bytes()).ok()?;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    // SAFETY: `cname` is a NUL-terminated path string.
    let fd = unsafe { libc::open(cname.as_ptr(), flags) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_transcript_under(home: &Path, id: &str) -> Option<File> {
    if !valid_id(id) {
        return None;
    }
    let mut dir = open_dir_root(home)?;
    for seg in [
        ".gemini",
        "antigravity-cli",
        "brain",
        id,
        ".system_generated",
        "logs",
    ] {
        dir = openat_dir(&dir, seg)?;
    }
    let cname = CString::new("transcript_full.jsonl").ok()?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `dir` is a valid open directory fd and `cname` is a NUL-terminated filename.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), cname.as_ptr(), flags) };
    if fd < 0 {
        return None;
    }
    // SAFETY: `fd` is a newly opened owned file descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    file.metadata().ok()?.is_file().then_some(file)
}

fn transcript_path(home: &Path, id: &str) -> Option<PathBuf> {
    open_transcript_under(home, id)?;
    Some(
        home.join(".gemini")
            .join("antigravity-cli")
            .join("brain")
            .join(id)
            .join(".system_generated")
            .join("logs")
            .join("transcript_full.jsonl"),
    )
}

fn open_transcript(path: &Path) -> Option<File> {
    if path.file_name().and_then(|n| n.to_str()) != Some("transcript_full.jsonl") {
        return None;
    }
    let logs = path.parent()?;
    let sysgen = logs.parent()?;
    let conv = sysgen.parent()?;
    let brain = conv.parent()?;
    let agy_cli = brain.parent()?;
    let gemini = agy_cli.parent()?;
    let home = gemini.parent()?;
    if logs.file_name().and_then(|n| n.to_str()) != Some("logs")
        || sysgen.file_name().and_then(|n| n.to_str()) != Some(".system_generated")
        || brain.file_name().and_then(|n| n.to_str()) != Some("brain")
        || agy_cli.file_name().and_then(|n| n.to_str()) != Some("antigravity-cli")
        || gemini.file_name().and_then(|n| n.to_str()) != Some(".gemini")
    {
        return None;
    }
    let id = conv.file_name().and_then(|n| n.to_str())?;
    open_transcript_under(home, id)
}

fn argv_conversation_id(argv: &[String]) -> Option<&str> {
    let mut iter = argv.iter();
    while let Some(arg) = iter.next() {
        if matches!(arg.as_str(), "--conversation" | "--resume" | "-r") {
            return iter.next().map(String::as_str).filter(|id| valid_id(id));
        }
        for prefix in ["--conversation=", "--resume="] {
            if let Some(val) = arg.strip_prefix(prefix) {
                if valid_id(val) {
                    return Some(val);
                }
            }
        }
    }
    None
}

fn extract_lock_id(presence_root: &Path, candidate: &Path) -> Option<String> {
    let rel = candidate.strip_prefix(presence_root).ok()?;
    let mut comps = rel.components();
    let name = comps.next()?.as_os_str().to_str()?;
    if comps.next().is_some() {
        return None;
    }
    let id = name.strip_suffix(".lock")?;
    if !valid_id(id) {
        return None;
    }
    let meta = fs::symlink_metadata(candidate).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    Some(id.to_owned())
}

#[cfg(target_os = "macos")]
pub(crate) fn collect_subtree_pids(root_pid: u32) -> Vec<u32> {
    let mut pids = vec![root_pid];
    let mut seen = HashSet::from([root_pid]);
    let mut queue = VecDeque::from([(root_pid, 0usize)]);
    while let Some((pid, depth)) = queue.pop_front() {
        if depth >= MAX_SUBTREE_DEPTH || pids.len() >= MAX_SUBTREE_PIDS {
            break;
        }
        let Ok(out) = std::process::Command::new("/usr/bin/pgrep")
            .args(["-P", &pid.to_string()])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        for line in out.stdout.split(|b| *b == b'\n') {
            if let Ok(text) = std::str::from_utf8(line) {
                if let Ok(child) = text.trim().parse::<u32>() {
                    if child != 0 && seen.insert(child) {
                        pids.push(child);
                        queue.push_back((child, depth + 1));
                        if pids.len() >= MAX_SUBTREE_PIDS {
                            break;
                        }
                    }
                }
            }
        }
    }
    pids
}

#[cfg(target_os = "macos")]
fn locate_presence_lock_for_pid(agy_root: &Path, pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let presence_root = fs::canonicalize(agy_root.join("presence")).ok()?;
    let pids = collect_subtree_pids(pid);
    let pid_arg = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let output = std::process::Command::new("/usr/sbin/lsof")
        .args(["-b", "-S2", "-p", &pid_arg, "-Fn"])
        .output()
        .ok()?;
    if output.stdout.is_empty() {
        return None;
    }
    let mut ids = HashSet::new();
    for line in output.stdout.split(|b| *b == b'\n') {
        let Some(raw) = line.strip_prefix(b"n") else {
            continue;
        };
        let Ok(path_str) = std::str::from_utf8(raw) else {
            continue;
        };
        let candidate = Path::new(path_str);
        if let Some(id) = extract_lock_id(&presence_root, candidate) {
            ids.insert(id);
        } else if let Ok(canon) = fs::canonicalize(candidate) {
            if let Some(id) = extract_lock_id(&presence_root, &canon) {
                ids.insert(id);
            }
        }
    }
    (ids.len() == 1).then(|| ids.into_iter().next().unwrap())
}

#[cfg(target_os = "linux")]
fn collect_subtree_pids(root_pid: u32) -> Vec<u32> {
    let mut pids = vec![root_pid];
    let mut seen = HashSet::from([root_pid]);
    let mut queue = VecDeque::from([(root_pid, 0usize)]);
    while let Some((pid, depth)) = queue.pop_front() {
        if depth >= MAX_SUBTREE_DEPTH || pids.len() >= MAX_SUBTREE_PIDS {
            break;
        }
        let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else {
            continue;
        };
        for entry in tasks.flatten() {
            let Ok(raw) = fs::read_to_string(entry.path().join("children")) else {
                continue;
            };
            for tok in raw.split_whitespace() {
                if let Ok(child) = tok.parse::<u32>() {
                    if child != 0 && seen.insert(child) {
                        pids.push(child);
                        queue.push_back((child, depth + 1));
                        if pids.len() >= MAX_SUBTREE_PIDS {
                            break;
                        }
                    }
                }
            }
        }
    }
    pids
}

#[cfg(target_os = "linux")]
fn locate_presence_lock_for_pid(agy_root: &Path, pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let presence_root = fs::canonicalize(agy_root.join("presence")).ok()?;
    let mut ids = HashSet::new();
    for p in collect_subtree_pids(pid) {
        let Ok(fds) = fs::read_dir(format!("/proc/{p}/fd")) else {
            continue;
        };
        for entry in fds.flatten() {
            let Ok(target) = fs::read_link(entry.path()) else {
                continue;
            };
            if let Some(id) = extract_lock_id(&presence_root, &target) {
                ids.insert(id);
            } else if let Ok(canon) = fs::canonicalize(&target) {
                if let Some(id) = extract_lock_id(&presence_root, &canon) {
                    ids.insert(id);
                }
            }
        }
    }
    (ids.len() == 1).then(|| ids.into_iter().next().unwrap())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn locate_presence_lock_for_pid(_agy_root: &Path, _pid: u32) -> Option<String> {
    None
}

pub(super) fn presence_conversation_id(home: &Path, pid: u32) -> Option<String> {
    locate_presence_lock_for_pid(&home.join(".gemini").join("antigravity-cli"), pid)
}

fn resolve_transcript(s: &SessionInfo, process_home: Option<&Path>) -> Option<PathBuf> {
    let home = if s.no_sandbox {
        process_home?.to_path_buf()
    } else {
        tmgr_ipc::dirs::homes_dir().ok()?.join(&s.id)
    };
    let agy_root = home.join(".gemini").join("antigravity-cli");
    if let Some(id) = locate_presence_lock_for_pid(&agy_root, s.child_pid) {
        if let Some(path) = transcript_path(&home, &id) {
            return Some(path);
        }
    }
    let explicit = s
        .agent_session_id
        .as_deref()
        .filter(|id| valid_id(id))
        .or_else(|| argv_conversation_id(&s.argv));
    explicit.and_then(|id| transcript_path(&home, id))
}

fn open_transcript_file_under(home: &Path, id: &str, filename: &str) -> Option<File> {
    if !valid_id(id) {
        return None;
    }
    let mut dir = open_dir_root(home)?;
    for seg in [
        ".gemini",
        "antigravity-cli",
        "brain",
        id,
        ".system_generated",
        "logs",
    ] {
        dir = openat_dir(&dir, seg)?;
    }
    let cname = CString::new(filename).ok()?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `dir` is a valid open directory fd and `cname` is a NUL-terminated filename.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), cname.as_ptr(), flags) };
    if fd < 0 {
        return None;
    }
    // SAFETY: `fd` is a newly opened owned file descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    file.metadata().ok()?.is_file().then_some(file)
}

fn open_pinned_under(home: &Path, id: &str) -> Option<tmgr_session::locate::PinnedFile> {
    for filename in ["transcript_full.jsonl", "transcript.jsonl"] {
        if let Some(file) = open_transcript_file_under(home, id, filename) {
            let path = home
                .join(".gemini")
                .join("antigravity-cli")
                .join("brain")
                .join(id)
                .join(".system_generated")
                .join("logs")
                .join(filename);
            if let Ok(pinned) = tmgr_session::locate::PinnedFile::from_file(path, file) {
                return Some(pinned);
            }
        }
    }
    None
}

pub(crate) fn resolve_pinned_for_switch(
    s: &SessionInfo,
    chat_dir: &Path,
) -> Option<tmgr_session::locate::PinnedFile> {
    let process_home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(saved) = load_saved(chat_dir, &s.id) {
        if saved.child_pid == s.child_pid && saved.created_ms == s.created_ms {
            if let Some(file) = open_transcript(&saved.path) {
                if let Ok(pinned) = tmgr_session::locate::PinnedFile::from_file(saved.path, file) {
                    return Some(pinned);
                }
            }
        }
    }
    let home = if s.no_sandbox {
        process_home?
    } else {
        tmgr_ipc::dirs::homes_dir().ok()?.join(&s.id)
    };
    let agy_root = home.join(".gemini").join("antigravity-cli");
    if let Some(id) = locate_presence_lock_for_pid(&agy_root, s.child_pid) {
        if let Some(pinned) = open_pinned_under(&home, &id) {
            return Some(pinned);
        }
    }
    let explicit = s
        .agent_session_id
        .as_deref()
        .filter(|id| valid_id(id))
        .or_else(|| argv_conversation_id(&s.argv));
    if let Some(pinned) = explicit.and_then(|id| open_pinned_under(&home, id)) {
        return Some(pinned);
    }
    if !s.no_sandbox {
        let roots = tmgr_session::locate::Roots::for_home(&home);
        if let Some(path) = tmgr_session::locate::newest(&roots, tmgr_session::Agent::Agy) {
            if let Ok(pinned) = tmgr_session::locate::PinnedFile::open_under(&home, &path) {
                return Some(pinned);
            }
        }
    }
    None
}

fn state_path(dir: &Path, session: &str) -> PathBuf {
    dir.join(format!("agy-tail-{session}.json"))
}

fn load_saved(dir: &Path, session: &str) -> Option<Saved> {
    serde_json::from_slice(&fs::read(state_path(dir, session)).ok()?).ok()
}

fn save(dir: &Path, session: &str, s: &SessionInfo, t: &AgyTail) {
    let saved = Saved {
        path: t.path.clone(),
        offset: t.offset,
        child_pid: s.child_pid,
        created_ms: s.created_ms,
        backfilled: true,
    };
    let path = state_path(dir, session);
    let tmp = path.with_extension("json.tmp");
    let result = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        f.write_all(&serde_json::to_vec(&saved).unwrap_or_default())?;
        fs::rename(&tmp, &path)
    })();
    if let Err(e) = result {
        crate::daemon::log(&format!("chat: agy tail state of {session} not saved: {e}"));
    }
}

fn update_meta(meta: &mut SessionMeta, profile: Option<&str>, usage: &Usage) {
    meta.agent = profile.map(str::to_string).or_else(|| Some("agy".into()));
    if let Some(model) = usage
        .model
        .as_deref()
        .filter(|m| m.len() <= limits::MAX_MODEL && m.bytes().all(|b| b.is_ascii_graphic()))
    {
        meta.model = Some(model.to_string());
    }
    if let Some(tokens) = usage.context_tokens {
        meta.context_tokens = Some(tokens);
        meta.context_pct = Some(crate::attach::status::ctx_percent(tokens));
    }
}

fn finish_turn(state: &mut AgyActivity) {
    for call in &mut state.calls {
        call.running = false;
    }
    state.pending = 0;
    state.turn_active = false;
    state.awaiting_new_turn = false;
    if !state.used.is_empty() || !state.calls.is_empty() {
        let used = std::mem::take(&mut state.used);
        let calls = std::mem::take(&mut state.calls);
        state.finished = Some((used, calls));
    }
}

fn starts_with_agy_wrapper(s: &str) -> bool {
    s.starts_with(USER_REQUEST_OPEN)
        || s.starts_with(ADDITIONAL_METADATA_OPEN)
        || s.starts_with(SYSTEM_MESSAGE_OPEN)
        || (s.starts_with(SYSTEM_MESSAGE_PREAMBLE) && s.contains(SYSTEM_MESSAGE_CLOSE))
}

fn next_agy_wrapper(s: &str) -> Option<usize> {
    [
        s.find(USER_REQUEST_OPEN),
        s.find(ADDITIONAL_METADATA_OPEN),
        s.find(SYSTEM_MESSAGE_OPEN),
        s.find(SYSTEM_MESSAGE_PREAMBLE),
    ]
    .into_iter()
    .flatten()
    .min()
}

fn find_user_request_close(after: &str) -> Option<usize> {
    after
        .match_indices(USER_REQUEST_CLOSE)
        .find_map(|(pos, _)| {
            let trailing = after[pos + USER_REQUEST_CLOSE.len()..].trim_start();
            (trailing.is_empty() || starts_with_agy_wrapper(trailing)).then_some(pos)
        })
        .or_else(|| after.rfind(USER_REQUEST_CLOSE))
}

fn strip_user_settings_change(raw: &str) -> String {
    if !raw.contains(USER_SETTINGS_CHANGE_OPEN) {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find(USER_SETTINGS_CHANGE_OPEN) {
        out.push_str(&rest[..start]);
        let after = &rest[start + USER_SETTINGS_CHANGE_OPEN.len()..];
        match after.find(USER_SETTINGS_CHANGE_CLOSE) {
            Some(end) => rest = &after[end + USER_SETTINGS_CHANGE_CLOSE.len()..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    collapse_blank_lines(&out)
}

fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank_run = 0usize;
    for line in s.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
            blank_run = 0;
        }
    }
    out.trim().to_owned()
}

fn unwrap_user_input(raw: &str) -> Option<String> {
    let cleaned = strip_user_settings_change(raw);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !starts_with_agy_wrapper(trimmed) {
        return Some(trimmed.to_owned());
    }

    let mut rest = trimmed;
    let mut parts = Vec::new();
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if let Some(after) = rest.strip_prefix(USER_REQUEST_OPEN) {
            if let Some(end) = find_user_request_close(after) {
                let inner = after[..end].trim();
                if !inner.is_empty() {
                    parts.push(inner);
                }
                rest = &after[end + USER_REQUEST_CLOSE.len()..];
            } else {
                match next_agy_wrapper(after) {
                    Some(idx) => {
                        let inner = after[..idx].trim();
                        if !inner.is_empty() {
                            parts.push(inner);
                        }
                        rest = &after[idx..];
                    }
                    None => {
                        let inner = after.trim();
                        if !inner.is_empty() {
                            parts.push(inner);
                        }
                        break;
                    }
                }
            }
        } else if let Some(after) = rest.strip_prefix(ADDITIONAL_METADATA_OPEN) {
            match after.find(ADDITIONAL_METADATA_CLOSE) {
                Some(end) => rest = &after[end + ADDITIONAL_METADATA_CLOSE.len()..],
                None => break,
            }
        } else if let Some(after) = rest.strip_prefix(SYSTEM_MESSAGE_OPEN) {
            match after.find(SYSTEM_MESSAGE_CLOSE) {
                Some(end) => rest = &after[end + SYSTEM_MESSAGE_CLOSE.len()..],
                None => break,
            }
        } else if rest.starts_with(SYSTEM_MESSAGE_PREAMBLE) {
            match rest.find(SYSTEM_MESSAGE_CLOSE) {
                Some(end) => rest = &rest[end + SYSTEM_MESSAGE_CLOSE.len()..],
                None => break,
            }
        } else {
            match next_agy_wrapper(rest) {
                Some(idx) => {
                    let chunk = rest[..idx].trim();
                    if !chunk.is_empty() {
                        parts.push(chunk);
                    }
                    rest = &rest[idx..];
                }
                None => {
                    let chunk = rest.trim();
                    if !chunk.is_empty() {
                        parts.push(chunk);
                    }
                    break;
                }
            }
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

fn process_line(
    v: &Value,
    state: &mut AgyActivity,
    usage: &mut Usage,
    now: Instant,
    end: u64,
) -> Option<Turn> {
    let source = v.get("source").and_then(Value::as_str).unwrap_or("");
    let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
    let status = v.get("status").and_then(Value::as_str).unwrap_or("");
    let ts = v
        .get("created_at")
        .and_then(Value::as_str)
        .map(str::to_string);

    match (source, kind) {
        ("USER_EXPLICIT", "USER_INPUT") => {
            if status != "DONE" {
                return None;
            }
            state.calls.clear();
            state.used.clear();
            state.pending = 0;
            state.turn_active = false;
            state.awaiting_new_turn = false;
            state.finished = None;
            state.last_step_at = Some(now);
            let raw = v.get("content").and_then(Value::as_str)?;
            let text = unwrap_user_input(raw)?;
            Some(Turn {
                user: true,
                text,
                ts,
                end,
            })
        }
        ("SYSTEM", "ERROR_MESSAGE") => {
            finish_turn(state);
            None
        }
        ("SYSTEM", "SYSTEM_MESSAGE") => {
            if !state.turn_active {
                state.awaiting_new_turn = true;
            }
            None
        }
        ("MODEL", "PLANNER_RESPONSE") => {
            if let Some(model) = v
                .get("model")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
            {
                usage.model = Some(model.to_owned());
            }
            let tokens = v.get("input_tokens").and_then(Value::as_u64).unwrap_or(0)
                + v.get("cache_read_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
            if tokens > 0 {
                usage.context_tokens = Some(tokens);
            }

            let tools: Vec<(ToolCall, String)> = v
                .get("tool_calls")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(agy_tool).collect())
                .unwrap_or_default();

            if !tools.is_empty() {
                if !state.turn_active || state.awaiting_new_turn {
                    state.calls.clear();
                    state.used.clear();
                    state.pending = 0;
                    state.finished = None;
                    state.awaiting_new_turn = false;
                }
                state.turn_active = true;
                state.last_step_at = Some(now);
                for (mut call, label) in tools {
                    state.seq = state.seq.wrapping_add(1);
                    call.n = state.seq;
                    call.running = true;
                    state.calls.push(call);
                    state.used.push(label);
                    if state.calls.len() > MAX_USED {
                        state.calls.remove(0);
                    }
                    if state.used.len() > MAX_USED {
                        state.used.remove(0);
                    }
                    state.pending += 1;
                }
            } else if status == "DONE" {
                finish_turn(state);
            }

            if status != "DONE" {
                return None;
            }
            let text = v.get("content").and_then(Value::as_str)?.trim();
            if text.is_empty() {
                return None;
            }
            Some(Turn {
                user: false,
                text: text.to_owned(),
                ts,
                end,
            })
        }
        ("MODEL", _) => {
            state.last_step_at = Some(now);
            if let Some(call) = state.calls.iter_mut().find(|c| c.running) {
                // `agy` writes each step once (including backgrounded `RUNNING` commands).
                call.running = false;
                call.error = status == "ERROR";
            }
            state.pending = state.pending.saturating_sub(1);
            None
        }
        _ => None,
    }
}

struct ReadTurn {
    turn: Turn,
    finished: Option<(Vec<String>, Vec<ToolCall>)>,
}

struct ReadBatch {
    turns: Vec<ReadTurn>,
    offset: u64,
    usage: Usage,
    eof: bool,
}

fn read_chunk(
    path: &Path,
    offset: u64,
    window: usize,
    state: &mut AgyActivity,
    now: Instant,
) -> Option<ReadBatch> {
    let mut f = open_transcript(path)?;
    let size = f.metadata().ok()?.len();
    let offset = if offset > size { 0 } else { offset };
    let mut want = window.max(1);
    loop {
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut buf = Vec::new();
        (&mut f).take(want as u64).read_to_end(&mut buf).ok()?;
        let Some(end) = buf.iter().rposition(|b| *b == b'\n') else {
            if buf.len() < want || buf.is_empty() {
                return Some(ReadBatch {
                    turns: Vec::new(),
                    offset,
                    usage: Usage::default(),
                    eof: true,
                });
            }
            if want <= MAX_LINE {
                want = MAX_LINE + 1;
                continue;
            }
            let next_offset = offset + buf.len() as u64;
            return Some(ReadBatch {
                turns: Vec::new(),
                offset: next_offset,
                usage: Usage::default(),
                eof: next_offset >= size,
            });
        };
        let mut turns = Vec::new();
        let mut usage = Usage::default();
        let mut pos = offset;
        for line in buf[..end].split(|b| *b == b'\n') {
            pos += line.len() as u64 + 1;
            if line.is_empty() || line.len() > MAX_LINE {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            if let Some(turn) = process_line(&v, state, &mut usage, now, pos) {
                let finished = if !turn.user {
                    state.finished.take()
                } else {
                    None
                };
                turns.push(ReadTurn { turn, finished });
            }
        }
        let next_offset = offset + end as u64 + 1;
        return Some(ReadBatch {
            turns,
            offset: next_offset,
            usage,
            eof: next_offset >= size,
        });
    }
}

fn backfill_start(path: &Path, end: u64) -> Option<u64> {
    if end <= BACKFILL_BYTES {
        return Some(0);
    }
    let from = end - BACKFILL_BYTES;
    let mut f = open_transcript(path)?;
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.take(BACKFILL_BYTES).read_to_end(&mut buf).ok()?;
    Some(match buf.iter().position(|b| *b == b'\n') {
        Some(i) => from + i as u64 + 1,
        None => end,
    })
}

fn backfill(chat: &Chat, s: &SessionInfo, t: &mut AgyTail, end: u64, now: Instant) -> bool {
    let room = tail::room_of(chat, s);
    let Some(start) = backfill_start(&t.path, end) else {
        return false;
    };
    if start >= end {
        return true;
    }
    let window = usize::try_from(end - start).unwrap_or(usize::MAX);
    let mut scratch = AgyActivity::default();
    let Some(batch) = read_chunk(&t.path, start, window, &mut scratch, now) else {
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
    let now_s = super::now_ms() / 1000;
    let mut trailing_assistant: Option<crate::questions::TurnInput> = None;
    for item in batch.turns.into_iter().skip(skip) {
        if item.turn.user {
            chat.record_question_user(&s.id, "agy", &item.turn.text);
            trailing_assistant = None;
        } else {
            let asked_s = item
                .turn
                .ts
                .as_deref()
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                .and_then(|t| u64::try_from(t.timestamp()).ok())
                .unwrap_or(now_s);
            trailing_assistant = Some(crate::questions::TurnInput {
                user: chat.last_question_user(&s.id),
                text: item.turn.text.clone(),
                asked: Vec::new(),
                turn: item.turn.end,
                asked_s,
            });
        }
        if known.contains(&super::normalize(&item.turn.text)) {
            continue;
        }
        if tail::post(chat, &room, s, &t.meta, item.turn).is_err() {
            return false;
        }
    }
    if let Some(q_turn) = trailing_assistant {
        if let Err(e) = chat.record_question_batch(&s.id, &[q_turn], None, now_s) {
            crate::daemon::log(&format!(
                "questions: failed to record agy backfill for {}: {e}",
                s.id
            ));
            if e.kind() != std::io::ErrorKind::PermissionDenied {
                return false;
            }
        }
    }
    // Preserve live in-progress tool state if we attached mid-turn, but never replay finished turns.
    scratch.finished = None;
    if !scratch.turn_active {
        scratch.calls.clear();
        scratch.used.clear();
        scratch.pending = 0;
    }
    t.activity = scratch;
    t.offset = batch.offset;
    true
}

fn retain_finished_activity(t: &mut AgyTail, event: ChatActivity, now: Instant) -> ChatActivity {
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

fn build_activity(
    room: &RoomRef,
    s: &SessionInfo,
    state: &mut AgyActivity,
    now: Instant,
) -> ChatActivity {
    if state.turn_active
        && s.state.kind != StateKind::Working
        && state
            .last_step_at
            .is_some_and(|at| now.saturating_duration_since(at) >= STALE_TURN_TIMEOUT)
    {
        finish_turn(state);
    }
    if let Some((used, calls)) = state.finished.take() {
        return ChatActivity {
            v: 1,
            room: room.clone(),
            state: ActivityState::Idle,
            current: None,
            used,
            calls,
        };
    }
    if state.turn_active {
        let current = state.calls.iter().rposition(|c| c.running).map(|i| {
            state
                .used
                .get(i)
                .cloned()
                .unwrap_or_else(|| state.calls[i].name.clone())
        });
        return ChatActivity {
            v: 1,
            room: room.clone(),
            state: ActivityState::Working,
            current,
            used: state.used.clone(),
            calls: state.calls.clone(),
        };
    }
    super::activity::blank_idle(room)
}

const TITLE_DB_CAP: u64 = 16 << 20;
const TITLE_WAL_CAP: u64 = 4 << 20;
const TITLE_BUDGET: Duration = Duration::from_millis(100);
const TITLE_RETRY_AFTER: Duration = Duration::from_secs(60);
const COPY_CHUNK: usize = 64 << 10;
const TITLE_EVERY: Duration = Duration::from_secs(10);
type SeenTitles = HashMap<String, (Instant, Option<String>)>;
const TITLE_DB: &str = "conversation_summaries.db";

fn openat_file(dir: &OwnedFd, name: &str) -> Option<File> {
    let cname = CString::new(name).ok()?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    // SAFETY: `dir` is a valid open directory fd and `cname` is a NUL-terminated filename.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), cname.as_ptr(), flags) };
    if fd < 0 {
        return None;
    }
    // SAFETY: `fd` is a newly opened owned file descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    file.metadata().ok()?.is_file().then_some(file)
}

fn within(f: &File, cap: u64) -> bool {
    f.metadata().is_ok_and(|m| m.len() <= cap)
}

fn copy_private(from: File, to: &Path, cap: u64, deadline: Instant) -> Option<()> {
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(to)
        .ok()?;
    let mut from = from.take(cap);
    let mut buf = vec![0u8; COPY_CHUNK];
    loop {
        if Instant::now() >= deadline {
            return None;
        }
        let n = from.read(&mut buf).ok()?;
        if n == 0 {
            return Some(());
        }
        out.write_all(&buf[..n]).ok()?;
    }
}

fn query_title(db: &Path, id: &str, bound: Duration) -> Option<Option<String>> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let conn = Connection::open_with_flags(db, flags).ok()?;
    conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
        .ok()?;
    conn.set_db_config(
        rusqlite::config::DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA,
        false,
    )
    .ok()?;
    conn.execute_batch("PRAGMA query_only = ON;").ok()?;
    let handle = conn.get_interrupt_handle();
    let (stop, timer) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        if timer.recv_timeout(bound) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            handle.interrupt();
        }
    });
    let found = (|| {
        let plain: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type = 'table' \
                 AND name = 'conversation_summaries' AND rootpage > 0 \
                 AND sql NOT LIKE 'CREATE VIRTUAL%'",
                [],
                |r| r.get(0),
            )
            .ok()?;
        let cols: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('conversation_summaries') \
                 WHERE name IN ('conversation_id', 'title')",
                [],
                |r| r.get(0),
            )
            .ok()?;
        if plain != 1 || cols != 2 {
            return None;
        }
        match conn.query_row(
            "SELECT substr(title, 1, 256) FROM conversation_summaries WHERE conversation_id = ?1",
            [id],
            |r| r.get::<_, String>(0),
        ) {
            Ok(title) => Some(Some(title)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Some(None),
            Err(_) => None,
        }
    })();
    drop(stop);
    let _ = watchdog.join();
    let title = found?;
    Some(
        title
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty()),
    )
}

const SCRATCH_PREFIX: &str = "agy-title";

struct Scratch(PathBuf, String);

impl Scratch {
    const SUFFIXES: [&'static str; 4] = ["", "-wal", "-shm", "-journal"];

    fn new(dir: PathBuf) -> Scratch {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Scratch(
            dir,
            format!("{SCRATCH_PREFIX}-{}-{n}.db", std::process::id()),
        )
    }

    fn file(&self, suffix: &str) -> PathBuf {
        self.0.join(format!("{}{suffix}", self.1))
    }

    fn clear(&self) {
        for suffix in Self::SUFFIXES {
            let _ = fs::remove_file(self.file(suffix));
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.clear();
    }
}

fn remove_leftover_scratch(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(SCRATCH_PREFIX))
            && entry.file_type().is_ok_and(|t| t.is_file())
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

type FileSig = (u64, u64, i64, i64);
type TitleKey = (PathBuf, String);
type TitleCache = HashMap<TitleKey, ((FileSig, Option<FileSig>), String)>;

fn file_sig(f: &File) -> Option<FileSig> {
    use std::os::unix::fs::MetadataExt;
    let m = f.metadata().ok()?;
    Some((m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
}

fn wal_header(f: &File) -> Option<(usize, [u8; 32])> {
    use std::os::unix::fs::FileExt;
    let mut buf = [0u8; 32];
    let n = f.read_at(&mut buf, 0).ok()?;
    Some((n, buf))
}

fn read_title(transcript: &Path, scratch: &Path) -> Option<String> {
    read_title_at(transcript, scratch, TITLE_BUDGET, Instant::now())
}

fn read_title_at(
    transcript: &Path,
    scratch: &Path,
    budget: Duration,
    now: Instant,
) -> Option<String> {
    static LAST: std::sync::OnceLock<std::sync::Mutex<TitleCache>> = std::sync::OnceLock::new();
    static FAILED: std::sync::OnceLock<std::sync::Mutex<HashMap<TitleKey, Instant>>> =
        std::sync::OnceLock::new();
    let mut up = transcript.ancestors().skip(3);
    let conv = up.next()?;
    let brain = up.next()?;
    let cli = up.next()?;
    let gemini = up.next()?;
    let home = up.next()?;
    let id = conv.file_name()?.to_str().filter(|id| valid_id(id))?;
    if brain.file_name()?.to_str()? != "brain"
        || cli.file_name()?.to_str()? != "antigravity-cli"
        || gemini.file_name()?.to_str()? != ".gemini"
    {
        return None;
    }
    let key = (home.to_path_buf(), id.to_string());
    let failed = || FAILED.get_or_init(Default::default);
    if lock(failed())
        .get(&key)
        .is_some_and(|at| now.saturating_duration_since(*at) < TITLE_RETRY_AFTER)
    {
        return None;
    }
    let read = read_bounded(
        home,
        id,
        &key,
        scratch,
        budget,
        now,
        LAST.get_or_init(Default::default),
    );
    if read.is_none() {
        let mut failed = lock(failed());
        if failed.len() > 256 {
            failed.clear();
        }
        failed.insert(key, now);
    } else {
        lock(failed()).remove(&key);
    }
    read.flatten()
}

fn read_bounded(
    home: &Path,
    id: &str,
    key: &TitleKey,
    scratch: &Path,
    budget: Duration,
    now: Instant,
    last: &std::sync::Mutex<TitleCache>,
) -> Option<Option<String>> {
    let dir = openat_dir(
        &openat_dir(&open_dir_root(home)?, ".gemini")?,
        "antigravity-cli",
    )?;
    let main = openat_file(&dir, TITLE_DB)?;
    let wal = openat_file(&dir, &format!("{TITLE_DB}-wal"));
    if !within(&main, TITLE_DB_CAP) || wal.as_ref().is_some_and(|w| !within(w, TITLE_WAL_CAP)) {
        return None;
    }
    let sig = (file_sig(&main)?, wal.as_ref().and_then(file_sig));
    if let Some((seen, title)) = lock(last).get(key) {
        if *seen == sig {
            return Some(Some(title.clone()));
        }
    }
    let scratch = Scratch::new(fs::canonicalize(scratch).ok()?);
    let before = wal.as_ref().map(wal_header);
    let copy_deadline = now + budget / 2;
    if let Some(wal) = &wal {
        copy_private(
            wal.try_clone().ok()?,
            &scratch.file("-wal"),
            TITLE_WAL_CAP,
            copy_deadline,
        )?;
    }
    copy_private(
        main.try_clone().ok()?,
        &scratch.file(""),
        TITLE_DB_CAP,
        copy_deadline,
    )?;
    if wal.as_ref().map(wal_header) != before || file_sig(&main)? != sig.0 {
        return None;
    }
    let bound = (now + budget).saturating_duration_since(Instant::now());
    let title = query_title(&scratch.file(""), id, bound)?;
    let Some(title) = title else {
        return Some(None);
    };
    let mut last = lock(last);
    if last.len() > 256 {
        last.clear();
    }
    last.insert(key.clone(), (sig, title.clone()));
    Some(Some(title))
}

pub(super) fn titles(
    chat: &Chat,
    sessions: &[SessionInfo],
    allowed: bool,
) -> Vec<(String, String)> {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<SeenTitles>> = std::sync::OnceLock::new();
    static SWEPT: std::sync::Once = std::sync::Once::new();
    let mut seen = lock(SEEN.get_or_init(Default::default));
    if let Some(store) = chat.store.as_ref() {
        SWEPT.call_once(|| remove_leftover_scratch(store.dir()));
    }
    if !allowed {
        seen.clear();
        return Vec::new();
    }
    let Some(scratch) = chat.store.as_ref().map(|s| s.dir().to_path_buf()) else {
        return Vec::new();
    };
    let bound: Vec<(String, PathBuf)> = {
        let tails = lock(&chat.agy_tails);
        sessions
            .iter()
            .filter(|s| is_agy(s) && s.state.kind != StateKind::Exited)
            .filter_map(|s| Some((s.id.clone(), tails.get(&s.id)?.bound()?.path.clone())))
            .collect()
    };
    seen.retain(|id, _| bound.iter().any(|(b, _)| b == id));
    let now = Instant::now();
    bound
        .into_iter()
        .filter_map(|(id, path)| {
            let fresh = seen
                .get(&id)
                .is_some_and(|(at, _)| now.duration_since(*at) < TITLE_EVERY);
            if !fresh {
                let title = read_title(&path, &scratch);
                seen.insert(id.clone(), (now, title));
            }
            let title = seen.get(&id)?.1.clone()?;
            Some((id, title))
        })
        .collect()
}

pub(super) fn capture(chat: &Chat, sessions: &[SessionInfo], allowed: bool) {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    capture_with_clock(
        chat,
        sessions,
        allowed,
        &|s| resolve_transcript(s, home.as_deref()),
        Instant::now(),
    );
}

#[cfg(test)]
pub(super) fn capture_with(
    chat: &Chat,
    sessions: &[SessionInfo],
    allowed: bool,
    resolve: &dyn Fn(&SessionInfo) -> Option<PathBuf>,
) {
    capture_with_clock(chat, sessions, allowed, resolve, Instant::now());
}

fn capture_with_clock(
    chat: &Chat,
    sessions: &[SessionInfo],
    allowed: bool,
    resolve: &dyn Fn(&SessionInfo) -> Option<PathBuf>,
    now: Instant,
) {
    let Some(store) = chat.store.as_ref() else {
        return;
    };
    let dir = store.dir();
    let mut tails = lock(&chat.agy_tails);
    if !allowed {
        for (id, entry) in tails.drain() {
            let Some(t) = entry.bound() else {
                continue;
            };
            if let Some(s) = sessions.iter().find(|s| s.id == id) {
                let room = tail::room_of(chat, s);
                if t.sent
                    .as_ref()
                    .is_some_and(|prev| prev != &super::activity::blank_idle(&room))
                {
                    chat.retire_activity(&room);
                }
            }
        }
        return;
    }

    for s in sessions.iter().filter(|s| is_agy(s)) {
        let exited = s.state.kind == StateKind::Exited;
        if exited && tails.get(&s.id).and_then(AgyEntry::bound).is_none() {
            continue;
        }
        let room = tail::room_of(chat, s);
        if room.validate().is_err() {
            continue;
        }

        let due = tails.get(&s.id).is_none_or(|e| e.resolve_at() <= now);
        if due && !exited {
            if let Some(path) = resolve(s) {
                let changed = tails
                    .get(&s.id)
                    .and_then(AgyEntry::bound)
                    .is_none_or(|t| t.path != path);
                if changed {
                    if let Some(old) = tails.remove(&s.id).and_then(|e| match e {
                        AgyEntry::Bound(t) => Some(t),
                        AgyEntry::Unbound { .. } => None,
                    }) {
                        if old
                            .sent
                            .as_ref()
                            .is_some_and(|prev| prev != &super::activity::blank_idle(&room))
                        {
                            chat.retire_activity(&room);
                        }
                    }
                    let saved = load_saved(dir, &s.id).filter(|sv| {
                        sv.path == path
                            && sv.child_pid == s.child_pid
                            && sv.created_ms == s.created_ms
                    });
                    let (offset, do_backfill) = match saved {
                        Some(sv) if sv.backfilled => (sv.offset, None),
                        Some(sv) => (sv.offset, Some(sv.offset)),
                        None => {
                            let end = open_transcript(&path)
                                .and_then(|f| f.metadata().ok())
                                .map(|m| m.len())
                                .unwrap_or(0);
                            (end, Some(end))
                        }
                    };
                    let mut t = AgyTail {
                        path,
                        offset,
                        resolve_at: now + RESOLVE_EVERY,
                        meta: SessionMeta {
                            agent: s.profile.clone().or_else(|| Some("agy".into())),
                            ..SessionMeta::default()
                        },
                        activity: AgyActivity::default(),
                        sent: None,
                        finished_activity_until: None,
                    };
                    if let Some(end) = do_backfill {
                        if !backfill(chat, s, &mut t, end, now) {
                            tails.insert(
                                s.id.clone(),
                                AgyEntry::Unbound {
                                    resolve_at: now + UNBOUND_RESOLVE_EVERY,
                                },
                            );
                            continue;
                        }
                    }
                    save(dir, &s.id, s, &t);
                    tails.insert(s.id.clone(), AgyEntry::Bound(Box::new(t)));
                } else if let Some(entry) = tails.get_mut(&s.id) {
                    entry.set_resolve_at(now + RESOLVE_EVERY);
                }
            } else {
                if let Some(AgyEntry::Bound(old)) = tails.remove(&s.id) {
                    if old
                        .sent
                        .as_ref()
                        .is_some_and(|prev| prev != &super::activity::blank_idle(&room))
                    {
                        chat.retire_activity(&room);
                    }
                }
                tails.insert(
                    s.id.clone(),
                    AgyEntry::Unbound {
                        resolve_at: now + UNBOUND_RESOLVE_EVERY,
                    },
                );
            }
        }

        let Some(t) = tails.get_mut(&s.id).and_then(AgyEntry::bound_mut) else {
            continue;
        };
        let mut next_activity = t.activity.clone();
        let Some(batch) = read_chunk(&t.path, t.offset, WINDOW, &mut next_activity, now) else {
            continue;
        };
        let mut next_meta = t.meta.clone();
        update_meta(&mut next_meta, s.profile.as_deref(), &batch.usage);
        let now_s = super::now_ms() / 1000;
        let mut q_turns = Vec::new();
        let mut failed = false;
        for item in batch.turns {
            if item.turn.user {
                chat.record_question_user(&s.id, "agy", &item.turn.text);
            } else {
                let asked_s = item
                    .turn
                    .ts
                    .as_deref()
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                    .and_then(|t| u64::try_from(t.timestamp()).ok())
                    .unwrap_or(now_s);
                q_turns.push(crate::questions::TurnInput {
                    user: chat.last_question_user(&s.id),
                    text: item.turn.text.clone(),
                    asked: Vec::new(),
                    turn: item.turn.end,
                    asked_s,
                });
            }
            let pre_activity = item.finished.and_then(|(used, calls)| {
                let finished_event = ChatActivity {
                    v: 1,
                    room: room.clone(),
                    state: ActivityState::Idle,
                    current: None,
                    used,
                    calls,
                };
                let finished_event = retain_finished_activity(t, finished_event, now);
                let (epoch, seq) = chat.publish_activity(&finished_event)?;
                t.sent = Some(finished_event.clone());
                Some((epoch, seq, finished_event))
            });
            if tail::post_with_activity(chat, &room, s, &next_meta, item.turn, pre_activity)
                .is_err()
            {
                failed = true;
                break;
            }
        }
        if failed {
            continue;
        }
        if !q_turns.is_empty() {
            if let Err(e) = chat.record_question_batch(&s.id, &q_turns, None, now_s) {
                crate::daemon::log(&format!(
                    "questions: failed to record agy batch for {}: {e}",
                    s.id
                ));
                if e.kind() != std::io::ErrorKind::PermissionDenied {
                    continue;
                }
            }
        }
        t.meta = next_meta;
        t.activity = next_activity;
        if batch.offset != t.offset {
            t.offset = batch.offset;
            save(dir, &s.id, s, t);
        }

        let event = build_activity(&room, s, &mut t.activity, now);
        let event = retain_finished_activity(t, event, now);
        if t.sent.as_ref() != Some(&event) {
            chat.publish_activity(&event);
            t.sent = Some(event);
        }
        chat.mention_pass(&room, !failed && batch.eof);
    }

    let exited_rooms: Vec<RoomRef> = tails
        .iter()
        .filter_map(|(id, entry)| {
            let t = entry.bound()?;
            let live = sessions
                .iter()
                .any(|s| s.id == *id && s.state.kind != StateKind::Exited);
            if live {
                return None;
            }
            let s = sessions.iter().find(|s| s.id == *id)?;
            let room = tail::room_of(chat, s);
            t.sent
                .as_ref()
                .is_some_and(|prev| prev != &super::activity::blank_idle(&room))
                .then_some(room)
        })
        .collect();
    for room in exited_rooms {
        chat.retire_activity(&room);
    }
    tails.retain(|id, _| {
        sessions
            .iter()
            .any(|s| s.id == *id && s.state.kind != StateKind::Exited)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    const SID: &str = "s_agytest001";

    fn agy_session(id: &str, kind: &str, manager: bool) -> SessionInfo {
        let mut s: SessionInfo = serde_json::from_value(json!({
            "id": id,
            "name": "Agy",
            "argv": ["agy"],
            "cwd": "/work/project",
            "profile": "agy",
            "state": {"kind": kind, "since_ms": 1000, "detail": null},
            "created_ms": 1000,
            "cols": 80,
            "rows": 24,
            "shim_pid": 10,
            "child_pid": 20,
            "no_sandbox": true
        }))
        .unwrap();
        s.manager = manager;
        s
    }

    fn make_transcript(root: &Path, conv_id: &str) -> PathBuf {
        let dir = root
            .join(".gemini")
            .join("antigravity-cli")
            .join("brain")
            .join(conv_id)
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("transcript_full.jsonl");
        fs::write(&path, "").unwrap();
        path
    }

    fn append(path: &Path, line: &str) {
        let mut f = OpenOptions::new().append(true).open(path).unwrap();
        f.write_all(line.as_bytes()).unwrap();
    }

    fn jline(v: Value) -> String {
        format!("{v}\n")
    }

    fn bodies(chat: &Chat, id: &str) -> Vec<String> {
        chat.history(&chat.session_room(id), None, None)
            .unwrap()
            .into_iter()
            .map(|m| m.body_md)
            .collect()
    }

    fn manager_bodies(chat: &Chat) -> Vec<String> {
        chat.history(&chat.manager_room(), None, None)
            .unwrap()
            .into_iter()
            .map(|m| m.body_md)
            .collect()
    }

    fn drain(rx: &super::super::ActivityRx) -> Vec<ChatActivity> {
        rx.take(Duration::ZERO)
    }

    #[test]
    fn mirrors_turns_and_tool_activity_without_leaking_args_thinking_or_output() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        chat.set_activity_consent(true);
        let rx = chat.subscribe_activity();
        let log = make_transcript(tmp.path(), "11111111-1111-1111-1111-111111111111");
        let s = [agy_session(SID, "working", false)];
        let resolve = |_: &SessionInfo| Some(log.clone());

        capture_with(&chat, &s, true, &resolve);
        drain(&rx);

        append(
            &log,
            &jline(json!({
                "step_index": 0,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "created_at": "2026-12-01T00:00:01Z",
                "content": "check status"
            })),
        );
        append(
            &log,
            &jline(json!({
                "step_index": 1,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "created_at": "2026-12-01T00:00:02Z",
                "model": "gemini-4-neon-medium",
                "input_tokens": 1200,
                "cache_read_tokens": 3800,
                "thinking": "SECRET_THINKING_TEXT",
                "content": "Checking now.",
                "tool_calls": [
                    {"name": "run_command", "args": {"CommandLine": "API_TOKEN=SECRET_ARG_VALUE cargo test -p tmgr"}}
                ]
            })),
        );
        capture_with(&chat, &s, true, &resolve);

        assert_eq!(bodies(&chat, SID), ["check status", "Checking now."]);
        let live = drain(&rx);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].state, ActivityState::Working);
        assert_eq!(live[0].current.as_deref(), Some("run_command"));
        assert_eq!(live[0].calls.len(), 1);
        assert!(live[0].calls[0].running);
        assert_eq!(live[0].calls[0].name, "run_command");
        assert_eq!(live[0].calls[0].summary, "API_TOKEN=… cargo test -p tmgr");
        let wire = serde_json::to_string(&live).unwrap();
        assert!(!wire.contains("SECRET_ARG_VALUE"));
        assert!(!wire.contains("SECRET_THINKING_TEXT"));

        append(
            &log,
            &jline(json!({
                "step_index": 2,
                "source": "MODEL",
                "type": "GENERIC",
                "status": "RUNNING",
                "created_at": "2026-12-01T00:00:03Z",
                "content": "SECRET_TOOL_OUTPUT"
            })),
        );
        append(
            &log,
            &jline(json!({
                "step_index": 3,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "created_at": "2026-12-01T00:00:04Z",
                "model": "gemini-4-neon-medium",
                "content": "All green."
            })),
        );
        capture_with(&chat, &s, true, &resolve);

        assert_eq!(
            bodies(&chat, SID),
            ["check status", "Checking now.", "All green."]
        );
        let done = drain(&rx);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].state, ActivityState::Idle);
        assert_eq!(done[0].current, None);
        assert_eq!(done[0].used, ["run_command"]);
        assert_eq!(done[0].calls.len(), 1);
        assert!(!done[0].calls[0].running);
        assert!(!done[0].calls[0].error);
        let wire = serde_json::to_string(&done).unwrap();
        assert!(!wire.contains("SECRET_TOOL_OUTPUT"));
    }

    #[test]
    fn wake_up_turn_without_user_input_and_partial_trailing_line() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        chat.set_activity_consent(true);
        let rx = chat.subscribe_activity();
        let log = make_transcript(tmp.path(), "22222222-2222-2222-2222-222222222222");
        let s = [agy_session(SID, "working", false)];
        let resolve = |_: &SessionInfo| Some(log.clone());
        let t0 = Instant::now();

        capture_with_clock(&chat, &s, true, &resolve, t0);
        drain(&rx);

        append(
            &log,
            &jline(json!({
                "step_index": 0,
                "source": "SYSTEM",
                "type": "SYSTEM_MESSAGE",
                "status": "DONE",
                "content": "internal swarm wakeup"
            })),
        );
        append(
            &log,
            &jline(json!({
                "step_index": 1,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "tool_calls": [{"name": "read_file", "args": {"Path": "/x"}}]
            })),
        );
        // Partial line without newline must not advance past it or fail.
        let final_line = jline(json!({
            "step_index": 2,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "content": "Finished wakeup."
        }));
        let split = final_line.len() / 2;
        append(&log, &final_line[..split]);

        capture_with_clock(&chat, &s, true, &resolve, t0 + Duration::from_secs(1));
        assert!(bodies(&chat, SID).is_empty());
        let live = drain(&rx);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].state, ActivityState::Working);
        assert_eq!(live[0].current.as_deref(), Some("read_file: x"));
        assert_eq!(live[0].calls[0].summary, "/x");

        append(&log, &final_line[split..]);
        capture_with_clock(&chat, &s, true, &resolve, t0 + Duration::from_secs(2));
        assert_eq!(bodies(&chat, SID), ["Finished wakeup."]);
        let done = drain(&rx);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].state, ActivityState::Idle);
        assert_eq!(done[0].used, ["read_file: x"]);
    }

    #[test]
    fn rebinds_cleanly_when_lock_moves_to_a_new_conversation() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        chat.set_activity_consent(true);
        let log_a = make_transcript(tmp.path(), "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
        let log_b = make_transcript(tmp.path(), "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb");
        append(
            &log_a,
            &jline(json!({
                "step_index": 0,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "content": "from conv A"
            })),
        );
        let current = RefCell::new(log_a.clone());
        let resolve = |_: &SessionInfo| Some(current.borrow().clone());
        let s = [agy_session(SID, "working", false)];
        let t0 = Instant::now();

        capture_with_clock(&chat, &s, true, &resolve, t0);
        assert_eq!(bodies(&chat, SID), ["from conv A"]);

        append(
            &log_b,
            &jline(json!({
                "step_index": 0,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "content": "from conv B"
            })),
        );
        *current.borrow_mut() = log_b;
        capture_with_clock(
            &chat,
            &s,
            true,
            &resolve,
            t0 + RESOLVE_EVERY + Duration::from_secs(1),
        );
        assert_eq!(bodies(&chat, SID), ["from conv A", "from conv B"]);
        // Polling again does not duplicate.
        capture_with_clock(
            &chat,
            &s,
            true,
            &resolve,
            t0 + RESOLVE_EVERY + Duration::from_secs(2),
        );
        assert_eq!(bodies(&chat, SID), ["from conv A", "from conv B"]);
    }

    #[test]
    fn symlinked_brain_directory_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real_brain");
        let conv = "33333333-3333-3333-3333-333333333333";
        let logs = real.join(conv).join(".system_generated").join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("transcript_full.jsonl"), "{}\n").unwrap();

        let agy_root = tmp.path().join(".gemini").join("antigravity-cli");
        fs::create_dir_all(&agy_root).unwrap();
        std::os::unix::fs::symlink(&real, agy_root.join("brain")).unwrap();

        assert!(transcript_path(tmp.path(), conv).is_none());
        assert!(open_transcript(
            &agy_root
                .join("brain")
                .join(conv)
                .join(".system_generated")
                .join("logs")
                .join("transcript_full.jsonl")
        )
        .is_none());
    }

    #[test]
    fn losing_lock_on_re_resolve_unbinds_and_retires_activity() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        chat.set_activity_consent(true);
        let rx = chat.subscribe_activity();
        let log = make_transcript(tmp.path(), "88888888-8888-8888-8888-888888888888");
        let current = RefCell::new(Some(log.clone()));
        let resolve = |_: &SessionInfo| current.borrow().clone();
        let s = [agy_session(SID, "working", false)];
        let t0 = Instant::now();

        capture_with_clock(&chat, &s, true, &resolve, t0);
        append(
            &log,
            &jline(json!({
                "step_index": 0,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "tool_calls": [{"name": "run_command", "args": {}}]
            })),
        );
        capture_with_clock(&chat, &s, true, &resolve, t0 + Duration::from_secs(1));
        assert_eq!(drain(&rx)[0].state, ActivityState::Working);

        *current.borrow_mut() = None;
        append(
            &log,
            &jline(json!({
                "step_index": 1,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "content": "should not be mirrored after unlock"
            })),
        );
        capture_with_clock(
            &chat,
            &s,
            true,
            &resolve,
            t0 + RESOLVE_EVERY + Duration::from_secs(1),
        );
        assert!(bodies(&chat, SID).is_empty());
        let retired = drain(&rx);
        assert_eq!(retired.len(), 1);
        assert_eq!(retired[0].state, ActivityState::Idle);
        assert!(retired[0].used.is_empty());
    }

    #[test]
    fn consent_revoke_retires_activity_and_stops_reading() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        chat.set_activity_consent(true);
        let rx = chat.subscribe_activity();
        let log = make_transcript(tmp.path(), "44444444-4444-4444-4444-444444444444");
        let s = [agy_session(SID, "working", false)];
        let called = std::cell::Cell::new(0usize);
        let resolve = |_: &SessionInfo| {
            called.set(called.get() + 1);
            Some(log.clone())
        };

        capture_with(&chat, &s, false, &resolve);
        assert_eq!(called.get(), 0);
        assert!(drain(&rx).is_empty());

        capture_with(&chat, &s, true, &resolve);
        append(
            &log,
            &jline(json!({
                "step_index": 0,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "tool_calls": [{"name": "run_command", "args": {}}]
            })),
        );
        capture_with(&chat, &s, true, &resolve);
        assert_eq!(drain(&rx)[0].state, ActivityState::Working);

        let before = called.get();
        chat.set_activity_consent(false);
        capture_with(&chat, &s, false, &resolve);
        assert_eq!(called.get(), before);
        let retired = drain(&rx);
        assert_eq!(retired.len(), 1);
        assert_eq!(retired[0].state, ActivityState::Idle);
        assert!(retired[0].used.is_empty());
        assert!(retired[0].calls.is_empty());
    }

    #[test]
    fn manager_session_drops_user_turns_and_dedupes_manager_posts() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        chat.set_activity_consent(true);
        let log = make_transcript(tmp.path(), "55555555-5555-5555-5555-555555555555");
        let s = [agy_session(SID, "working", true)];
        let resolve = |_: &SessionInfo| Some(log.clone());

        capture_with(&chat, &s, true, &resolve);
        chat.post(
            chat.manager_room(),
            tmgr_ipc::chat::Author {
                kind: AuthorKind::Manager,
                id: "manager".into(),
                machine: None,
                device: None,
                agent: None,
            },
            "All sessions idle.".into(),
            None,
            Vec::new(),
        )
        .unwrap();
        append(
            &log,
            &jline(json!({
                "step_index": 0,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "content": "owner question"
            })),
        );
        append(
            &log,
            &jline(json!({
                "step_index": 1,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "content": "All sessions idle."
            })),
        );
        append(
            &log,
            &jline(json!({
                "step_index": 2,
                "source": "MODEL",
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "content": "Second reply."
            })),
        );
        capture_with(&chat, &s, true, &resolve);
        assert_eq!(
            manager_bodies(&chat),
            ["All sessions idle.", "Second reply."]
        );
        assert!(bodies(&chat, SID).is_empty());
    }

    #[test]
    fn the_conversation_id_is_the_presence_lock_the_process_holds_open() {
        let tmp = tempfile::tempdir().unwrap();
        let presence = tmp.path().join(".gemini/antigravity-cli/presence");
        fs::create_dir_all(&presence).unwrap();
        let pid = std::process::id();
        assert_eq!(presence_conversation_id(tmp.path(), pid), None);
        let _held = File::create(presence.join("Ab12Cd34ef.lock")).unwrap();
        assert_eq!(
            presence_conversation_id(tmp.path(), pid).as_deref(),
            Some("Ab12Cd34ef")
        );
        assert_eq!(presence_conversation_id(tmp.path(), 0), None);
        let _second = File::create(presence.join("Zz99Yy88xx.lock")).unwrap();
        assert_eq!(presence_conversation_id(tmp.path(), pid), None);
    }

    #[test]
    fn presence_lock_extraction_validates_regular_lock_files() {
        let tmp = tempfile::tempdir().unwrap();
        let presence = tmp.path().join("presence");
        fs::create_dir_all(&presence).unwrap();
        let lock_file = presence.join("66666666-6666-6666-6666-666666666666.lock");
        fs::write(&lock_file, "").unwrap();
        assert_eq!(
            extract_lock_id(&presence, &lock_file).as_deref(),
            Some("66666666-6666-6666-6666-666666666666")
        );
        // Presence dir itself is ignored.
        assert!(extract_lock_id(&presence, &presence).is_none());
        // Symlinked lock file is refused.
        let sym = presence.join("77777777-7777-7777-7777-777777777777.lock");
        std::os::unix::fs::symlink(&lock_file, &sym).unwrap();
        assert!(extract_lock_id(&presence, &sym).is_none());
    }

    #[test]
    fn unbound_session_backs_off_resolve_attempts() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        let s = [agy_session(SID, "working", false)];
        let calls = std::cell::Cell::new(0usize);
        let resolve = |_: &SessionInfo| {
            calls.set(calls.get() + 1);
            None
        };
        let t0 = Instant::now();
        capture_with_clock(&chat, &s, true, &resolve, t0);
        capture_with_clock(&chat, &s, true, &resolve, t0 + Duration::from_millis(250));
        assert_eq!(calls.get(), 1);
        capture_with_clock(
            &chat,
            &s,
            true,
            &resolve,
            t0 + UNBOUND_RESOLVE_EVERY + Duration::from_millis(1),
        );
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn unwraps_user_request_xml_and_dedupes_against_sent_and_backfill_owner_messages() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        let log = make_transcript(tmp.path(), "99999999-9999-9999-9999-999999999999");
        let s = [agy_session(SID, "working", false)];
        let resolve = |_: &SessionInfo| Some(log.clone());

        let backfill_q = "какой статус у нас по 11523?";
        chat.post(
            chat.session_room(SID),
            Chat::owner(),
            backfill_q.into(),
            None,
            Vec::new(),
        )
        .unwrap();
        append(
            &log,
            &jline(json!({
                "step_index": 0,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "created_at": "2026-12-01T02:10:34Z",
                "content": format!(
                    "<USER_REQUEST>\n{backfill_q}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-01T03:10:34+01:00.\n</ADDITIONAL_METADATA>"
                )
            })),
        );
        // Initial bind triggers backfill: owner message must not be duplicated.
        capture_with(&chat, &s, true, &resolve);
        assert_eq!(bodies(&chat, SID), [backfill_q]);

        // Live message sent from Manager Chat must dedupe via take_sent.
        let live_q = "проверь деплой с <ADDITIONAL_METADATA>x</ADDITIONAL_METADATA>";
        chat.post(
            chat.session_room(SID),
            Chat::owner(),
            live_q.into(),
            None,
            Vec::new(),
        )
        .unwrap();
        chat.remember_sent(SID, live_q);
        append(
            &log,
            &jline(json!({
                "step_index": 1,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "created_at": "2026-12-01T02:11:00Z",
                "content": format!(
                    "<SYSTEM_MESSAGE>\n[swarm] ping\n</SYSTEM_MESSAGE>\n<USER_REQUEST>\n{live_q}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-01T03:11:00+01:00.\n</ADDITIONAL_METADATA>"
                )
            })),
        );
        // Direct terminal input wrapped in XML must show clean unwrapped text.
        append(
            &log,
            &jline(json!({
                "step_index": 2,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "created_at": "2026-12-01T02:12:00Z",
                "content": "<USER_REQUEST>\ndirect terminal prompt\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-01T03:12:00+01:00.\n</ADDITIONAL_METADATA>"
            })),
        );
        capture_with(&chat, &s, true, &resolve);
        assert_eq!(
            bodies(&chat, SID),
            [backfill_q, live_q, "direct terminal prompt"]
        );
    }

    #[test]
    fn dedupes_sent_multiline_paste_when_agy_expands_tabs_and_trims_line_spaces() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        let log = make_transcript(tmp.path(), "88888888-8888-8888-8888-888888888888");
        let s = [agy_session(SID, "working", false)];
        let resolve = |_: &SessionInfo| Some(log.clone());

        let backfill_sent =
            "host % ./scripts/install.sh \n\tstate = xpcproxy\n\t\tstate = active\n";
        let backfill_echo =
            "host % ./scripts/install.sh\n    state = xpcproxy\n        state = active";
        chat.post(
            chat.session_room(SID),
            Chat::owner(),
            backfill_sent.into(),
            None,
            Vec::new(),
        )
        .unwrap();
        append(
            &log,
            &jline(json!({
                "step_index": 0,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "created_at": "2026-12-01T02:10:34Z",
                "content": format!(
                    "<USER_REQUEST>\n{backfill_echo}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nmeta\n</ADDITIONAL_METADATA>"
                )
            })),
        );
        capture_with(&chat, &s, true, &resolve);
        assert_eq!(bodies(&chat, SID), [backfill_sent]);

        let live_sent =
            "host % ./scripts/install.sh \n\tstate = xpcproxy\n\truns = 1\n\t\tstate = active\x07";
        let live_echo = "host % ./scripts/install.sh\n    state = xpcproxy\n    runs = 1\n        state = active";
        chat.post(
            chat.session_room(SID),
            Chat::owner(),
            live_sent.into(),
            None,
            Vec::new(),
        )
        .unwrap();
        chat.remember_sent(SID, live_sent);
        append(
            &log,
            &jline(json!({
                "step_index": 1,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "created_at": "2026-12-01T02:11:34Z",
                "content": format!(
                    "<USER_REQUEST>\n{live_echo}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nmeta\n</ADDITIONAL_METADATA>"
                )
            })),
        );
        capture_with(&chat, &s, true, &resolve);
        assert_eq!(bodies(&chat, SID), [backfill_sent, live_sent]);
    }

    #[test]
    fn skips_system_and_metadata_only_user_input_while_keeping_plain_text() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        let log = make_transcript(tmp.path(), "abababab-abab-abab-abab-abababababab");
        let s = [agy_session(SID, "working", false)];
        let resolve = |_: &SessionInfo| Some(log.clone());

        capture_with(&chat, &s, true, &resolve);

        append(
            &log,
            &jline(json!({
                "step_index": 0,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "content": "<SYSTEM_MESSAGE>\n[Message] wakeup\n</SYSTEM_MESSAGE>"
            })),
        );
        append(
            &log,
            &jline(json!({
                "step_index": 1,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "content": "The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] board #56\n</SYSTEM_MESSAGE>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-01T03:12:00+01:00.\n</ADDITIONAL_METADATA>"
            })),
        );
        append(
            &log,
            &jline(json!({
                "step_index": 2,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "content": "<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-01T03:12:00+01:00.\n</ADDITIONAL_METADATA>"
            })),
        );
        append(
            &log,
            &jline(json!({
                "step_index": 3,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "status": "DONE",
                "content": "plain non-xml prompt"
            })),
        );
        capture_with(&chat, &s, true, &resolve);
        assert_eq!(bodies(&chat, SID), ["plain non-xml prompt"]);
    }

    #[test]
    fn unwrap_user_input_strips_user_settings_change_blocks_and_preserves_text() {
        let wrapped = "<USER_SETTINGS_CHANGE>\nModel changed to Gemini 4\n</USER_SETTINGS_CHANGE>\n\n<USER_REQUEST>\nplease run the tests\n</USER_REQUEST>";
        assert_eq!(
            unwrap_user_input(wrapped).as_deref(),
            Some("please run the tests")
        );

        let inline = "<USER_REQUEST>\nfirst line\n\n<USER_SETTINGS_CHANGE>\nEffort set to high\n</USER_SETTINGS_CHANGE>\n\nsecond line\n</USER_REQUEST>";
        assert_eq!(
            unwrap_user_input(inline).as_deref(),
            Some("first line\n\nsecond line")
        );

        let plain =
            "check status\n\n<USER_SETTINGS_CHANGE>\nSetting updated\n</USER_SETTINGS_CHANGE>\n";
        assert_eq!(unwrap_user_input(plain).as_deref(), Some("check status"));

        let only_settings = "<USER_SETTINGS_CHANGE>\nOnly internal notice\n</USER_SETTINGS_CHANGE>";
        assert_eq!(unwrap_user_input(only_settings), None);
    }

    #[test]
    fn unwrap_user_input_preserves_literal_closing_tag_and_strips_metadata_on_unclosed_tag() {
        let with_literal_close = "<USER_REQUEST>\nfix </USER_REQUEST> handling\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-01T03:12:00+01:00.\n</ADDITIONAL_METADATA>";
        assert_eq!(
            unwrap_user_input(with_literal_close).as_deref(),
            Some("fix </USER_REQUEST> handling")
        );

        let unclosed = "<USER_REQUEST>\nunclosed prompt\n<ADDITIONAL_METADATA>\nThe current local time is: 2026-12-01T03:12:00+01:00.\n</ADDITIONAL_METADATA>";
        assert_eq!(
            unwrap_user_input(unclosed).as_deref(),
            Some("unclosed prompt")
        );
    }

    #[test]
    fn multi_turn_batch_publishes_each_turns_finished_activity_before_its_reply() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        chat.set_activity_consent(true);
        let log = make_transcript(tmp.path(), "88888888-8888-8888-8888-888888888888");
        let s = [agy_session(SID, "working", false)];
        let resolve = |_: &SessionInfo| Some(log.clone());
        capture_with(&chat, &s, true, &resolve);
        let rx = chat.subscribe_activity();
        let chat_rx = chat.subscribe();

        append(
            &log,
            &format!(
                "{}{}{}{}{}{}",
                jline(json!({
                    "step_index": 1,
                    "source": "MODEL",
                    "type": "PLANNER_RESPONSE",
                    "status": "DONE",
                    "tool_calls": [{"name": "read_file"}]
                })),
                jline(json!({
                    "step_index": 2,
                    "source": "MODEL",
                    "type": "GENERIC",
                    "status": "DONE"
                })),
                jline(json!({
                    "step_index": 3,
                    "source": "MODEL",
                    "type": "PLANNER_RESPONSE",
                    "status": "DONE",
                    "content": "First reply."
                })),
                jline(json!({
                    "step_index": 4,
                    "source": "MODEL",
                    "type": "PLANNER_RESPONSE",
                    "status": "DONE",
                    "tool_calls": [{"name": "edit_file"}]
                })),
                jline(json!({
                    "step_index": 5,
                    "source": "MODEL",
                    "type": "GENERIC",
                    "status": "DONE"
                })),
                jline(json!({
                    "step_index": 6,
                    "source": "MODEL",
                    "type": "PLANNER_RESPONSE",
                    "status": "DONE",
                    "content": "Second reply."
                })),
            ),
        );
        capture_with(&chat, &s, true, &resolve);

        let msgs: Vec<String> = chat_rx.try_iter().map(|p| p.message.body_md).collect();
        assert_eq!(msgs, ["First reply.", "Second reply."]);
        let events = rx.take(Duration::ZERO);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].state, ActivityState::Idle);
        assert_eq!(events[0].used, ["edit_file"]);
        assert_eq!(events[0].calls.len(), 1);
        assert_eq!(events[0].calls[0].name, "edit_file");
    }

    fn summaries_db(root: &Path, rows: &[(&str, &str)]) {
        let dir = root.join(".gemini").join("antigravity-cli");
        fs::create_dir_all(&dir).unwrap();
        let c = Connection::open(dir.join(TITLE_DB)).unwrap();
        c.execute_batch(
            "CREATE TABLE conversation_summaries(conversation_id text PRIMARY KEY, title text NOT NULL DEFAULT '');",
        )
        .unwrap();
        for (id, title) in rows {
            c.execute(
                "INSERT INTO conversation_summaries VALUES(?1, ?2)",
                [id, title],
            )
            .unwrap();
        }
    }

    fn db_path(root: &Path) -> PathBuf {
        root.join(".gemini/antigravity-cli").join(TITLE_DB)
    }

    const MINE: &str = "11111111-aaaa-bbbb-cccc-000000000001";

    fn title_in(root: &Path, id: &str, scratch: &Path) -> Option<String> {
        read_title(&make_transcript(root, id), scratch)
    }

    #[test]
    fn the_title_is_read_for_the_bound_conversation_only() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let other = "22222222-aaaa-bbbb-cccc-000000000002";
        let blank = "33333333-aaaa-bbbb-cccc-000000000003";
        summaries_db(
            tmp.path(),
            &[(MINE, "  Auth refactor "), (other, "Other"), (blank, "")],
        );
        assert_eq!(
            title_in(tmp.path(), MINE, scratch.path()).as_deref(),
            Some("Auth refactor")
        );
        assert_eq!(title_in(tmp.path(), blank, scratch.path()), None);
        assert_eq!(
            title_in(
                tmp.path(),
                "44444444-aaaa-bbbb-cccc-000000000004",
                scratch.path()
            ),
            None
        );
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_missing_database_or_a_foreign_path_gives_no_title() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let path = make_transcript(tmp.path(), MINE);
        assert_eq!(read_title(&path, scratch.path()), None);
        assert_eq!(
            read_title(Path::new("/tmp/x/transcript_full.jsonl"), scratch.path()),
            None
        );
    }

    #[test]
    fn the_title_follows_a_rename() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        summaries_db(tmp.path(), &[(MINE, "First")]);
        assert_eq!(
            title_in(tmp.path(), MINE, scratch.path()).as_deref(),
            Some("First")
        );
        Connection::open(db_path(tmp.path()))
            .unwrap()
            .execute("UPDATE conversation_summaries SET title='Renamed'", [])
            .unwrap();
        assert_eq!(
            title_in(tmp.path(), MINE, scratch.path()).as_deref(),
            Some("Renamed")
        );
    }

    #[test]
    fn a_view_or_a_virtual_table_in_place_of_the_table_gives_no_title() {
        let scratch = tempfile::tempdir().unwrap();
        for ddl in [
            "CREATE TABLE real(conversation_id text, title text);
             INSERT INTO real VALUES('11111111-aaaa-bbbb-cccc-000000000001', 'Faked');
             CREATE VIEW conversation_summaries AS SELECT conversation_id, title FROM real;",
            "CREATE VIRTUAL TABLE conversation_summaries USING fts5(conversation_id, title);
             INSERT INTO conversation_summaries VALUES('11111111-aaaa-bbbb-cccc-000000000001', 'Faked');",
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join(".gemini/antigravity-cli");
            fs::create_dir_all(&dir).unwrap();
            Connection::open(dir.join(TITLE_DB))
                .unwrap()
                .execute_batch(ddl)
                .unwrap();
            let started = Instant::now();
            assert_eq!(title_in(tmp.path(), MINE, scratch.path()), None);
            assert!(started.elapsed() < Duration::from_secs(2));
        }
    }

    #[test]
    fn a_table_without_the_expected_columns_gives_no_title() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".gemini/antigravity-cli");
        fs::create_dir_all(&dir).unwrap();
        Connection::open(dir.join(TITLE_DB))
            .unwrap()
            .execute_batch("CREATE TABLE conversation_summaries(conversation_id text, name text);")
            .unwrap();
        assert_eq!(title_in(tmp.path(), MINE, scratch.path()), None);
    }

    #[test]
    fn a_symlinked_database_or_directory_gives_no_title() {
        let scratch = tempfile::tempdir().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        summaries_db(elsewhere.path(), &[(MINE, "Planted")]);
        let dir = tmp.path().join(".gemini/antigravity-cli");
        fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(db_path(elsewhere.path()), dir.join(TITLE_DB)).unwrap();
        assert_eq!(title_in(tmp.path(), MINE, scratch.path()), None);

        let tmp2 = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp2.path().join(".gemini")).unwrap();
        std::os::unix::fs::symlink(
            elsewhere.path().join(".gemini/antigravity-cli"),
            tmp2.path().join(".gemini/antigravity-cli"),
        )
        .unwrap();
        let path = tmp2
            .path()
            .join(".gemini/antigravity-cli/brain")
            .join(MINE)
            .join(".system_generated/logs/transcript_full.jsonl");
        assert_eq!(read_title(&path, scratch.path()), None);
    }

    #[test]
    fn an_oversized_database_gives_no_title() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        summaries_db(tmp.path(), &[(MINE, "Big")]);
        let f = OpenOptions::new()
            .write(true)
            .open(db_path(tmp.path()))
            .unwrap();
        f.set_len(TITLE_DB_CAP + 1).unwrap();
        assert_eq!(title_in(tmp.path(), MINE, scratch.path()), None);
    }

    #[test]
    fn an_oversized_wal_gives_no_title_and_copies_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        summaries_db(tmp.path(), &[(MINE, "Wal")]);
        let wal = tmp
            .path()
            .join(".gemini/antigravity-cli")
            .join(format!("{TITLE_DB}-wal"));
        let f = File::create(&wal).unwrap();
        f.set_len(TITLE_WAL_CAP + 1).unwrap();
        assert_eq!(title_in(tmp.path(), MINE, scratch.path()), None);
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_copy_over_its_time_budget_is_aborted() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        summaries_db(tmp.path(), &[(MINE, "Slow")]);
        let path = make_transcript(tmp.path(), MINE);
        assert_eq!(
            read_title_at(&path, scratch.path(), Duration::ZERO, Instant::now()),
            None
        );
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);
        assert_eq!(
            read_title_at(
                &path,
                scratch.path(),
                TITLE_BUDGET,
                Instant::now() + TITLE_RETRY_AFTER
            )
            .as_deref(),
            Some("Slow")
        );
    }

    #[test]
    fn a_failed_read_is_not_retried_within_the_backoff_window() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        summaries_db(tmp.path(), &[(MINE, "Later")]);
        let path = make_transcript(tmp.path(), MINE);
        let t0 = Instant::now();
        let big = OpenOptions::new()
            .write(true)
            .open(db_path(tmp.path()))
            .unwrap();
        let healthy = fs::read(db_path(tmp.path())).unwrap();
        big.set_len(TITLE_DB_CAP + 1).unwrap();
        assert_eq!(read_title_at(&path, scratch.path(), TITLE_BUDGET, t0), None);
        fs::write(db_path(tmp.path()), healthy).unwrap();
        let soon = t0 + TITLE_RETRY_AFTER - Duration::from_secs(1);
        assert_eq!(
            read_title_at(&path, scratch.path(), TITLE_BUDGET, soon),
            None
        );
        let later = t0 + TITLE_RETRY_AFTER;
        assert_eq!(
            read_title_at(&path, scratch.path(), TITLE_BUDGET, later).as_deref(),
            Some("Later")
        );
    }

    #[test]
    fn leftover_scratch_files_are_swept_and_unrelated_ones_kept() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "agy-title.db",
            "agy-title.db-wal",
            "agy-title-1-2.db",
            "keep.txt",
        ] {
            fs::write(dir.path().join(name), b"x").unwrap();
        }
        remove_leftover_scratch(dir.path());
        let left: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["keep.txt"]);
    }

    #[test]
    fn a_wal_database_is_read_without_side_files_next_to_it() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        summaries_db(tmp.path(), &[(MINE, "From wal db")]);
        let c = Connection::open(db_path(tmp.path())).unwrap();
        let mode: String = c
            .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        drop(c);
        let dir = tmp.path().join(".gemini/antigravity-cli");
        for suffix in ["-wal", "-shm"] {
            let _ = fs::remove_file(dir.join(format!("{TITLE_DB}{suffix}")));
        }
        assert_eq!(
            title_in(tmp.path(), MINE, scratch.path()).as_deref(),
            Some("From wal db")
        );
        assert!(!dir.join(format!("{TITLE_DB}-shm")).exists());
        assert!(!dir.join(format!("{TITLE_DB}-wal")).exists());
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_live_wal_is_read_and_leaves_the_agy_directory_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        summaries_db(tmp.path(), &[(MINE, "Before")]);
        let writer = Connection::open(db_path(tmp.path())).unwrap();
        let _: String = writer
            .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
            .unwrap();
        writer
            .execute_batch("PRAGMA wal_autocheckpoint = 0;")
            .unwrap();
        writer
            .execute("UPDATE conversation_summaries SET title = 'Live title'", [])
            .unwrap();
        let dir = tmp.path().join(".gemini/antigravity-cli");
        assert!(
            dir.join(format!("{TITLE_DB}-wal"))
                .metadata()
                .unwrap()
                .len()
                > 0
        );
        let listing = || {
            let mut names: Vec<_> = fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let path = make_transcript(tmp.path(), MINE);
        let before = listing();
        assert_eq!(
            read_title(&path, scratch.path()).as_deref(),
            Some("Live title")
        );
        assert_eq!(listing(), before);
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);
        drop(writer);
    }

    #[test]
    fn an_unchanged_database_is_not_copied_again() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        summaries_db(tmp.path(), &[(MINE, "Cached")]);
        assert_eq!(
            title_in(tmp.path(), MINE, scratch.path()).as_deref(),
            Some("Cached")
        );
        let gone = scratch.path().join("missing");
        assert_eq!(title_in(tmp.path(), MINE, &gone).as_deref(), Some("Cached"));
    }

    #[test]
    fn replays_a_real_shaped_turn_through_the_presence_lock_to_the_final_reply() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(&tmp.path().join("run"));
        chat.set_activity_consent(true);
        let id = "99999999-9999-9999-9999-999999999999";
        let log = make_transcript(tmp.path(), id);
        let presence = tmp.path().join(".gemini/antigravity-cli/presence");
        fs::create_dir_all(&presence).unwrap();
        let lock = File::create(presence.join(format!("{id}.lock"))).unwrap();
        let mut s = agy_session(SID, "working", true);
        s.child_pid = std::process::id();
        let home = tmp.path().to_path_buf();
        let resolve = |s: &SessionInfo| resolve_transcript(s, Some(&home));
        let list = [s];

        assert_eq!(resolve(&list[0]).as_deref(), Some(log.as_path()));
        capture_with(&chat, &list, true, &resolve);

        let step = |i: u32, source: &str, kind: &str, status: &str, extra: Value| {
            let mut v = json!({
                "step_index": i,
                "source": source,
                "type": kind,
                "status": status,
                "created_at": "2026-12-01T00:00:01Z"
            });
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            jline(v)
        };
        let planner = json!({
            "model": "gemini-4-neon-medium",
            "input_tokens": 10,
            "output_tokens": 5,
            "cache_read_tokens": 90,
            "thinking": "t"
        });
        let with = |extra: Value| {
            let mut v = planner.clone();
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        for line in [
            step(
                0,
                "USER_EXPLICIT",
                "USER_INPUT",
                "DONE",
                json!({"content": "<USER_REQUEST>\nowner question\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nmeta\n</ADDITIONAL_METADATA>"}),
            ),
            step(
                1,
                "SYSTEM",
                "SYSTEM_MESSAGE",
                "DONE",
                json!({"content": "sys"}),
            ),
            step(
                2,
                "MODEL",
                "PLANNER_RESPONSE",
                "DONE",
                with(
                    json!({"tool_calls": [{"name": "run_command", "args": {"CommandLine": "ls"}}]}),
                ),
            ),
            step(3, "MODEL", "GENERIC", "DONE", json!({"content": "out"})),
            step(
                4,
                "MODEL",
                "PLANNER_RESPONSE",
                "DONE",
                with(json!({"content": "Here is the answer."})),
            ),
            step(5, "SYSTEM", "CHECKPOINT", "DONE", json!({"content": "cp"})),
        ] {
            append(&log, &line);
        }
        capture_with(&chat, &list, true, &resolve);

        assert_eq!(manager_bodies(&chat), ["Here is the answer."]);
        drop(lock);
    }
}
