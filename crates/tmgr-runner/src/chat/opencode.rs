//! Read OpenCode's local SQLite transcript read-only for session and Manager chat.
//! Binds by explicit OpenCode session id, a unique timestamp-correlated owner message,
//! or a unique unclaimed active root conversation in the same directory when no live
//! sibling shares it; exposes masked one-line tool summaries (never tool output).
use super::{lock, tail, Chat};
use crate::attach::redact;
use crate::attach::status::event_label;
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tmgr_ipc::api::{SessionInfo, StateKind};
use tmgr_ipc::chat::{
    ActivityState, AuthorKind, ChatActivity, ChatMessage, RoomRef, SessionMeta, ToolCall,
};
use tmgr_session::tail::Turn;

const OWNER_MATCH_BEFORE_MS: u64 = 5_000;
const OWNER_MATCH_AFTER_MS: u64 = 60_000;
const SESSION_CREATED_SLACK_MS: u64 = 2_000;
const PAGE_LIMIT: i64 = 100;
const MAX_TOOL_NAME: usize = 48;
const MAX_EXIT_RETRIES: u8 = 5;
const STUCK_AFTER_MS: u64 = 30_000;

#[derive(Clone)]
pub(super) struct OpenTail {
    id: String,
    room: RoomRef,
    ts: i64,
    after: String,
    sent: Option<ChatActivity>,
    drained_exit: bool,
    exit_attempts: u8,
    owner_seen: u64,
}

type Cursor = (i64, String);

const LEGACY_CURSOR: i64 = -1;

#[derive(Serialize, Deserialize)]
struct Saved {
    id: String,
    #[serde(default)]
    seq: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ts: Option<i64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    after: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    done: bool,
}

enum LoadState {
    Missing,
    Loaded(Box<OpenTail>),
    Done,
    Corrupt,
}

pub(super) fn is_opencode(s: &SessionInfo) -> bool {
    match s.profile.as_deref() {
        Some("opencode") => true,
        Some(_) => false,
        None => {
            s.argv
                .first()
                .and_then(|a| Path::new(a).file_name()?.to_str())
                == Some("opencode")
        }
    }
}

fn valid_id(id: &str) -> bool {
    crate::resume::valid_opencode_id(id)
}

fn valid_session_key(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= 96
        && session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn db_home(s: &SessionInfo) -> Option<PathBuf> {
    if s.no_sandbox {
        std::env::var_os("HOME").map(PathBuf::from)
    } else {
        tmgr_ipc::dirs::homes_dir().ok().map(|d| d.join(&s.id))
    }
}

fn open_under(home: &Path) -> Option<Connection> {
    let mut cur = home.to_path_buf();
    for seg in [".local", "share", "opencode", "opencode.db"] {
        cur.push(seg);
        let meta = fs::symlink_metadata(&cur).ok()?;
        if meta.file_type().is_symlink() {
            return None;
        }
        if seg == "opencode.db" && !meta.is_file() {
            return None;
        }
    }
    open_readonly(&cur)
}

fn open_readonly(path: &Path) -> Option<Connection> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let parent = fs::canonicalize(path.parent()?).ok()?;
    let target = parent.join(path.file_name()?);
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let conn = Connection::open_with_flags(&target, flags).ok()?;
    conn.busy_timeout(Duration::from_millis(100)).ok()?;
    conn.execute_batch("PRAGMA query_only = ON;").ok()?;
    Some(conn)
}

fn saved_path(dir: &Path, session: &str) -> Option<PathBuf> {
    if !valid_session_key(session) {
        return None;
    }
    let meta = fs::symlink_metadata(dir).ok()?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return None;
    }
    Some(dir.join(format!("opencode-tail-{session}.json")))
}

fn load(dir: &Path, session: &str, room: &RoomRef) -> LoadState {
    let Some(path) = saved_path(dir, session) else {
        return LoadState::Corrupt;
    };
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return LoadState::Missing,
        Err(_) => return LoadState::Corrupt,
    };
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() {
        return LoadState::Corrupt;
    }
    let Ok(saved) = serde_json::from_slice::<Saved>(&buf) else {
        return LoadState::Corrupt;
    };
    if !valid_id(&saved.id) || saved.seq < 0 || saved.ts.is_some_and(|ts| ts < 0) {
        return LoadState::Corrupt;
    }
    if saved.done {
        return LoadState::Done;
    }
    LoadState::Loaded(Box::new(OpenTail {
        id: saved.id,
        room: room.clone(),
        ts: saved.ts.unwrap_or(LEGACY_CURSOR),
        after: saved.after,
        sent: None,
        drained_exit: false,
        exit_attempts: 0,
        owner_seen: 0,
    }))
}

fn save(dir: &Path, session: &str, t: &OpenTail) {
    save_state(dir, session, t, false);
}

fn save_state(dir: &Path, session: &str, t: &OpenTail, done: bool) {
    let Some(path) = saved_path(dir, session) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        let bytes = serde_json::to_vec(&Saved {
            id: t.id.clone(),
            seq: 0,
            ts: (t.ts >= 0).then_some(t.ts),
            after: t.after.clone(),
            done,
        })
        .map_err(std::io::Error::other)?;
        file.write_all(&bytes)?;
        fs::rename(tmp, path)
    })();
    if let Err(e) = result {
        crate::daemon::log(&format!(
            "chat: OpenCode tail state of {session} not saved: {e}"
        ));
    }
}

fn exists(conn: &Connection, id: &str, cwd: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM session WHERE id=?1 AND directory=?2",
        params![id, cwd],
        |r| r.get::<_, i64>(0),
    )
    .is_ok_and(|n| n == 1)
}

fn initial_cursor(conn: &Connection, id: &str, since_ms: u64) -> Cursor {
    conn.query_row(
        "SELECT time_created, id FROM message WHERE session_id=?1 AND time_created < ?2 \
         ORDER BY time_created DESC, id DESC LIMIT 1",
        params![id, since_ms as i64],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    )
    .unwrap_or((0, String::new()))
}

fn end_cursor(conn: &Connection, id: &str) -> Cursor {
    conn.query_row(
        "SELECT time_created, id FROM message WHERE session_id=?1 \
         ORDER BY time_created DESC, id DESC LIMIT 1",
        params![id],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    )
    .unwrap_or((0, String::new()))
}

struct UserRow {
    session: String,
    message: String,
    created: i64,
    norm: String,
    session_created: i64,
}

fn user_rows(
    conn: &Connection,
    s: &SessionInfo,
    since_ms: u64,
    window: (u64, u64),
    claimed: &HashSet<String>,
) -> Option<Vec<UserRow>> {
    let mut stmt = conn
        .prepare(
            "SELECT v.id, m.id, m.time_created, v.time_created FROM session v \
             JOIN message m ON m.session_id=v.id \
             WHERE v.directory=?1 AND v.parent_id IS NULL \
               AND (v.time_updated>=?2 OR v.time_created>=?2) \
               AND m.time_created BETWEEN ?3 AND ?4 AND json_extract(m.data, '$.role')='user' \
             ORDER BY m.time_created ASC, m.id ASC",
        )
        .ok()?;
    let rows = stmt
        .query_map(
            params![
                s.cwd,
                since_ms as i64,
                window.0.max(since_ms) as i64,
                window.1 as i64
            ],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .ok()?
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let mut candidates = Vec::new();
    for (session, message, created, session_created) in rows {
        if !valid_id(&session) || claimed.contains(&session) || u64::try_from(created).is_err() {
            continue;
        }
        let norm = super::normalize(&text(conn, &message));
        if !norm.is_empty() {
            candidates.push(UserRow {
                session,
                message,
                created,
                norm,
                session_created,
            });
        }
    }
    Some(candidates)
}

fn matching<'a>(
    candidates: &'a [UserRow],
    owner_norm: &str,
    owner_ts: u64,
) -> HashMap<&'a str, Cursor> {
    let mut matches: HashMap<&str, Cursor> = HashMap::new();
    for row in candidates {
        let msg_ts = row.created as u64;
        if row.norm == owner_norm
            && msg_ts >= owner_ts.saturating_sub(OWNER_MATCH_BEFORE_MS)
            && msg_ts <= owner_ts.saturating_add(OWNER_MATCH_AFTER_MS)
        {
            matches
                .entry(&row.session)
                .or_insert((row.created, row.message.clone()));
        }
    }
    matches
}

fn owners_in(history: &[ChatMessage], since_ms: u64) -> Vec<(String, u64)> {
    history
        .iter()
        .filter(|m| m.author.kind == AuthorKind::Owner && m.ts_ms >= since_ms)
        .filter_map(|m| {
            let norm = super::normalize(&m.body_md);
            (!norm.is_empty()).then_some((norm, m.ts_ms))
        })
        .collect()
}

fn room_history(chat: &Chat, room: &RoomRef) -> Vec<ChatMessage> {
    chat.history(room, None, Some(200)).unwrap_or_default()
}

fn owner_messages(chat: &Chat, room: &RoomRef, since_ms: u64) -> Vec<(String, u64)> {
    owners_in(&room_history(chat, room), since_ms)
}

fn session_created(conn: &Connection, id: &str) -> Option<i64> {
    conn.query_row(
        "SELECT time_created FROM session WHERE id=?1",
        params![id],
        |r| r.get::<_, i64>(0),
    )
    .ok()
}

fn claimed_by_others(
    sessions: &[SessionInfo],
    tails: &HashMap<String, OpenTail>,
    me: &str,
) -> HashSet<String> {
    let sessions_claim = sessions
        .iter()
        .filter(|o| o.id != me)
        .filter_map(|o| o.agent_session_id.clone());
    let tails_claim = tails
        .iter()
        .filter(|(id, ..)| id.as_str() != me)
        .map(|(_, t)| t.id.clone());
    sessions_claim.chain(tails_claim).collect()
}

fn settled_owner_ts(owners: &[(String, u64)], now: u64) -> u64 {
    owners
        .iter()
        .map(|(_, ts)| *ts)
        .filter(|ts| ts.saturating_add(OWNER_MATCH_AFTER_MS) < now)
        .max()
        .unwrap_or(0)
}

fn owner_window(owners: &[(String, u64)]) -> (u64, u64) {
    let lo = owners.iter().map(|(_, ts)| *ts).min().unwrap_or(0);
    let hi = owners.iter().map(|(_, ts)| *ts).max().unwrap_or(0);
    (
        lo.saturating_sub(OWNER_MATCH_BEFORE_MS),
        hi.saturating_add(OWNER_MATCH_AFTER_MS),
    )
}

fn live_siblings<'a>(sessions: &'a [SessionInfo], s: &SessionInfo) -> Vec<&'a SessionInfo> {
    sessions
        .iter()
        .filter(|o| {
            o.id != s.id
                && is_opencode(o)
                && o.no_sandbox
                && s.no_sandbox
                && o.cwd == s.cwd
                && o.state.kind != StateKind::Exited
        })
        .collect()
}

fn sibling_owner_messages(chat: &Chat, siblings: &[&SessionInfo]) -> Vec<(String, u64)> {
    siblings
        .iter()
        .flat_map(|o| {
            let since = o.created_ms.saturating_sub(SESSION_CREATED_SLACK_MS);
            owner_messages(chat, &tail::room_of(chat, o), since)
        })
        .collect()
}

fn follow(
    conn: &Connection,
    s: &SessionInfo,
    t: &mut OpenTail,
    dir: &Path,
    owners: &[(String, u64)],
    claimed: &HashSet<String>,
    sibling_owners: &dyn Fn() -> Vec<(String, u64)>,
) -> bool {
    let Some((norm, ts)) = owners
        .iter()
        .filter(|(_, ts)| *ts > t.owner_seen)
        .max_by_key(|(_, ts)| *ts)
    else {
        return false;
    };
    let expired = super::now_ms() > ts.saturating_add(OWNER_MATCH_AFTER_MS);
    let since_ms = s.created_ms.saturating_sub(SESSION_CREATED_SLACK_MS);
    let window = owner_window(std::slice::from_ref(&(norm.clone(), *ts)));
    let Some(rows) = user_rows(conn, s, since_ms, window, claimed) else {
        return false;
    };
    let matches = matching(&rows, norm, *ts);
    if matches.is_empty() {
        if expired {
            t.owner_seen = *ts;
        }
        return false;
    }
    let prev_seen = t.owner_seen;
    t.owner_seen = *ts;
    if matches.contains_key(t.id.as_str()) || matches.len() != 1 {
        return false;
    }
    let Some((id, (created, after))) = matches.into_iter().next() else {
        return false;
    };
    let newer = rows
        .iter()
        .find(|r| r.session == id)
        .zip(session_created(conn, &t.id))
        .is_some_and(|(r, current)| {
            r.session_created > current
                && r.session_created >= ts.saturating_sub(OWNER_MATCH_BEFORE_MS) as i64
        });
    let covered = |(other, at): &(String, u64)| {
        other == norm
            && at.saturating_sub(OWNER_MATCH_BEFORE_MS) <= *ts
            && *ts <= at.saturating_add(OWNER_MATCH_AFTER_MS)
    };
    if !newer {
        return false;
    }
    if sibling_owners().iter().any(covered) {
        if expired {
            t.owner_seen = *ts;
        } else {
            t.owner_seen = prev_seen;
        }
        return false;
    }
    t.id = id.to_owned();
    (t.ts, t.after) = (created, after);
    save(dir, &s.id, t);
    true
}

fn sole_active_session(
    conn: &Connection,
    s: &SessionInfo,
    since_ms: u64,
    claimed: &HashSet<String>,
) -> Option<String> {
    let mut stmt = conn
        .prepare(
            "SELECT v.id FROM session v \
             WHERE v.directory=?1 AND v.parent_id IS NULL \
               AND (v.time_updated>=?2 OR v.time_created>=?2) \
               AND EXISTS (SELECT 1 FROM message m WHERE m.session_id=v.id AND m.time_created>=?2)",
        )
        .ok()?;
    let rows = stmt
        .query_map(params![s.cwd, since_ms as i64], |r| r.get::<_, String>(0))
        .ok()?;
    let mut found: Option<String> = None;
    for id in rows {
        let id = id.ok()?;
        if !valid_id(&id) || claimed.contains(&id) {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some(id);
    }
    found
}

fn resolve(
    conn: &Connection,
    chat: &Chat,
    s: &SessionInfo,
    claimed: &HashSet<String>,
    allow_auto_bind: bool,
) -> Option<(String, Cursor, Option<u64>)> {
    let since_ms = s.created_ms.saturating_sub(SESSION_CREATED_SLACK_MS);
    if let Some(id) = s
        .agent_session_id
        .as_deref()
        .filter(|id| valid_id(id) && exists(conn, id, &s.cwd))
    {
        return Some((id.to_owned(), initial_cursor(conn, id, since_ms), None));
    }
    if !s.no_sandbox {
        if let Some((id, _)) =
            sole_new_session(conn, s).filter(|(id, _)| valid_id(id) && !claimed.contains(id))
        {
            let cursor = initial_cursor(conn, &id, since_ms);
            return Some((id, cursor, None));
        }
    }
    let room = tail::room_of(chat, s);
    let owners = owner_messages(chat, &room, since_ms);
    if !owners.is_empty() {
        let candidates = user_rows(conn, s, since_ms, owner_window(&owners), claimed)?;
        for (owner_norm, owner_ts) in owners.iter().rev() {
            let matches = matching(&candidates, owner_norm, *owner_ts);
            match matches.len() {
                0 => {}
                1 => {
                    return matches
                        .into_iter()
                        .next()
                        .map(|(id, c)| (id.to_owned(), c, Some(*owner_ts)))
                }
                _ => return None,
            }
        }
    }
    if s.agent_session_id.is_none() && allow_auto_bind {
        if let Some(id) = sole_active_session(conn, s, since_ms, claimed) {
            let cursor = initial_cursor(conn, &id, since_ms);
            return Some((id, cursor, None));
        }
    }
    None
}

pub(crate) fn load_session_for_switch(
    s: &SessionInfo,
    chat_dir: &Path,
    chat: &Chat,
) -> Option<tmgr_session::Session> {
    let home = db_home(s)?;
    let conn = open_under(&home)?;
    let room = tail::room_of(chat, s);
    let oc_id = match load(chat_dir, &s.id, &room) {
        LoadState::Loaded(t) => Some(t.id),
        _ => resolve(&conn, chat, s, &HashSet::new(), false).map(|(id, ..)| id),
    }
    .or_else(|| {
        if s.no_sandbox {
            return None;
        }
        let mut stmt = conn
            .prepare("SELECT id FROM session ORDER BY time_created DESC LIMIT 2")
            .ok()?;
        let ids: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .ok()?
            .flatten()
            .filter(|id| valid_id(id))
            .collect();
        (ids.len() == 1).then(|| ids.into_iter().next().unwrap())
    })?;
    load_session_from_conn(&conn, &oc_id, &s.cwd)
}

pub(crate) fn load_session_from_conn(
    conn: &Connection,
    oc_id: &str,
    cwd: &str,
) -> Option<tmgr_session::Session> {
    let mut stmt = conn
        .prepare(
            "SELECT id, json_extract(data, '$.role') FROM message WHERE session_id=?1 ORDER BY time_created DESC, id DESC LIMIT 500",
        )
        .ok()?;
    let mut messages: Vec<(String, Option<String>)> = stmt
        .query_map([oc_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .ok()?
        .flatten()
        .collect();
    messages.reverse();
    if messages.is_empty() {
        return None;
    }
    let mut turns: Vec<tmgr_session::Turn> = Vec::new();
    for (msg_id, kind) in messages {
        let kind = kind.as_deref().unwrap_or("");
        if kind == "user" {
            let body = text(conn, &msg_id);
            let trimmed = body.trim();
            if !trimmed.is_empty() {
                let n = turns.len() + 1;
                turns.push(tmgr_session::Turn {
                    n,
                    user: trimmed.to_string(),
                    items: Vec::new(),
                });
            }
        } else if kind == "assistant" {
            if turns.is_empty() {
                turns.push(tmgr_session::Turn {
                    n: 1,
                    user: String::new(),
                    items: Vec::new(),
                });
            }
            let current = turns.last_mut().expect("turn exists");
            if let Ok(mut pstmt) = conn.prepare(
                "SELECT json_extract(data, '$.type'), data FROM part WHERE message_id=?1 ORDER BY id ASC LIMIT 200",
            ) {
                if let Ok(parts) = pstmt.query_map([&msg_id], |r| {
                    Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
                }) {
                    for (ptype, raw) in parts.flatten() {
                        let ptype = ptype.unwrap_or_default();
                        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                            continue;
                        };
                        if ptype == "text" {
                            if let Some(t) = v.get("text").and_then(Value::as_str) {
                                let trimmed = t.trim();
                                if !trimmed.is_empty() {
                                    current.items.push(tmgr_session::Item::Text(trimmed.to_string()));
                                }
                            }
                        } else if ptype == "tool" {
                            let Some(name) = v.get("tool").and_then(Value::as_str).and_then(tool_name)
                            else {
                                continue;
                            };
                            let status = v
                                .pointer("/state/status")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let input = v.pointer("/state/input").unwrap_or(&Value::Null);
                            let path = ["filePath", "file_path", "path"]
                                .iter()
                                .find_map(|k| input.get(*k).and_then(Value::as_str))
                                .map(str::to_string);
                            let command = ["command", "cmd"]
                                .iter()
                                .find_map(|k| input.get(*k).and_then(Value::as_str))
                                .map(str::to_string);
                            let summary = command
                                .clone()
                                .or_else(|| path.clone())
                                .unwrap_or_else(|| name.clone());
                            let mut call = tmgr_session::ToolCall {
                                name: name.clone(),
                                summary,
                                command,
                                output: (!matches!(status, "pending" | "running"))
                                    .then(|| status.to_string()),
                                failed: status == "error",
                                ..tmgr_session::ToolCall::default()
                            };
                            if let Some(p) = path {
                                match name.to_ascii_lowercase().as_str() {
                                    "read" => call.read.push(p),
                                    "edit" | "write" | "patch" | "multiedit" => call.edited.push(p),
                                    _ => {}
                                }
                            }
                            current.items.push(tmgr_session::Item::Tool(call));
                        }
                    }
                }
            }
        }
    }
    if turns.is_empty() {
        return None;
    }
    Some(tmgr_session::Session {
        agent: tmgr_session::Agent::OpenCode,
        id: oc_id.to_string(),
        cwd: (!cwd.is_empty()).then(|| cwd.to_string()),
        branch: None,
        plan: None,
        skipped: 0,
        turns,
        todos: Vec::new(),
    })
}

fn tool_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    (!name.is_empty()
        && name.len() <= MAX_TOOL_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':')))
    .then(|| name.to_owned())
}

fn parse_tool_calls(raw_rows: Vec<String>, force_idle: bool) -> Vec<(ToolCall, String)> {
    let mut calls = Vec::new();
    for raw in raw_rows {
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(name) = v.get("tool").and_then(Value::as_str).and_then(tool_name) else {
            continue;
        };
        let status = v
            .pointer("/state/status")
            .and_then(Value::as_str)
            .unwrap_or("");
        let input = v.pointer("/state/input").unwrap_or(&Value::Null);
        let mut call = redact::tool_call(&name, input);
        call.running = !force_idle && matches!(status, "pending" | "running");
        call.error = status == "error";
        let label = redact::summary(&event_label(&name, input));
        calls.push((call, label));
    }
    calls.reverse();
    for (n, (call, _)) in calls.iter_mut().enumerate() {
        call.n = (n + 1) as u32;
    }
    calls
}

fn turn_tools(
    conn: &Connection,
    id: &str,
    up_to: Option<&Cursor>,
    force_idle: bool,
) -> Vec<(ToolCall, String)> {
    let mut raw_rows = Vec::new();
    let prev_user: Cursor = conn
        .query_row(
            "SELECT time_created, id FROM message WHERE session_id=?1 AND json_extract(data, '$.role')='user' \
             AND (?2 IS NULL OR (time_created, id) < (?2, ?3)) \
             ORDER BY time_created DESC, id DESC LIMIT 1",
            params![id, up_to.map(|c| c.0), up_to.map(|c| c.1.as_str())],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .unwrap_or((LEGACY_CURSOR, String::new()));
    let upper = up_to.map_or((i64::MAX, String::new()), Clone::clone);
    if let Ok(mut stmt) = conn.prepare(
        "SELECT p.data FROM part p \
         JOIN message m ON m.id = p.message_id AND m.session_id = p.session_id \
         WHERE p.session_id=?1 AND json_extract(p.data, '$.type')='tool' \
           AND (m.time_created, m.id) > (?2, ?3) AND (m.time_created, m.id) <= (?4, ?5) \
         ORDER BY m.time_created DESC, m.id DESC, p.id DESC LIMIT 20",
    ) {
        if let Ok(rows) = stmt.query_map(
            params![id, prev_user.0, prev_user.1, upper.0, upper.1],
            |r| r.get::<_, String>(0),
        ) {
            raw_rows.extend(rows.flatten());
        }
    }
    parse_tool_calls(raw_rows, force_idle)
}

fn activity(conn: &Connection, id: &str, s: &SessionInfo, room: &RoomRef) -> ChatActivity {
    let working = s.state.kind == StateKind::Working;
    let (calls, used): (Vec<_>, Vec<_>) = turn_tools(conn, id, None, !working).into_iter().unzip();
    let current = if working {
        calls
            .iter()
            .rposition(|c| c.running)
            .map(|i| used[i].clone())
    } else {
        None
    };
    ChatActivity {
        v: 1,
        room: room.clone(),
        state: if working {
            ActivityState::Working
        } else {
            ActivityState::Idle
        },
        current,
        used,
        calls,
    }
}

fn text(conn: &Connection, message_id: &str) -> String {
    let Ok(mut stmt) = conn.prepare(
        "SELECT data FROM part WHERE message_id=?1 AND json_extract(data, '$.type')='text' \
         AND coalesce(json_extract(data, '$.synthetic'), 0) = 0 \
         AND coalesce(json_extract(data, '$.ignored'), 0) = 0 ORDER BY id",
    ) else {
        return String::new();
    };
    let Ok(rows) = stmt.query_map([message_id], |r| r.get::<_, String>(0)) else {
        return String::new();
    };
    rows.flatten()
        .filter_map(|raw| {
            serde_json::from_str::<Value>(&raw)
                .ok()
                .and_then(|v| v.get("text").and_then(Value::as_str).map(str::to_owned))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn poll(
    conn: &Connection,
    chat: &Chat,
    s: &SessionInfo,
    t: &mut OpenTail,
    dir: &Path,
    hist: &[ChatMessage],
) -> bool {
    let exited = s.state.kind == StateKind::Exited;
    let room = tail::room_of(chat, s);
    t.room = room.clone();
    let mut known: HashSet<(u64, String)> = hist
        .iter()
        .filter(|m| m.author.kind == AuthorKind::Session)
        .map(|m| (m.ts_ms, super::normalize(&m.body_md)))
        .collect();

    let mut caught_up = true;
    let mut posted_finished = false;
    loop {
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, json_extract(data, '$.role'), data, time_created FROM message \
             WHERE session_id=?1 AND (time_created, id) > (?2, ?3) \
             ORDER BY time_created, id LIMIT ?4",
        ) else {
            caught_up = false;
            break;
        };
        let Ok(mapped) = stmt.query_map(params![t.id, t.ts, t.after, PAGE_LIMIT], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        }) else {
            caught_up = false;
            break;
        };
        let Ok(page) = mapped.collect::<Result<Vec<_>, _>>() else {
            caught_up = false;
            break;
        };
        let page_len = page.len() as i64;
        let mut stopped = false;
        for (message_id, kind, raw, created) in page {
            let kind = kind.as_deref().unwrap_or("");
            if kind == "user" {
                let body = text(conn, &message_id);
                if !body.trim().is_empty() {
                    chat.record_question_user(&s.id, "opencode", &body);
                    if !post_user_turn(chat, &room, s, hist, &mut known, &body, created) {
                        caught_up = false;
                        stopped = true;
                        break;
                    }
                }
            } else if kind == "assistant" {
                let Ok(data) = serde_json::from_str::<Value>(&raw) else {
                    caught_up = false;
                    stopped = true;
                    break;
                };
                let finish = match data.get("finish").and_then(Value::as_str) {
                    Some(f) => f,
                    None if data.pointer("/time/completed").is_some() => "error",
                    None if exited || newer_assistant(conn, &t.id, created, &message_id) => "error",
                    None => {
                        caught_up = false;
                        stopped = true;
                        break;
                    }
                };
                let body = text(conn, &message_id);
                if !body.trim().is_empty() {
                    let norm = super::normalize(&body);
                    let ts_ms = u64::try_from(created).ok();
                    let already_posted =
                        ts_ms.is_some_and(|ms| known.contains(&(ms, norm.clone())));
                    if !already_posted {
                        let pre_activity = if finish != "tool-calls" {
                            let (calls, used): (Vec<_>, Vec<_>) =
                                turn_tools(conn, &t.id, Some(&(created, message_id.clone())), true)
                                    .into_iter()
                                    .unzip();
                            if calls.is_empty() {
                                None
                            } else {
                                let finished_event = ChatActivity {
                                    v: 1,
                                    room: room.clone(),
                                    state: ActivityState::Idle,
                                    current: None,
                                    used,
                                    calls,
                                };
                                chat.publish_activity(&finished_event)
                                    .map(|(epoch, act_seq)| {
                                        t.sent = Some(finished_event.clone());
                                        posted_finished = true;
                                        (epoch, act_seq, finished_event)
                                    })
                            }
                        } else {
                            None
                        };
                        let ts = chrono::DateTime::from_timestamp_millis(created)
                            .map(|dt| dt.to_rfc3339());
                        let q_text = body.clone();
                        let turn = Turn {
                            user: false,
                            text: body,
                            ts,
                            end: created.max(0) as u64,
                        };
                        let meta = SessionMeta {
                            agent: s.profile.clone().or_else(|| Some("opencode".into())),
                            ..SessionMeta::default()
                        };
                        if tail::post_with_activity(chat, &room, s, &meta, turn, pre_activity)
                            .is_err()
                        {
                            caught_up = false;
                            stopped = true;
                            break;
                        }
                        let now_s = super::now_ms() / 1000;
                        let asked_s = ts_ms.map_or(now_s, |ms| ms / 1000);
                        let q_turn = crate::questions::TurnInput {
                            user: chat.last_question_user(&s.id),
                            text: q_text,
                            asked: Vec::new(),
                            turn: created.max(0) as u64,
                            asked_s,
                        };
                        if let Err(e) = chat.record_question_batch(&s.id, &[q_turn], None, now_s) {
                            crate::daemon::log(&format!(
                                "questions: failed to record opencode turn for {}: {e}",
                                s.id
                            ));
                            if e.kind() != std::io::ErrorKind::PermissionDenied {
                                caught_up = false;
                                stopped = true;
                                break;
                            }
                        }
                        if let Some(ms) = ts_ms {
                            known.insert((ms, norm));
                        }
                    }
                }
            }
            t.ts = created;
            t.after = message_id;
            save(dir, &s.id, t);
        }
        if stopped || page_len < PAGE_LIMIT {
            break;
        }
    }

    if s.state.kind != StateKind::Exited {
        let live = activity(conn, &t.id, s, &room);
        if (!posted_finished || live.current.is_some()) && t.sent.as_ref() != Some(&live) {
            chat.publish_activity(&live);
            t.sent = Some(live);
        }
    }
    chat.mention_pass(&room, caught_up);
    caught_up
}

fn post_user_turn(
    chat: &Chat,
    room: &RoomRef,
    s: &SessionInfo,
    hist: &[ChatMessage],
    known: &mut HashSet<(u64, String)>,
    body: &str,
    created: i64,
) -> bool {
    let norm = super::normalize(body);
    let Ok(ts_ms) = u64::try_from(created) else {
        return true;
    };
    if known.contains(&(ts_ms, norm.clone())) {
        return true;
    }
    let from_owner = hist.iter().any(|m| {
        m.author.kind == AuthorKind::Owner
            && super::normalize(&m.body_md) == norm
            && ts_ms >= m.ts_ms.saturating_sub(OWNER_MATCH_BEFORE_MS)
            && ts_ms <= m.ts_ms.saturating_add(OWNER_MATCH_AFTER_MS)
    });
    if from_owner {
        chat.take_sent(&s.id, body);
        return true;
    }
    let turn = Turn {
        user: true,
        text: body.to_owned(),
        ts: chrono::DateTime::from_timestamp_millis(created).map(|dt| dt.to_rfc3339()),
        end: ts_ms,
    };
    let meta = SessionMeta {
        agent: s.profile.clone().or_else(|| Some("opencode".into())),
        ..SessionMeta::default()
    };
    if tail::post(chat, room, s, &meta, turn).is_err() {
        return false;
    }
    known.insert((ts_ms, norm));
    true
}

fn newer_assistant(conn: &Connection, session: &str, created: i64, id: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM message WHERE session_id=?1 AND json_extract(data, '$.role')='assistant' \
         AND (time_created, id) > (?2, ?3)",
        params![session, created, id],
        |r| r.get::<_, i64>(0),
    )
    .is_ok_and(|n| n > 0)
}

fn retire_if_sent(chat: &Chat, t: &OpenTail) {
    if t.sent
        .as_ref()
        .is_some_and(|prev| prev != &super::activity::blank_idle(&t.room))
    {
        chat.retire_activity(&t.room);
    }
}

pub(super) fn conversation_ids(
    chat: &Chat,
    sessions: &[SessionInfo],
    allowed: bool,
) -> Vec<(String, String)> {
    conversation_ids_with(chat, sessions, allowed, &|s| {
        db_home(s).and_then(|home| open_under(&home))
    })
}

fn conversation_ids_with(
    chat: &Chat,
    sessions: &[SessionInfo],
    allowed: bool,
    open_db: &dyn Fn(&SessionInfo) -> Option<Connection>,
) -> Vec<(String, String)> {
    if !allowed {
        return Vec::new();
    }
    let claimed: Vec<&str> = sessions
        .iter()
        .filter_map(|s| s.agent_session_id.as_deref())
        .collect();
    let unbound: Vec<&SessionInfo> = sessions
        .iter()
        .filter(|s| is_opencode(s) && s.no_sandbox && s.agent_session_id.is_none())
        .collect();
    let pending: Vec<&&SessionInfo> = unbound
        .iter()
        .filter(|s| s.state.kind != StateKind::Exited)
        .collect();
    let tails = lock(&chat.opencode_tails);
    let mut found = Vec::new();
    for s in &pending {
        let bound = tails.get(&s.id).map(|t| t.id.as_str());
        let id = match bound {
            Some(id) => Some(id.to_owned()),
            None if pending.iter().filter(|p| p.cwd == s.cwd).count() > 1 => None,
            None => open_db(s)
                .and_then(|conn| sole_new_session(&conn, s))
                .filter(|(_, at)| !exited_rival_overlaps(&unbound, s, *at))
                .map(|(id, _)| id),
        };
        if let Some(id) = id.filter(|id| valid_id(id) && !claimed.contains(&id.as_str())) {
            found.push((s.id.clone(), id));
        }
    }
    found
}

fn exited_rival_overlaps(unbound: &[&SessionInfo], s: &SessionInfo, at: u64) -> bool {
    unbound.iter().any(|o| {
        o.id != s.id
            && o.cwd == s.cwd
            && o.state.kind == StateKind::Exited
            && o.created_ms.saturating_sub(SESSION_CREATED_SLACK_MS) <= at
            && at <= o.state.since_ms.saturating_add(SESSION_CREATED_SLACK_MS)
    })
}

fn sole_new_session(conn: &Connection, s: &SessionInfo) -> Option<(String, u64)> {
    let since = s.created_ms.saturating_sub(SESSION_CREATED_SLACK_MS);
    let mut stmt = conn
        .prepare(
            "SELECT id, time_created FROM session WHERE directory=?1 AND parent_id IS NULL AND time_created>=?2 \
             ORDER BY time_created ASC LIMIT 2",
        )
        .ok()?;
    let ids = stmt
        .query_map(params![s.cwd, since as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
        })
        .ok()?
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    match ids.as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

fn stuck_reason(db_open: bool, rows: usize, matched: usize) -> Option<String> {
    match (db_open, rows, matched) {
        (false, ..) => Some("no opencode database".into()),
        (_, 0, _) => Some("no user rows in this folder".into()),
        (_, _, 0) => Some("no row matches the owner message text".into()),
        (_, _, 1) => None,
        (_, _, n) => Some(format!("{n} conversations match")),
    }
}

static REPORTED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn reported(session: &str) -> bool {
    lock(&REPORTED)
        .as_ref()
        .is_some_and(|set| set.contains(session))
}

fn first_report(session: &str) -> bool {
    lock(&REPORTED)
        .get_or_insert_with(HashSet::new)
        .insert(session.to_owned())
}

const REPORTED_CAP: usize = 64;

fn prune_reported(set: &mut HashSet<String>, sessions: &[SessionInfo], cap: usize) {
    if set.len() > cap {
        set.retain(|id| sessions.iter().any(|s| &s.id == id));
    }
}

fn forget_reported(sessions: &[SessionInfo]) {
    if let Some(set) = lock(&REPORTED).as_mut() {
        prune_reported(set, sessions, REPORTED_CAP);
    }
}

fn report_stuck(
    chat: &Chat,
    s: &SessionInfo,
    room: &RoomRef,
    conn: Option<&Connection>,
    claimed: &HashSet<String>,
) {
    report_stuck_to(chat, s, room, conn, claimed, &crate::daemon::log);
}

fn report_stuck_to(
    chat: &Chat,
    s: &SessionInfo,
    room: &RoomRef,
    conn: Option<&Connection>,
    claimed: &HashSet<String>,
    sink: &dyn Fn(&str),
) {
    if reported(&s.id) {
        return;
    }
    let since_ms = s.created_ms.saturating_sub(SESSION_CREATED_SLACK_MS);
    let owners = owner_messages(chat, room, since_ms);
    let now = super::now_ms();
    if !owners
        .iter()
        .any(|(_, ts)| ts.saturating_add(STUCK_AFTER_MS) < now)
    {
        return;
    }
    let rows = conn.and_then(|c| user_rows(c, s, since_ms, owner_window(&owners), claimed));
    let matched = rows
        .as_deref()
        .and_then(|rows| {
            owners
                .iter()
                .rev()
                .map(|(norm, ts)| matching(rows, norm, *ts).len())
                .find(|n| *n > 0)
        })
        .unwrap_or(0);
    let reason = stuck_reason(rows.is_some(), rows.as_ref().map_or(0, Vec::len), matched);
    if let Some(reason) = reason {
        if first_report(&s.id) {
            sink(&format!(
                "chat: OpenCode session {} has owner messages but no tail: {reason}",
                s.id
            ));
        }
    }
}

pub(super) fn capture(chat: &Chat, sessions: &[SessionInfo], allowed: bool) {
    capture_with(chat, sessions, allowed, &|s| {
        db_home(s).and_then(|home| open_under(&home))
    });
}

fn capture_with(
    chat: &Chat,
    sessions: &[SessionInfo],
    allowed: bool,
    open_db: &dyn Fn(&SessionInfo) -> Option<Connection>,
) {
    let Some(store) = chat.store.as_ref() else {
        return;
    };
    let mut tails = lock(&chat.opencode_tails);
    if !allowed {
        for (_, t) in tails.drain() {
            retire_if_sent(chat, &t);
        }
        return;
    }
    forget_reported(sessions);
    for s in sessions.iter().filter(|s| is_opencode(s)) {
        let exited = s.state.kind == StateKind::Exited;
        let room = tail::room_of(chat, s);
        if room.validate().is_err() {
            continue;
        }
        let claimed = claimed_by_others(sessions, &tails, &s.id);
        let siblings = live_siblings(sessions, s);
        let Some(conn) = open_db(s) else {
            if !exited && !tails.contains_key(&s.id) {
                report_stuck(chat, s, &room, None, &claimed);
            }
            if exited {
                if let Some(t) = tails.get_mut(&s.id) {
                    t.exit_attempts = t.exit_attempts.saturating_add(1);
                }
            }
            continue;
        };
        if !tails.contains_key(&s.id) {
            let loaded = match load(store.dir(), &s.id, &room) {
                LoadState::Loaded(t) if exists(&conn, &t.id, &s.cwd) => Some(*t),
                LoadState::Done => continue,
                LoadState::Corrupt => {
                    crate::daemon::log(&format!(
                        "chat: OpenCode tail state of {} is corrupt; skipping",
                        s.id
                    ));
                    continue;
                }
                LoadState::Missing | LoadState::Loaded(_) => None,
            };
            let Some(t) = loaded.or_else(|| {
                (!exited)
                    .then(|| resolve(&conn, chat, s, &claimed, siblings.is_empty()))
                    .flatten()
                    .map(|(id, (ts, after), matched)| OpenTail {
                        id,
                        room: room.clone(),
                        ts,
                        after,
                        sent: None,
                        drained_exit: false,
                        exit_attempts: 0,
                        owner_seen: matched.unwrap_or(0),
                    })
            }) else {
                if !exited {
                    report_stuck(chat, s, &room, Some(&conn), &claimed);
                }
                continue;
            };
            let mut t = t;
            if t.owner_seen == 0 {
                t.owner_seen = settled_owner_ts(
                    &owner_messages(
                        chat,
                        &room,
                        s.created_ms.saturating_sub(SESSION_CREATED_SLACK_MS),
                    ),
                    super::now_ms(),
                );
            }
            if t.ts == LEGACY_CURSOR {
                (t.ts, t.after) = end_cursor(&conn, &t.id);
            }
            save(store.dir(), &s.id, &t);
            tails.insert(s.id.clone(), t);
        }
        if let Some(t) = tails.get_mut(&s.id) {
            let hist = room_history(chat, &room);
            let mut caught_up = poll(&conn, chat, s, t, store.dir(), &hist);
            if !exited && caught_up {
                let since_ms = s.created_ms.saturating_sub(SESSION_CREATED_SLACK_MS);
                let owners = owners_in(&hist, since_ms);
                if follow(&conn, s, t, store.dir(), &owners, &claimed, &|| {
                    sibling_owner_messages(chat, &siblings)
                }) {
                    let hist = room_history(chat, &room);
                    caught_up = poll(&conn, chat, s, t, store.dir(), &hist);
                }
            }
            if exited {
                if caught_up {
                    t.drained_exit = true;
                } else {
                    t.exit_attempts = t.exit_attempts.saturating_add(1);
                }
            }
        }
    }
    let keep = |id: &str, t: &OpenTail| -> bool {
        sessions.iter().any(|s| {
            s.id == id
                && (s.state.kind != StateKind::Exited
                    || (!t.drained_exit && t.exit_attempts < MAX_EXIT_RETRIES))
        })
    };
    let retired: Vec<RoomRef> = tails
        .iter()
        .filter_map(|(id, t)| {
            if keep(id, t) {
                return None;
            }
            save_state(store.dir(), id, t, true);
            t.sent
                .as_ref()
                .is_some_and(|prev| prev != &super::activity::blank_idle(&t.room))
                .then(|| t.room.clone())
        })
        .collect();
    for room in retired {
        chat.retire_activity(&room);
    }
    tails.retain(|id, t| keep(id, t));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session(created: u64) -> SessionInfo {
        session_with("s_abcdefghij", created, "working")
    }

    fn session_with(id: &str, created: u64, kind: &str) -> SessionInfo {
        serde_json::from_value(json!({
            "id": id, "name": "OpenCode", "argv": ["opencode"],
            "cwd": "/work", "profile": "opencode", "created_ms": created,
            "state": {"kind": kind, "since_ms": created, "detail": null},
            "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2, "no_sandbox": true
        }))
        .unwrap()
    }

    const REAL_SCHEMA: &str = "CREATE TABLE session(id TEXT PRIMARY KEY, project_id TEXT NOT NULL DEFAULT 'p', parent_id TEXT, directory TEXT NOT NULL, agent TEXT, model TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE message(id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL);
         CREATE TABLE part(id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL);
         CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);";

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(REAL_SCHEMA).unwrap();
        c
    }

    fn file_db(path: &Path) -> Connection {
        let c = Connection::open(path).unwrap();
        c.execute_batch(REAL_SCHEMA).unwrap();
        c
    }

    const NEW: i64 = 5_000;

    fn ids_of(chat: &Chat, list: &[SessionInfo], path: &Path) -> Vec<(String, String)> {
        conversation_ids_with(chat, list, true, &|_| Connection::open(path).ok())
    }

    #[test]
    fn the_conversation_id_is_the_one_new_top_level_session_of_the_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let path = tmp.path().join("oc.db");
        let c = file_db(&path);
        let s = session(NEW as u64);
        let list = [s.clone()];
        assert!(ids_of(&chat, &list, &path).is_empty());
        add_session(&c, "ses_old", "/work", NEW - 3_000);
        add_session(&c, "ses_elsewhere", "/other", NEW + 1);
        assert!(ids_of(&chat, &list, &path).is_empty());
        add_session(&c, "ses_mine", "/work", NEW + 10);
        assert_eq!(
            ids_of(&chat, &list, &path),
            [("s_abcdefghij".to_string(), "ses_mine".to_string())]
        );
        c.execute(
            "INSERT INTO session(id, parent_id, directory, time_created) VALUES('ses_child', 'ses_mine', '/work', ?1)",
            params![NEW + 20],
        )
        .unwrap();
        assert_eq!(ids_of(&chat, &list, &path).len(), 1);
        add_session(&c, "ses_second", "/work", NEW + 30);
        assert!(ids_of(&chat, &list, &path).is_empty());
    }

    #[test]
    fn the_conversation_id_is_never_guessed_between_siblings_or_without_consent() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let path = tmp.path().join("oc.db");
        let c = file_db(&path);
        add_session(&c, "ses_mine", "/work", NEW + 10);
        let a = session_with("s_aaaaaaaaaa", NEW as u64, "working");
        let b = session_with("s_bbbbbbbbbb", NEW as u64 + 1, "working");
        assert!(ids_of(&chat, &[a.clone(), b.clone()], &path).is_empty());
        let mut gone = b.clone();
        gone.state.kind = StateKind::Exited;
        assert!(ids_of(&chat, &[a.clone(), gone], &path).is_empty());
        let mut earlier = b.clone();
        earlier.created_ms = 100;
        earlier.state.kind = StateKind::Exited;
        earlier.state.since_ms = 1_000;
        assert_eq!(
            ids_of(&chat, &[earlier, a.clone()], &path),
            [("s_aaaaaaaaaa".to_string(), "ses_mine".to_string())]
        );
        let mut claimed = b.clone();
        claimed.agent_session_id = Some("ses_mine".into());
        assert!(ids_of(&chat, &[a.clone(), claimed], &path).is_empty());
        assert!(
            conversation_ids_with(&chat, std::slice::from_ref(&a), false, &|_| {
                Connection::open(&path).ok()
            })
            .is_empty()
        );
        let mut sandboxed = a.clone();
        sandboxed.no_sandbox = false;
        assert!(ids_of(&chat, &[sandboxed], &path).is_empty());
        let mut recorded = a;
        recorded.agent_session_id = Some("ses_x".into());
        assert!(ids_of(&chat, &[recorded], &path).is_empty());
    }

    fn add_session(c: &Connection, id: &str, dir: &str, created: i64) {
        c.execute(
            "INSERT INTO session(id, directory, time_created) VALUES(?1, ?2, ?3)",
            params![id, dir, created],
        )
        .unwrap();
    }

    fn add_user(c: &Connection, id: &str, sid: &str, text: &str, created: i64) {
        c.execute(
            "INSERT INTO message(id, session_id, time_created, data) VALUES(?1, ?2, ?3, ?4)",
            params![
                id,
                sid,
                created,
                json!({"role":"user","time":{"created":created},"agent":"build","model":{"providerID":"p","modelID":"m"}}).to_string()
            ],
        )
        .unwrap();
        add_text(c, id, sid, "0", text, created);
    }

    fn add_assistant(c: &Connection, id: &str, sid: &str, finish: Option<&str>, created: i64) {
        let mut data = json!({"role":"assistant","agent":"build","path":{"cwd":"/work","root":"/"},"time":{"created":created}});
        if let Some(f) = finish {
            data["finish"] = json!(f);
            data["time"]["completed"] = json!(created);
        }
        c.execute(
            "INSERT INTO message(id, session_id, time_created, data) VALUES(?1, ?2, ?3, ?4)",
            params![id, sid, created, data.to_string()],
        )
        .unwrap();
    }

    fn finish_assistant(c: &Connection, id: &str, finish: &str) {
        c.execute(
            "UPDATE message SET data=json_set(data, '$.finish', ?2) WHERE id=?1",
            params![id, finish],
        )
        .unwrap();
    }

    fn add_part(c: &Connection, msg: &str, sid: &str, ord: &str, data: Value, created: i64) {
        c.execute(
            "INSERT INTO part(id, message_id, session_id, time_created, data) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![format!("prt_{msg}_{ord}"), msg, sid, created, data.to_string()],
        )
        .unwrap();
    }

    fn add_text(c: &Connection, msg: &str, sid: &str, ord: &str, text: &str, created: i64) {
        add_part(
            c,
            msg,
            sid,
            ord,
            json!({"type":"text","text":text}),
            created,
        );
    }

    fn add_tool(c: &Connection, msg: &str, sid: &str, ord: &str, tool: Value, created: i64) {
        let mut data = tool;
        data["type"] = json!("tool");
        add_part(c, msg, sid, ord, data, created);
    }

    fn tail_at(chat: &Chat, s: &SessionInfo, id: &str, cur: (i64, &str)) -> OpenTail {
        OpenTail {
            id: id.into(),
            room: chat.session_room(&s.id),
            ts: cur.0,
            after: cur.1.into(),
            sent: None,
            drained_exit: false,
            exit_attempts: 0,
            owner_seen: 0,
        }
    }

    #[test]
    fn real_shaped_rows_bind_by_correlated_owner_text_and_mirror_the_reply() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        chat.post(
            chat.session_room(&s.id),
            Chat::owner(),
            "list the files".into(),
            None,
            vec![],
        )
        .unwrap();
        let c = db();
        add_session(&c, "ses_real", "/work", now);
        add_user(&c, "msg_001", "ses_real", "list the files", now);
        add_assistant(&c, "msg_002", "ses_real", Some("tool-calls"), now + 5);
        add_part(
            &c,
            "msg_002",
            "ses_real",
            "0",
            json!({"type":"step-start"}),
            now + 5,
        );
        add_tool(
            &c,
            "msg_002",
            "ses_real",
            "1",
            json!({"tool":"bash","callID":"call_1","state":{"status":"completed","input":{"command":"ls"},"output":"x","metadata":{"exit":0},"title":"ls"}}),
            now + 6,
        );
        add_part(
            &c,
            "msg_002",
            "ses_real",
            "2",
            json!({"type":"step-finish","reason":"tool-calls"}),
            now + 7,
        );
        add_assistant(&c, "msg_003", "ses_real", Some("stop"), now + 8);
        add_part(
            &c,
            "msg_003",
            "ses_real",
            "0",
            json!({"type":"step-start"}),
            now + 8,
        );
        add_text(
            &c,
            "msg_003",
            "ses_real",
            "1",
            "Here are the files",
            now + 9,
        );
        add_part(
            &c,
            "msg_003",
            "ses_real",
            "2",
            json!({"type":"step-finish","reason":"stop"}),
            now + 10,
        );

        let (id, cur, _) =
            resolve(&c, &chat, &s, &HashSet::new(), true).expect("bind by owner text");
        assert_eq!(id, "ses_real");
        assert_eq!(cur, (now, "msg_001".to_string()));
        let mut t = tail_at(&chat, &s, &id, (cur.0, &cur.1));
        poll(&c, &chat, &s, &mut t, tmp.path());
        let history = chat.history(&chat.session_room(&s.id), None, None).unwrap();
        let replies: Vec<_> = history
            .iter()
            .filter(|m| m.author.kind == AuthorKind::Session)
            .map(|m| m.body_md.as_str())
            .collect();
        assert_eq!(replies, vec!["Here are the files"]);
        assert_eq!(t.after, "msg_003");
    }

    #[test]
    fn matching_requires_correlated_owner_text_and_starts_after_matched_turn() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        chat.post(
            chat.session_room(&s.id),
            Chat::owner(),
            "unique prompt".into(),
            None,
            vec![],
        )
        .unwrap();
        let c = db();
        add_session(&c, "ses_one", "/work", now);
        add_session(&c, "ses_two", "/work", now);
        add_assistant(&c, "msg_old", "ses_one", Some("stop"), now - 500);
        add_user(&c, "msg_one", "ses_one", "unique prompt", now);
        add_user(&c, "msg_two", "ses_two", "different prompt", now);
        assert_eq!(
            resolve(&c, &chat, &s, &HashSet::new(), true).map(|(id, c, _)| (id, c)),
            Some(("ses_one".into(), (now, "msg_one".to_string())))
        );

        c.execute(
            "UPDATE part SET data=?1 WHERE message_id='msg_two'",
            [json!({"type":"text","text":"unique prompt"}).to_string()],
        )
        .unwrap();
        c.execute(
            "UPDATE message SET time_created=?1 WHERE id='msg_two'",
            [now + 120_000],
        )
        .unwrap();
        assert_eq!(
            resolve(&c, &chat, &s, &HashSet::new(), true).map(|(id, c, _)| (id, c)),
            Some(("ses_one".into(), (now, "msg_one".to_string())))
        );

        c.execute(
            "UPDATE message SET time_created=?1 WHERE id='msg_two'",
            [now],
        )
        .unwrap();
        assert_eq!(resolve(&c, &chat, &s, &HashSet::new(), true), None);
    }

    #[test]
    fn owner_text_in_another_directory_does_not_bind() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        chat.post(
            chat.session_room(&s.id),
            Chat::owner(),
            "unique prompt".into(),
            None,
            vec![],
        )
        .unwrap();
        let c = db();
        add_session(&c, "ses_other", "/elsewhere", now);
        add_user(&c, "msg_one", "ses_other", "unique prompt", now);
        assert_eq!(resolve(&c, &chat, &s, &HashSet::new(), true), None);
    }

    #[test]
    fn explicit_session_id_binds_without_owner_text() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let mut s = session(now as u64);
        s.agent_session_id = Some("ses_exp".into());
        let c = db();
        add_session(&c, "ses_exp", "/work", now - 20_000);
        add_user(&c, "msg_h", "ses_exp", "earlier", now - 10_000);
        assert_eq!(
            resolve(&c, &chat, &s, &HashSet::new(), true).map(|(id, c, _)| (id, c)),
            Some(("ses_exp".into(), (now - 10_000, "msg_h".to_string())))
        );
        s.agent_session_id = Some("ses_missing".into());
        assert_eq!(resolve(&c, &chat, &s, &HashSet::new(), true), None);
    }

    #[test]
    fn completed_reply_is_posted_once_with_ordered_pre_activity_and_masked_tool_summary() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        chat.set_activity_consent(true);
        let ordered = chat.subscribe_ordered();
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        let c = db();
        add_session(&c, "ses_one", "/work", now);
        add_user(&c, "msg_u1", "ses_one", "run check", now);
        add_assistant(&c, "msg_a1", "ses_one", Some("stop"), now + 10);
        add_text(
            &c,
            "msg_a1",
            "ses_one",
            "1",
            "reply from OpenCode",
            now + 10,
        );
        add_tool(
            &c,
            "msg_a1",
            "ses_one",
            "2",
            json!({"tool":"bash","state":{"status":"completed","input":{"command":"API_TOKEN=SECRET_ARG cargo test"},"output":"SECRET_OUTPUT"}}),
            now + 10,
        );

        let event = activity(&c, "ses_one", &s, &chat.session_room(&s.id));
        let encoded = serde_json::to_string(&event).unwrap();
        assert!(encoded.contains("bash"));
        assert!(encoded.contains("API_TOKEN=… cargo test"));
        assert_eq!(event.calls[0].summary, "API_TOKEN=… cargo test");
        assert!(!encoded.contains("SECRET_ARG") && !encoded.contains("SECRET_OUTPUT"));

        let mut t = tail_at(&chat, &s, "ses_one", (now, "msg_u1"));
        poll(&c, &chat, &s, &mut t, tmp.path());
        poll(&c, &chat, &s, &mut t, tmp.path());

        let (push, pre) = ordered.try_recv().unwrap();
        assert_eq!(push.message.body_md, "reply from OpenCode");
        let (_, _, pre_event) = pre.expect("finished tool activity must accompany reply");
        assert_eq!(pre_event.state, ActivityState::Idle);
        assert_eq!(pre_event.used, vec!["bash".to_string()]);
        assert!(ordered.try_recv().is_err());

        (t.ts, t.after) = (now, "msg_u1".into());
        poll(&c, &chat, &s, &mut t, tmp.path());
        let history = chat.history(&chat.session_room(&s.id), None, None).unwrap();
        assert_eq!(
            history
                .iter()
                .filter(|m| m.body_md == "reply from OpenCode")
                .count(),
            1
        );
    }

    #[test]
    fn unfinished_assistant_row_is_not_skipped_and_posts_once_finished() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        let c = db();
        add_session(&c, "ses_one", "/work", now);
        add_assistant(&c, "msg_a1", "ses_one", None, now);
        add_text(&c, "msg_a1", "ses_one", "1", "partial", now);
        let mut t = tail_at(&chat, &s, "ses_one", (0, ""));
        poll(&c, &chat, &s, &mut t, tmp.path());
        assert_eq!(t.after, "");
        assert!(chat
            .history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .is_empty());

        finish_assistant(&c, "msg_a1", "stop");
        c.execute(
            "UPDATE part SET data=?1 WHERE message_id='msg_a1'",
            [json!({"type":"text","text":"complete reply"}).to_string()],
        )
        .unwrap();
        poll(&c, &chat, &s, &mut t, tmp.path());
        assert_eq!(t.after, "msg_a1");
        let history = chat.history(&chat.session_room(&s.id), None, None).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].body_md, "complete reply");
    }

    #[test]
    fn errored_assistant_row_without_finish_does_not_block_the_tail() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        let c = db();
        add_session(&c, "ses_one", "/work", now);
        c.execute(
            "INSERT INTO message(id, session_id, time_created, data) VALUES('msg_e','ses_one',?1,?2)",
            params![
                now,
                json!({"role":"assistant","error":{"name":"APIError"},"time":{"created":now,"completed":now + 1}}).to_string()
            ],
        )
        .unwrap();
        add_assistant(&c, "msg_ok", "ses_one", Some("stop"), now + 2);
        add_text(&c, "msg_ok", "ses_one", "1", "after the error", now + 2);
        let mut t = tail_at(&chat, &s, "ses_one", (0, ""));
        poll(&c, &chat, &s, &mut t, tmp.path());
        assert_eq!(t.after, "msg_ok");
        let history = chat.history(&chat.session_room(&s.id), None, None).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].body_md, "after the error");
    }

    #[test]
    fn an_abandoned_assistant_row_stops_blocking_once_a_newer_assistant_row_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        let c = db();
        add_session(&c, "ses_one", "/work", now);
        add_assistant(&c, "msg_a1", "ses_one", None, now);
        add_text(&c, "msg_a1", "ses_one", "1", "never finished", now);
        let mut t = tail_at(&chat, &s, "ses_one", (0, ""));
        poll(&c, &chat, &s, &mut t, tmp.path());
        assert_eq!(t.after, "");

        add_user(&c, "msg_u2", "ses_one", "next", now + 5);
        poll(&c, &chat, &s, &mut t, tmp.path());
        assert_eq!(t.after, "");
        add_assistant(&c, "msg_a2", "ses_one", Some("stop"), now + 6);
        add_text(&c, "msg_a2", "ses_one", "1", "fresh reply", now + 6);
        poll(&c, &chat, &s, &mut t, tmp.path());
        assert_eq!(t.after, "msg_a2");
        let bodies: Vec<_> = chat
            .history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .into_iter()
            .map(|m| m.body_md)
            .collect();
        assert!(bodies.contains(&"fresh reply".to_string()));
    }

    #[test]
    fn a_user_row_queued_mid_stream_does_not_truncate_the_reply() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        let c = db();
        add_session(&c, "ses_one", "/work", now);
        add_assistant(&c, "msg_a1", "ses_one", None, now);
        add_text(&c, "msg_a1", "ses_one", "1", "partial", now);
        add_user(&c, "msg_u2", "ses_one", "queued follow-up", now + 5);
        let mut t = tail_at(&chat, &s, "ses_one", (0, ""));
        poll(&c, &chat, &s, &mut t, tmp.path());
        assert_eq!(t.after, "");
        assert!(chat
            .history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .is_empty());

        finish_assistant(&c, "msg_a1", "stop");
        c.execute(
            "UPDATE part SET data=?1 WHERE message_id='msg_a1'",
            [json!({"type":"text","text":"the full reply"}).to_string()],
        )
        .unwrap();
        poll(&c, &chat, &s, &mut t, tmp.path());
        poll(&c, &chat, &s, &mut t, tmp.path());
        let replies: Vec<_> = chat
            .history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .into_iter()
            .filter(|m| m.author.kind == AuthorKind::Session && !m.user_turn)
            .map(|m| m.body_md)
            .collect();
        assert_eq!(replies, vec!["the full reply"]);
    }

    #[test]
    fn a_legacy_saved_state_resumes_from_the_end_without_replaying() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        chat.set_activity_consent(true);
        let now = super::super::now_ms() as i64;
        let db_file = tmp.path().join("legacy.db");
        {
            let c = file_db(&db_file);
            add_session(&c, "ses_old", "/work", now);
            add_assistant(&c, "msg_a1", "ses_old", Some("stop"), now + 1);
            add_text(&c, "msg_a1", "ses_old", "1", "already seen", now + 1);
        }
        let mut s = session(now as u64 - 100);
        s.agent_session_id = Some("ses_old".into());
        let path = saved_path(chat.store.as_ref().unwrap().dir(), &s.id).unwrap();
        fs::write(&path, r#"{"id":"ses_old","seq":1}"#).unwrap();
        let open_fn = |_: &SessionInfo| open_readonly(&db_file);
        capture_with(&chat, &[s.clone()], true, &open_fn);
        assert!(chat
            .history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .is_empty());
        {
            let c = Connection::open(&db_file).unwrap();
            add_assistant(&c, "msg_a2", "ses_old", Some("stop"), now + 2);
            add_text(&c, "msg_a2", "ses_old", "1", "new reply", now + 2);
        }
        capture_with(&chat, &[s.clone()], true, &open_fn);
        let bodies: Vec<_> = chat
            .history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .into_iter()
            .map(|m| m.body_md)
            .collect();
        assert_eq!(bodies, vec!["new reply"]);
    }

    #[test]
    fn the_cursor_survives_vacuum_renumbering_rowids() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        let db_file = tmp.path().join("vac.db");
        let c = file_db(&db_file);
        add_session(&c, "ses_one", "/work", now);
        add_assistant(&c, "msg_a1", "ses_one", Some("stop"), now + 1);
        add_text(&c, "msg_a1", "ses_one", "1", "first", now + 1);
        add_assistant(&c, "msg_a2", "ses_one", Some("stop"), now + 2);
        add_text(&c, "msg_a2", "ses_one", "1", "second", now + 2);
        let mut t = tail_at(&chat, &s, "ses_one", (0, ""));
        poll(&c, &chat, &s, &mut t, tmp.path());
        c.execute("DELETE FROM message WHERE id='msg_a1'", [])
            .unwrap();
        c.execute_batch("VACUUM").unwrap();
        add_assistant(&c, "msg_a3", "ses_one", Some("stop"), now + 3);
        add_text(&c, "msg_a3", "ses_one", "1", "third", now + 3);
        poll(&c, &chat, &s, &mut t, tmp.path());
        let bodies: Vec<_> = chat
            .history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .into_iter()
            .map(|m| m.body_md)
            .collect();
        assert_eq!(bodies, vec!["first", "second", "third"]);
    }

    #[test]
    fn saved_state_round_trips_and_legacy_state_is_rebased_on_load() {
        let tmp = tempfile::tempdir().unwrap();
        let room = RoomRef::session("m1", "s_abcdefghij");
        let path = saved_path(tmp.path(), "s_abcdefghij").unwrap();
        fs::write(&path, r#"{"id":"ses_old","seq":7}"#).unwrap();
        let LoadState::Loaded(t) = load(tmp.path(), "s_abcdefghij", &room) else {
            panic!("legacy state must load");
        };
        assert_eq!(t.ts, LEGACY_CURSOR);
        let t2 = OpenTail {
            ts: 55,
            after: "msg_x".into(),
            ..*t
        };
        save(tmp.path(), "s_abcdefghij", &t2);
        let LoadState::Loaded(back) = load(tmp.path(), "s_abcdefghij", &room) else {
            panic!("saved state must load");
        };
        assert_eq!((back.ts, back.after.as_str()), (55, "msg_x"));
    }

    #[test]
    fn traversal_session_ids_and_corrupt_state_fail_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let room = RoomRef::session("m1", "s_abcdefghij");
        assert!(saved_path(tmp.path(), "../escape").is_none());
        assert!(saved_path(tmp.path(), "ses/bad").is_none());
        assert!(matches!(
            load(tmp.path(), "../escape", &room),
            LoadState::Corrupt
        ));

        let path = saved_path(tmp.path(), "s_abcdefghij").unwrap();
        fs::write(&path, "{corrupt json").unwrap();
        assert!(matches!(
            load(tmp.path(), "s_abcdefghij", &room),
            LoadState::Corrupt
        ));
    }

    #[test]
    fn exit_drains_over_100_rows_and_retires_activity() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        chat.set_activity_consent(true);
        let now = super::super::now_ms() as i64;
        let db_file = tmp.path().join("opencode.db");
        {
            let c = file_db(&db_file);
            add_session(&c, "ses_bulk", "/work", now);
            add_user(&c, "msg_u0", "ses_bulk", "go", now);
            add_assistant(&c, "msg_running", "ses_bulk", None, now + 1);
            add_tool(
                &c,
                "msg_running",
                "ses_bulk",
                "1",
                json!({"tool":"read","state":{"status":"running"}}),
                now + 1,
            );
        }
        let mut s = session(now as u64 - 100);
        s.agent_session_id = Some("ses_bulk".into());
        let open_fn = |_: &SessionInfo| open_readonly(&db_file);

        capture_with(&chat, &[s.clone()], true, &open_fn);
        assert!(lock(&chat.opencode_tails).contains_key(&s.id));

        {
            let c = Connection::open(&db_file).unwrap();
            finish_assistant(&c, "msg_running", "stop");
            for i in 3..=107i64 {
                let mid = format!("msg_{i:04}");
                add_assistant(&c, &mid, "ses_bulk", Some("stop"), now + i);
                add_text(&c, &mid, "ses_bulk", "1", &format!("msg {i}"), now + i);
            }
        }
        s.state.kind = StateKind::Exited;
        let sub = chat.subscribe_activity();
        capture_with(&chat, &[s.clone()], true, &open_fn);
        assert!(!lock(&chat.opencode_tails).contains_key(&s.id));
        let history = chat
            .history(&chat.session_room(&s.id), None, Some(200))
            .unwrap();
        assert_eq!(history.iter().filter(|m| !m.user_turn).count(), 105);
        let retired = sub.take(Duration::ZERO);
        assert!(retired.iter().any(|e| {
            e.room == chat.session_room(&s.id)
                && e.state == ActivityState::Idle
                && e.calls.is_empty()
        }));
    }

    #[test]
    fn multi_turn_backlog_associates_per_turn_tools_and_preserves_repeated_replies() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        chat.set_activity_consent(true);
        let ordered = chat.subscribe_ordered();
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 100);
        let c = db();
        add_session(&c, "ses_multi", "/work", now);
        add_user(&c, "u1", "ses_multi", "first", now);
        add_assistant(&c, "a1", "ses_multi", Some("stop"), now + 10);
        add_tool(
            &c,
            "a1",
            "ses_multi",
            "1",
            json!({"tool":"bash","state":{"status":"completed"}}),
            now + 10,
        );
        add_text(&c, "a1", "ses_multi", "2", "Done.", now + 10);
        add_user(&c, "u2", "ses_multi", "second", now + 20);
        add_assistant(&c, "a2", "ses_multi", Some("stop"), now + 30);
        add_tool(
            &c,
            "a2",
            "ses_multi",
            "1",
            json!({"tool":"read","state":{"status":"completed"}}),
            now + 30,
        );
        add_text(&c, "a2", "ses_multi", "2", "Done.", now + 30);

        let mut t = tail_at(&chat, &s, "ses_multi", (0, ""));
        poll(&c, &chat, &s, &mut t, tmp.path());

        let mut replies =
            std::iter::from_fn(|| ordered.try_recv().ok()).filter(|(p, _)| !p.message.user_turn);
        let (p1, pre1) = replies.next().unwrap();
        assert_eq!(p1.message.body_md, "Done.");
        assert_eq!(pre1.unwrap().2.used, vec!["bash".to_string()]);
        let (p2, pre2) = replies.next().unwrap();
        assert_eq!(p2.message.body_md, "Done.");
        assert_eq!(pre2.unwrap().2.used, vec!["read".to_string()]);
        assert!(replies.next().is_none());
    }

    #[test]
    fn explicit_session_id_skips_historical_replies_and_revocation_retires_activity() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        chat.set_activity_consent(true);
        let now = super::super::now_ms() as i64;
        let db_file = tmp.path().join("opencode_hist.db");
        {
            let c = file_db(&db_file);
            add_session(&c, "ses_hist", "/work", now - 10_000);
            add_assistant(&c, "old_a", "ses_hist", Some("stop"), now - 10_000);
            add_text(&c, "old_a", "ses_hist", "1", "historical", now - 10_000);
            add_assistant(&c, "new_a", "ses_hist", None, now);
            add_tool(
                &c,
                "new_a",
                "ses_hist",
                "1",
                json!({"tool":"grep","state":{"status":"running"}}),
                now,
            );
        }
        let mut s = session(now as u64);
        s.agent_session_id = Some("ses_hist".into());
        let open_fn = |_: &SessionInfo| open_readonly(&db_file);

        capture_with(&chat, &[s.clone()], true, &open_fn);
        assert!(chat
            .history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .is_empty());

        let sub = chat.subscribe_activity();
        capture_with(&chat, &[s.clone()], false, &open_fn);
        assert!(lock(&chat.opencode_tails).is_empty());
        let retired = sub.take(Duration::ZERO);
        assert!(retired.iter().any(|e| {
            e.room == chat.session_room(&s.id)
                && e.state == ActivityState::Idle
                && e.calls.is_empty()
        }));
    }

    #[test]
    fn exited_tail_retries_after_transient_db_open_failure_until_drained() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        chat.set_activity_consent(true);
        let now = super::super::now_ms() as i64;
        let db_file = tmp.path().join("opencode_retry.db");
        {
            let c = file_db(&db_file);
            add_session(&c, "ses_retry", "/work", now);
        }
        let mut s = session(now as u64 - 100);
        s.agent_session_id = Some("ses_retry".into());
        let open_ok = |_: &SessionInfo| open_readonly(&db_file);
        let open_fail = |_: &SessionInfo| None;

        capture_with(&chat, &[s.clone()], true, &open_ok);
        assert!(lock(&chat.opencode_tails).contains_key(&s.id));

        {
            let c = Connection::open(&db_file).unwrap();
            add_assistant(&c, "final_a", "ses_retry", Some("stop"), now + 50);
            add_text(
                &c,
                "final_a",
                "ses_retry",
                "1",
                "final reply after retry",
                now + 50,
            );
        }
        s.state.kind = StateKind::Exited;
        capture_with(&chat, &[s.clone()], true, &open_fail);
        assert!(lock(&chat.opencode_tails).contains_key(&s.id));

        capture_with(&chat, &[s.clone()], true, &open_ok);
        assert!(!lock(&chat.opencode_tails).contains_key(&s.id));
        capture_with(&chat, &[s.clone()], true, &open_ok);
        assert!(!lock(&chat.opencode_tails).contains_key(&s.id));
        let history = chat.history(&chat.session_room(&s.id), None, None).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].body_md, "final reply after retry");
    }

    #[test]
    fn load_session_from_conn_extracts_turns_and_tool_files() {
        let conn = db();
        add_session(&conn, "ses_oc_1", "/repo", 1000);
        add_user(&conn, "m1", "ses_oc_1", "Refactor payment flow", 1001);
        add_assistant(&conn, "m2", "ses_oc_1", Some("stop"), 1002);
        add_tool(
            &conn,
            "m2",
            "ses_oc_1",
            "1",
            json!({"tool":"edit","state":{"status":"completed","input":{"filePath":"/repo/src/pay.rs"}}}),
            1002,
        );
        add_tool(
            &conn,
            "m2",
            "ses_oc_1",
            "2",
            json!({"tool":"bash","state":{"status":"completed","input":{"command":"cargo test"}}}),
            1003,
        );
        add_text(
            &conn,
            "m2",
            "ses_oc_1",
            "3",
            "Refactored pay.rs and tests pass.",
            1004,
        );

        let sess = load_session_from_conn(&conn, "ses_oc_1", "/repo").unwrap();
        assert_eq!(sess.agent, tmgr_session::Agent::OpenCode);
        assert_eq!(sess.turns.len(), 1);
        assert_eq!(sess.turns[0].user, "Refactor payment flow");
        assert_eq!(
            sess.turns[0].final_reply(),
            Some("Refactored pay.rs and tests pass.")
        );
        let (_, edited) = sess.files();
        assert_eq!(edited, vec!["/repo/src/pay.rs"]);
    }

    fn owner_says(chat: &Chat, s: &SessionInfo, text: &str) {
        owner_says_at(chat, s, text, super::super::now_ms());
    }

    fn owner_says_at(chat: &Chat, s: &SessionInfo, text: &str, ts_ms: u64) {
        chat.append(ChatMessage {
            secret_drop: None,
            artifact: None,
            dialog_ref: None,
            poll: None,
            v: tmgr_ipc::chat::CHAT_V,
            id: chat.mint_id(),
            room: chat.session_room(&s.id),
            author: Chat::owner(),
            ts_ms,
            kind: tmgr_ipc::chat::MessageKind::Text,
            body_md: text.into(),
            attachments: vec![],
            reply_to: None,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention: None,
        })
        .unwrap();
    }

    fn poll(conn: &Connection, chat: &Chat, s: &SessionInfo, t: &mut OpenTail, dir: &Path) -> bool {
        let hist = room_history(chat, &tail::room_of(chat, s));
        super::poll(conn, chat, s, t, dir, &hist)
    }

    fn replies(chat: &Chat, s: &SessionInfo) -> Vec<String> {
        chat.history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .iter()
            .filter(|m| m.author.kind == AuthorKind::Session && !m.user_turn)
            .map(|m| m.body_md.clone())
            .collect()
    }

    fn answer(c: &Connection, n: &str, sid: &str, q: &str, a: &str, at: i64) {
        add_user(c, &format!("msg_{n}u"), sid, q, at);
        add_assistant(c, &format!("msg_{n}a"), sid, Some("stop"), at + 3);
        add_text(c, &format!("msg_{n}a"), sid, "0", a, at + 4);
    }

    #[test]
    fn consent_granted_while_the_session_runs_binds_on_the_next_owner_message() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let path = tmp.path().join("oc.db");
        let c = file_db(&path);
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 1_000);
        let list = [s.clone()];
        let open = |_: &SessionInfo| Connection::open(&path).ok();
        add_session(&c, "ses_live", "/work", now - 900);
        answer(&c, "1", "ses_live", "typed in opencode", "first", now - 800);
        capture_with(&chat, &list, false, &open);
        assert!(replies(&chat, &s).is_empty());
        capture_with(&chat, &list, true, &open);
        assert_eq!(replies(&chat, &s), vec!["first"]);
        owner_says(&chat, &s, "Test");
        let at = super::super::now_ms() as i64 + 50;
        answer(&c, "2", "ses_live", "Test", "pong", at);
        capture_with(&chat, &list, true, &open);
        assert_eq!(replies(&chat, &s), vec!["first", "pong"]);
    }

    #[test]
    fn the_latest_owner_message_binds_when_an_older_same_text_one_matches_another_conversation() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let path = tmp.path().join("oc.db");
        let c = file_db(&path);
        let now = super::super::now_ms() as i64;
        let s = session(now as u64 - 60_000);
        let list = [s.clone()];
        let open = |_: &SessionInfo| Connection::open(&path).ok();
        add_session(&c, "ses_a", "/work", now - 50_000);
        let t1 = super::super::now_ms() - 30_000;
        owner_says_at(&chat, &s, "Test", t1);
        answer(&c, "1", "ses_a", "Test", "one", t1 as i64 + 10);
        add_session(&c, "ses_b", "/work", now + 5);
        owner_says(&chat, &s, "Test");
        answer(
            &c,
            "2",
            "ses_b",
            "Test",
            "two",
            super::super::now_ms() as i64 + 10,
        );
        capture_with(&chat, &list, true, &open);
        assert_eq!(replies(&chat, &s), vec!["two"]);
    }

    fn bound_to_a(now: i64) -> (SessionInfo, Vec<SessionInfo>) {
        let mut s = session(now as u64 - 1_000);
        s.agent_session_id = Some("ses_a".into());
        (s.clone(), vec![s])
    }

    fn tail_state(chat: &Chat, s: &SessionInfo) -> (String, u64) {
        let tails = lock(&chat.opencode_tails);
        let t = tails.get(&s.id).expect("tail");
        (t.id.clone(), t.owner_seen)
    }

    struct Stand {
        _tmp: tempfile::TempDir,
        chat: Chat,
        path: std::path::PathBuf,
        c: Connection,
        now: i64,
    }

    fn stand() -> Stand {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let path = tmp.path().join("oc.db");
        let c = file_db(&path);
        Stand {
            _tmp: tmp,
            chat,
            path,
            c,
            now: super::super::now_ms() as i64,
        }
    }

    #[test]
    fn a_bound_tail_follows_the_conversation_that_matches_a_newer_owner_message() {
        let st = stand();
        let (s, list) = bound_to_a(st.now);
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        answer(
            &st.c,
            "1",
            "ses_a",
            "typed in opencode",
            "hello",
            st.now - 800,
        );
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(replies(&st.chat, &s), vec!["hello"]);
        let ts = (st.now + 40) as u64;
        owner_says_at(&st.chat, &s, "Test", ts);
        add_session(&st.c, "ses_b", "/work", st.now + 45);
        answer(&st.c, "2", "ses_b", "Test", "pong", st.now + 50);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(replies(&st.chat, &s), vec!["hello", "pong"]);
        assert_eq!(tail_state(&st.chat, &s), ("ses_b".into(), ts));
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(replies(&st.chat, &s), vec!["hello", "pong"]);
    }

    #[test]
    fn a_bound_tail_keeps_its_conversation_when_the_owner_message_matches_only_it() {
        let st = stand();
        let (s, list) = bound_to_a(st.now);
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        add_session(&st.c, "ses_b", "/work", st.now - 800);
        answer(&st.c, "1", "ses_b", "other", "elsewhere", st.now - 700);
        capture_with(&st.chat, &list, true, &open);
        let ts = (st.now + 40) as u64;
        owner_says_at(&st.chat, &s, "Test", ts);
        answer(&st.c, "2", "ses_a", "Test", "pong", st.now + 50);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(replies(&st.chat, &s), vec!["pong"]);
        assert_eq!(tail_state(&st.chat, &s), ("ses_a".into(), ts));
    }

    #[test]
    fn a_bound_tail_keeps_its_conversation_when_the_newest_owner_message_is_ambiguous() {
        let st = stand();
        let (s, list) = bound_to_a(st.now);
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        capture_with(&st.chat, &list, true, &open);
        let ts = (st.now + 40) as u64;
        owner_says_at(&st.chat, &s, "Test", ts);
        add_session(&st.c, "ses_b", "/work", st.now + 45);
        add_session(&st.c, "ses_c", "/work", st.now + 46);
        answer(&st.c, "1", "ses_b", "Test", "from b", st.now + 50);
        answer(&st.c, "2", "ses_c", "Test", "from c", st.now + 60);
        capture_with(&st.chat, &list, true, &open);
        assert!(replies(&st.chat, &s).is_empty());
        assert_eq!(tail_state(&st.chat, &s), ("ses_a".into(), ts));
    }

    #[test]
    fn a_bound_tail_never_moves_to_a_conversation_claimed_by_another_session() {
        let st = stand();
        let (s, _) = bound_to_a(st.now);
        let mut other = session_with("s_second0001", st.now as u64 - 1_000, "working");
        other.agent_session_id = Some("ses_b".into());
        let list = vec![s.clone(), other];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        add_session(&st.c, "ses_b", "/work", st.now - 800);
        capture_with(&st.chat, &list, true, &open);
        let ts = (st.now + 40) as u64;
        owner_says_at(&st.chat, &s, "yes", ts);
        answer(&st.c, "1", "ses_b", "yes", "for the sibling", st.now + 50);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_a");
        assert!(replies(&st.chat, &s).is_empty());
    }

    #[test]
    fn a_bound_tail_ignores_an_older_unclaimed_conversation_and_keeps_a_late_logging_own_one() {
        let st = stand();
        let (s, list) = bound_to_a(st.now);
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_b", "/work", st.now - 950);
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        capture_with(&st.chat, &list, true, &open);
        let ts = (st.now + 40) as u64;
        owner_says_at(&st.chat, &s, "ok", ts);
        answer(&st.c, "1", "ses_b", "ok", "sibling", st.now + 50);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s), ("ses_a".into(), ts));
        answer(&st.c, "2", "ses_a", "ok", "mine", st.now + 80);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(replies(&st.chat, &s), vec!["mine"]);
    }

    #[test]
    fn a_conversation_that_appears_after_the_owner_message_expired_is_not_followed() {
        let st = stand();
        let mut s = session(st.now as u64 - 200_000);
        s.agent_session_id = Some("ses_a".into());
        let list = vec![s.clone()];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 190_000);
        capture_with(&st.chat, &list, true, &open);
        let ts = (st.now - 100_000) as u64;
        owner_says_at(&st.chat, &s, "Test", ts);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s), ("ses_a".into(), ts));
        add_session(&st.c, "ses_b", "/work", st.now - 99_000);
        answer(&st.c, "1", "ses_b", "Test", "late", st.now - 98_000);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s), ("ses_a".into(), ts));
        assert!(replies(&st.chat, &s).is_empty());
    }

    #[test]
    fn the_old_conversations_final_reply_is_mirrored_before_the_tail_moves() {
        let st = stand();
        let (s, list) = bound_to_a(st.now);
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        answer(&st.c, "1", "ses_a", "first", "hello", st.now - 800);
        capture_with(&st.chat, &list, true, &open);
        answer(&st.c, "2", "ses_a", "second", "last words", st.now + 10);
        owner_says_at(&st.chat, &s, "Test", (st.now + 40) as u64);
        add_session(&st.c, "ses_b", "/work", st.now + 45);
        answer(&st.c, "3", "ses_b", "Test", "pong", st.now + 50);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(replies(&st.chat, &s), vec!["hello", "last words", "pong"]);
    }

    #[test]
    fn after_a_restart_an_owner_message_still_inside_its_window_is_followed() {
        let st = stand();
        let s = session(st.now as u64 - 5_000);
        let list = vec![s.clone()];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_b", "/work", st.now - 3_000);
        answer(&st.c, "1", "ses_b", "earlier", "b reply", st.now - 2_900);
        add_session(&st.c, "ses_a", "/work", st.now - 2_000);
        answer(&st.c, "2", "ses_a", "Test", "a reply", st.now - 1_500);
        owner_says_at(&st.chat, &s, "Test", (st.now - 1_500) as u64);
        let dir = st.chat.store.as_ref().unwrap().dir().to_path_buf();
        let (cts, cid) = end_cursor(&st.c, "ses_b");
        let t = tail_at(&st.chat, &s, "ses_b", (cts, &cid));
        save(&dir, &s.id, &t);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_a");
        assert_eq!(replies(&st.chat, &s), vec!["a reply"]);
    }

    #[test]
    fn after_a_restart_an_owner_message_older_than_its_window_does_not_move_a_saved_tail() {
        let st = stand();
        let s = session(st.now as u64 - 400_000);
        let list = vec![s.clone()];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_b", "/work", st.now - 390_000);
        answer(&st.c, "1", "ses_b", "earlier", "b reply", st.now - 389_000);
        add_session(&st.c, "ses_a", "/work", st.now - 300_000);
        answer(&st.c, "2", "ses_a", "Test", "a reply", st.now - 200_000);
        owner_says_at(&st.chat, &s, "Test", (st.now - 200_000) as u64);
        let dir = st.chat.store.as_ref().unwrap().dir().to_path_buf();
        let (cts, cid) = end_cursor(&st.c, "ses_b");
        let t = tail_at(&st.chat, &s, "ses_b", (cts, &cid));
        save(&dir, &s.id, &t);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_b");
        assert!(replies(&st.chat, &s).is_empty());
    }

    #[test]
    fn a_tail_bound_by_an_older_owner_message_still_follows_a_newer_one_that_logs_later() {
        let st = stand();
        let s = session(st.now as u64 - 60_000);
        let list = vec![s.clone()];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 50_000);
        let t1 = (st.now - 30_000) as u64;
        let t2 = (st.now - 10_000) as u64;
        owner_says_at(&st.chat, &s, "one", t1);
        answer(&st.c, "1", "ses_a", "one", "first", t1 as i64 + 10);
        owner_says_at(&st.chat, &s, "two", t2);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s), ("ses_a".into(), t1));
        add_session(&st.c, "ses_b", "/work", st.now - 5_000);
        answer(&st.c, "2", "ses_b", "two", "second", st.now - 4_000);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s), ("ses_b".into(), t2));
        assert_eq!(replies(&st.chat, &s), vec!["first", "second"]);
    }

    fn sibling_stand(
        sibling_owner: Option<(&str, u64)>,
        sibling_sandboxed: bool,
    ) -> (Stand, SessionInfo, Vec<SessionInfo>) {
        let st = stand();
        let (s, _) = bound_to_a(st.now);
        let mut sibling = session_with("s_second0002", st.now as u64 - 1_000, "working");
        sibling.no_sandbox = !sibling_sandboxed;
        let list = vec![s.clone(), sibling.clone()];
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        capture_with(&st.chat, &list, true, &open);
        let ts = (st.now + 40) as u64;
        owner_says_at(&st.chat, &s, "ok", ts);
        if let Some((text, at)) = sibling_owner {
            owner_says_at(&st.chat, &sibling, text, at);
        }
        add_session(&st.c, "ses_b", "/work", st.now + 45);
        answer(&st.c, "1", "ses_b", "ok", "for the sibling", st.now + 50);
        capture_with(&st.chat, &list, true, &open);
        (st, s, list)
    }

    #[test]
    fn a_bound_tail_stays_while_an_unbound_sibling_with_its_own_matching_owner_message_could_own_the_new_conversation(
    ) {
        let (st, s, _) = sibling_stand(Some(("ok", super::super::now_ms() + 41)), false);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_a");
        assert!(replies(&st.chat, &s).is_empty());
    }

    #[test]
    fn a_sibling_with_a_different_owner_text_does_not_block_the_follow() {
        let (st, s, _) = sibling_stand(Some(("hello", super::super::now_ms() + 41)), false);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_b");
    }

    #[test]
    fn two_bound_siblings_that_were_sent_the_same_text_do_not_take_a_new_conversation() {
        let st = stand();
        let mut one = session(st.now as u64 - 1_000);
        one.agent_session_id = Some("ses_a".into());
        let mut two = session_with("s_second0003", st.now as u64 - 1_000, "working");
        two.agent_session_id = Some("ses_b".into());
        let list = vec![one.clone(), two.clone()];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        add_session(&st.c, "ses_b", "/work", st.now - 800);
        capture_with(&st.chat, &list, true, &open);
        let ts = (st.now + 40) as u64;
        owner_says_at(&st.chat, &one, "ok", ts);
        owner_says_at(&st.chat, &two, "ok", ts + 1);
        add_session(&st.c, "ses_c", "/work", st.now + 45);
        answer(&st.c, "1", "ses_c", "ok", "private", st.now + 50);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &one).0, "ses_a");
        assert_eq!(tail_state(&st.chat, &two).0, "ses_b");
        assert!(replies(&st.chat, &one).is_empty());
        assert!(replies(&st.chat, &two).is_empty());
    }

    #[test]
    fn a_sibling_without_owner_messages_does_not_block_the_follow() {
        let (st, s, _) = sibling_stand(None, false);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_b");
    }

    #[test]
    fn a_sandboxed_sibling_does_not_block_the_follow() {
        let (st, s, _) = sibling_stand(Some(("ok", super::super::now_ms() + 41)), true);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_b");
    }

    #[test]
    fn a_conversation_created_long_before_the_owner_message_does_not_attract_the_tail() {
        let st = stand();
        let mut s = session(st.now as u64 - 400_000);
        s.agent_session_id = Some("ses_a".into());
        let list = vec![s.clone()];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 390_000);
        add_session(&st.c, "ses_b", "/work", st.now - 200_000);
        capture_with(&st.chat, &list, true, &open);
        let ts = (st.now - 30_000) as u64;
        owner_says_at(&st.chat, &s, "ok", ts);
        answer(&st.c, "1", "ses_b", "ok", "outside", st.now - 29_000);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_a");
        assert!(replies(&st.chat, &s).is_empty());
    }

    #[test]
    fn the_tail_moves_only_after_the_old_conversation_is_fully_drained() {
        let st = stand();
        let (s, list) = bound_to_a(st.now);
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();
        add_session(&st.c, "ses_a", "/work", st.now - 900);
        capture_with(&st.chat, &list, true, &open);
        add_user(&st.c, "msg_q", "ses_a", "question", st.now + 10);
        add_assistant(&st.c, "msg_r", "ses_a", None, st.now + 12);
        add_text(&st.c, "msg_r", "ses_a", "0", "final", st.now + 13);
        owner_says_at(&st.chat, &s, "Test", (st.now + 40) as u64);
        add_session(&st.c, "ses_b", "/work", st.now + 45);
        answer(&st.c, "1", "ses_b", "Test", "pong", st.now + 50);
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_a");
        assert!(replies(&st.chat, &s).is_empty());
        finish_assistant(&st.c, "msg_r", "stop");
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(replies(&st.chat, &s), vec!["final", "pong"]);
    }

    #[test]
    fn a_stuck_session_with_a_unique_match_is_not_marked_reported() {
        let st = stand();
        let now = super::super::now_ms();
        let s = session_with("s_no_reason1", now - 120_000, "working");
        let room = tail::room_of(&st.chat, &s);
        owner_says_at(&st.chat, &s, "x", now - 60_000);
        add_session(&st.c, "ses_a", "/work", st.now - 100_000);
        add_user(&st.c, "msg_x", "ses_a", "x", st.now - 59_990);
        let lines = std::cell::RefCell::new(Vec::<String>::new());
        let sink = |l: &str| lines.borrow_mut().push(l.to_owned());
        report_stuck_to(&st.chat, &s, &room, Some(&st.c), &HashSet::new(), &sink);
        assert!(lines.borrow().is_empty());
        assert!(!reported("s_no_reason1"));
    }

    #[test]
    fn resolve_lets_the_newest_owner_message_decide_and_skips_claimed_and_sub_conversations() {
        let st = stand();
        let s = session(st.now as u64 - 60_000);
        add_session(&st.c, "ses_a", "/work", st.now - 50_000);
        add_session(&st.c, "ses_b", "/work", st.now - 49_000);
        let t1 = super::super::now_ms() - 30_000;
        let t2 = super::super::now_ms() - 5_000;
        owner_says_at(&st.chat, &s, "x", t1);
        owner_says_at(&st.chat, &s, "y", t2);
        add_user(&st.c, "msg_1", "ses_a", "x", t1 as i64 + 10);
        add_user(&st.c, "msg_2", "ses_a", "y", t2 as i64 + 10);
        add_user(&st.c, "msg_3", "ses_b", "y", t2 as i64 + 20);
        assert_eq!(resolve(&st.c, &st.chat, &s, &HashSet::new(), true), None);
        let claimed: HashSet<String> = ["ses_b".to_owned()].into();
        assert_eq!(
            resolve(&st.c, &st.chat, &s, &claimed, true).map(|(id, ..)| id),
            Some("ses_a".into())
        );
        st.c.execute("UPDATE session SET parent_id='ses_a' WHERE id='ses_b'", [])
            .unwrap();
        assert_eq!(
            resolve(&st.c, &st.chat, &s, &HashSet::new(), true).map(|(id, ..)| id),
            Some("ses_a".into())
        );
    }

    #[test]
    fn the_stuck_line_is_logged_once_with_the_reason_and_no_content() {
        let st = stand();
        let now = super::super::now_ms();
        let s = session_with("s_stuck_log1", now - 120_000, "working");
        let room = tail::room_of(&st.chat, &s);
        owner_says_at(&st.chat, &s, "secret words", now - 60_000);
        add_session(&st.c, "ses_a", "/other", st.now - 100_000);
        let lines = std::cell::RefCell::new(Vec::<String>::new());
        let sink = |l: &str| lines.borrow_mut().push(l.to_owned());
        for _ in 0..2 {
            report_stuck_to(&st.chat, &s, &room, Some(&st.c), &HashSet::new(), &sink);
        }
        let got = lines.borrow();
        assert_eq!(got.len(), 1);
        assert!(got[0].ends_with("no user rows in this folder"));
        assert!(!got[0].contains("secret") && !got[0].contains("/work"));
    }

    #[test]
    fn reported_sessions_that_are_no_longer_live_are_forgotten_once_the_set_is_over_the_cap() {
        let mut set: HashSet<String> = ["s_live".to_owned(), "s_gone".to_owned()].into();
        let live = [session_with("s_live", 1, "working")];
        prune_reported(&mut set, &live, 2);
        assert_eq!(set.len(), 2);
        prune_reported(&mut set, &live, 1);
        assert_eq!(set, ["s_live".to_owned()].into());
    }

    #[test]
    fn the_stuck_reason_names_the_first_missing_link_without_content() {
        assert_eq!(
            stuck_reason(false, 0, 0).as_deref(),
            Some("no opencode database")
        );
        assert_eq!(
            stuck_reason(true, 0, 0).as_deref(),
            Some("no user rows in this folder")
        );
        assert_eq!(
            stuck_reason(true, 4, 0).as_deref(),
            Some("no row matches the owner message text")
        );
        assert_eq!(stuck_reason(true, 4, 1), None);
        assert_eq!(
            stuck_reason(true, 4, 3).as_deref(),
            Some("3 conversations match")
        );
    }

    #[test]
    fn a_session_is_reported_once_per_process() {
        assert!(first_report("s_report_once"));
        assert!(!first_report("s_report_once"));
        assert!(first_report("s_report_other"));
    }

    #[test]
    fn a_stuck_session_marks_itself_reported_only_after_an_old_owner_message() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms();
        let s = session_with("s_stuck_probe", now - 120_000, "working");
        let room = tail::room_of(&chat, &s);
        owner_says_at(&chat, &s, "fresh", now - 5_000);
        report_stuck(&chat, &s, &room, None, &HashSet::new());
        assert!(first_report("s_stuck_probe"));
        let s2 = session_with("s_stuck_probe2", now - 120_000, "working");
        owner_says_at(&chat, &s2, "old", now - 60_000);
        report_stuck(
            &chat,
            &s2,
            &tail::room_of(&chat, &s2),
            None,
            &HashSet::new(),
        );
        assert!(!first_report("s_stuck_probe2"));
    }

    #[test]
    fn user_rows_reads_only_rows_inside_the_owner_window() {
        let st = stand();
        let s = session(st.now as u64 - 400_000);
        add_session(&st.c, "ses_a", "/work", st.now - 300_000);
        add_user(&st.c, "msg_old", "ses_a", "x", st.now - 200_000);
        add_user(&st.c, "msg_in", "ses_a", "x", st.now - 100_000);
        add_user(&st.c, "msg_far", "ses_a", "x", st.now - 10_000);
        let ts = (st.now - 100_000) as u64;
        let rows = user_rows(
            &st.c,
            &s,
            s.created_ms,
            owner_window(&[("x".into(), ts)]),
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(
            rows.iter().map(|r| r.message.as_str()).collect::<Vec<_>>(),
            vec!["msg_in"]
        );
    }

    fn room_turns(chat: &Chat, s: &SessionInfo) -> Vec<(AuthorKind, bool, String)> {
        chat.history(&chat.session_room(&s.id), None, None)
            .unwrap()
            .into_iter()
            .map(|m| (m.author.kind, m.user_turn, m.body_md))
            .collect()
    }

    #[test]
    fn text_typed_in_the_terminal_reaches_the_room_and_owner_text_is_not_repeated() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        chat.set_activity_consent(true);
        let now = super::super::now_ms() as i64;
        let db_file = tmp.path().join("oc.db");
        {
            let c = file_db(&db_file);
            add_session(&c, "ses_term", "/work", now);
            add_user(&c, "msg_u1", "ses_term", "typed in the terminal", now + 1);
            add_part(
                &c,
                "msg_u1",
                "ses_term",
                "1",
                json!({"type":"text","text":"contents of a mentioned file","synthetic":true}),
                now + 1,
            );
            add_part(
                &c,
                "msg_u1",
                "ses_term",
                "2",
                json!({"type":"text","text":"ignored note","ignored":true}),
                now + 1,
            );
            add_assistant(&c, "msg_a1", "ses_term", Some("stop"), now + 2);
            add_text(&c, "msg_a1", "ses_term", "1", "first reply", now + 2);
        }
        let mut s = session(now as u64 - 100);
        s.agent_session_id = Some("ses_term".into());
        let open_fn = |_: &SessionInfo| open_readonly(&db_file);
        capture_with(&chat, &[s.clone()], true, &open_fn);

        chat.post(
            chat.session_room(&s.id),
            Chat::owner(),
            "sent from manager".into(),
            None,
            vec![],
        )
        .unwrap();
        chat.remember_sent(&s.id, "sent from manager");
        {
            let c = Connection::open(&db_file).unwrap();
            add_user(&c, "msg_u2", "ses_term", "sent from manager", now + 3);
            add_assistant(&c, "msg_a2", "ses_term", Some("stop"), now + 4);
            add_text(&c, "msg_a2", "ses_term", "1", "second reply", now + 4);
        }
        capture_with(&chat, &[s.clone()], true, &open_fn);

        assert_eq!(
            room_turns(&chat, &s),
            vec![
                (
                    AuthorKind::Session,
                    true,
                    "typed in the terminal".to_string()
                ),
                (AuthorKind::Session, false, "first reply".to_string()),
                (AuthorKind::Owner, false, "sent from manager".to_string()),
                (AuthorKind::Session, false, "second reply".to_string()),
            ]
        );
    }

    #[test]
    fn a_sandboxed_session_without_owner_messages_mirrors_its_only_conversation() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        chat.set_activity_consent(true);
        let now = super::super::now_ms() as i64;
        let db_file = tmp.path().join("oc.db");
        {
            let c = file_db(&db_file);
            add_session(&c, "ses_jail", "/work", now);
            add_user(&c, "msg_u1", "ses_jail", "the spawn prompt", now + 1);
            add_assistant(&c, "msg_a1", "ses_jail", Some("stop"), now + 2);
            add_text(
                &c,
                "msg_a1",
                "ses_jail",
                "1",
                "reply from the jail",
                now + 2,
            );
        }
        let mut s = session(now as u64 - 100);
        s.no_sandbox = false;
        let open_fn = |_: &SessionInfo| open_readonly(&db_file);
        capture_with(&chat, &[s.clone()], true, &open_fn);

        let bodies: Vec<String> = room_turns(&chat, &s)
            .into_iter()
            .map(|(_, _, b)| b)
            .collect();
        assert!(
            bodies.contains(&"reply from the jail".to_string()),
            "{bodies:?}"
        );
    }

    fn add_session_updated(c: &Connection, id: &str, dir: &str, created: i64, updated: i64) {
        c.execute(
            "INSERT INTO session(id, directory, time_created, time_updated) VALUES(?1, ?2, ?3, ?4)",
            params![id, dir, created, updated],
        )
        .unwrap();
    }

    #[test]
    fn resumed_older_session_binds_by_owner_message_and_streams_only_new_replies() {
        let st = stand();
        let old = st.now - 4 * 86_400_000;
        let s = session(st.now as u64 - 1_000);
        let list = [s.clone()];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();

        add_session_updated(&st.c, "ses_resumed", "/work", old, st.now + 20);
        answer(&st.c, "old", "ses_resumed", "old prompt", "old reply", old);
        owner_says_at(&st.chat, &s, "continue work", st.now as u64);
        answer(
            &st.c,
            "new",
            "ses_resumed",
            "continue work",
            "new reply",
            st.now + 10,
        );

        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_resumed");
        assert_eq!(replies(&st.chat, &s), vec!["new reply"]);
        let turns = room_turns(&st.chat, &s);
        assert!(turns.iter().all(|(_, _, b)| !b.contains("old")));
    }

    #[test]
    fn terminal_driven_session_without_owner_messages_auto_binds_unique_active_conversation() {
        let st = stand();
        let old = st.now - 4 * 86_400_000;
        let s = session(st.now as u64 - 1_000);
        let list = [s.clone()];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();

        add_session_updated(&st.c, "ses_stale", "/work", old, old + 50);
        answer(&st.c, "stale", "ses_stale", "ancient", "stale reply", old);

        add_session_updated(&st.c, "ses_resumed", "/work", old, st.now + 20);
        answer(&st.c, "old", "ses_resumed", "old prompt", "old reply", old);
        answer(
            &st.c,
            "term1",
            "ses_resumed",
            "typed in attach",
            "reply from attach",
            st.now + 10,
        );

        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_resumed");
        let saved = load(
            st.chat.store.as_ref().unwrap().dir(),
            &s.id,
            &st.chat.session_room(&s.id),
        );
        assert!(matches!(saved, LoadState::Loaded(t) if t.id == "ses_resumed"));
        assert_eq!(
            room_turns(&st.chat, &s),
            vec![
                (AuthorKind::Session, true, "typed in attach".to_string()),
                (AuthorKind::Session, false, "reply from attach".to_string()),
            ]
        );

        answer(
            &st.c,
            "term2",
            "ses_resumed",
            "second attach prompt",
            "second reply",
            st.now + 50,
        );
        capture_with(&st.chat, &list, true, &open);
        assert_eq!(
            replies(&st.chat, &s),
            vec!["reply from attach", "second reply"]
        );
    }

    #[test]
    fn auto_bind_refuses_when_ambiguous_or_when_live_sibling_shares_cwd() {
        let st = stand();
        let s = session(st.now as u64 - 1_000);
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();

        add_session_updated(&st.c, "ses_one", "/work", st.now - 500, st.now + 10);
        answer(&st.c, "1", "ses_one", "first", "one", st.now + 10);
        add_session_updated(&st.c, "ses_two", "/work", st.now - 400, st.now + 20);
        answer(&st.c, "2", "ses_two", "second", "two", st.now + 20);

        capture_with(&st.chat, std::slice::from_ref(&s), true, &open);
        assert!(!lock(&st.chat.opencode_tails).contains_key(&s.id));
        assert!(replies(&st.chat, &s).is_empty());

        let st2 = stand();
        let s1 = session_with("s_first00001", st2.now as u64 - 1_000, "working");
        let s2 = session_with("s_second0002", st2.now as u64 - 900, "working");
        let open2 = |_: &SessionInfo| Connection::open(&st2.path).ok();

        add_session_updated(&st2.c, "ses_only", "/work", st2.now - 500, st2.now + 10);
        answer(&st2.c, "1", "ses_only", "hello", "reply", st2.now + 10);

        capture_with(&st2.chat, &[s1.clone(), s2.clone()], true, &open2);
        assert!(!lock(&st2.chat.opencode_tails).contains_key(&s1.id));
        assert!(!lock(&st2.chat.opencode_tails).contains_key(&s2.id));
        assert!(replies(&st2.chat, &s1).is_empty());
        assert!(replies(&st2.chat, &s2).is_empty());
    }

    #[test]
    fn auto_bind_never_steals_a_claimed_session() {
        let st = stand();
        let s = session_with("s_mine000001", st.now as u64 - 1_000, "working");
        let mut other = session_with("s_other00002", st.now as u64 - 2_000, "exited");
        other.agent_session_id = Some("ses_claimed".into());
        let list = [s.clone(), other];
        let open = |_: &SessionInfo| Connection::open(&st.path).ok();

        add_session_updated(&st.c, "ses_claimed", "/work", st.now - 500, st.now + 10);
        answer(&st.c, "1", "ses_claimed", "not mine", "stolen", st.now + 10);

        capture_with(&st.chat, &list, true, &open);
        assert!(!lock(&st.chat.opencode_tails).contains_key(&s.id));
        assert!(replies(&st.chat, &s).is_empty());

        add_session_updated(&st.c, "ses_mine", "/work", st.now - 400, st.now + 20);
        answer(&st.c, "2", "ses_mine", "my prompt", "my reply", st.now + 20);

        capture_with(&st.chat, &list, true, &open);
        assert_eq!(tail_state(&st.chat, &s).0, "ses_mine");
        assert_eq!(replies(&st.chat, &s), vec!["my reply"]);
    }
}
