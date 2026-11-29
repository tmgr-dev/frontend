//! Read OpenCode's local SQLite transcript for the runner chat. The database is
//! opened read-only, and a runner session is bound only by an explicit OpenCode
//! id or an unambiguous owner message. Cwd and creation time only narrow the
//! candidates; they are never sufficient to select one.
use super::{lock, tail, Chat};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tmgr_ipc::api::{SessionInfo, StateKind};
use tmgr_ipc::chat::{ActivityState, AuthorKind, ChatActivity, SessionMeta, ToolCall};
use tmgr_session::tail::Turn;

#[derive(Clone)]
pub(super) struct OpenTail {
    id: String,
    seq: i64,
    sent: Option<ChatActivity>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    id: String,
    seq: i64,
}

fn valid_id(id: &str) -> bool {
    id.starts_with("ses_")
        && id.len() <= 96
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn db_path(s: &SessionInfo) -> Option<PathBuf> {
    let home = if s.no_sandbox {
        std::env::var_os("HOME").map(PathBuf::from)?
    } else {
        tmgr_ipc::dirs::homes_dir().ok()?.join(&s.id)
    };
    Some(home.join(".local/share/opencode/opencode.db"))
}

fn open(path: &Path) -> Option<Connection> {
    if !path.is_file() || path.symlink_metadata().ok()?.file_type().is_symlink() {
        return None;
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    conn.busy_timeout(Duration::from_millis(100)).ok()?;
    Some(conn)
}

fn saved_path(dir: &Path, session: &str) -> PathBuf {
    dir.join(format!("opencode-tail-{session}.json"))
}

fn load(dir: &Path, session: &str) -> Option<OpenTail> {
    let saved: Saved = serde_json::from_slice(&fs::read(saved_path(dir, session)).ok()?).ok()?;
    valid_id(&saved.id).then_some(OpenTail {
        id: saved.id,
        seq: saved.seq.max(0),
        sent: None,
    })
}

fn save(dir: &Path, session: &str, t: &OpenTail) {
    let path = saved_path(dir, session);
    let tmp = path.with_extension("json.tmp");
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        file.write_all(
            &serde_json::to_vec(&Saved {
                id: t.id.clone(),
                seq: t.seq,
            })
            .unwrap_or_default(),
        )?;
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
        "SELECT count(*) FROM session_v2 WHERE id=?1 AND directory=?2",
        params![id, cwd],
        |r| r.get::<_, i64>(0),
    )
    .is_ok_and(|n| n == 1)
}

fn resolve(conn: &Connection, chat: &Chat, s: &SessionInfo) -> Option<String> {
    if let Some(id) = s
        .agent_session_id
        .as_deref()
        .filter(|id| valid_id(id) && exists(conn, id, &s.cwd))
    {
        return Some(id.to_owned());
    }
    let room = tail::room_of(chat, s);
    let owners: HashSet<String> = chat
        .history(&room, None, Some(200))
        .ok()?
        .into_iter()
        .filter(|m| {
            m.author.kind == AuthorKind::Owner && m.ts_ms >= s.created_ms.saturating_sub(2_000)
        })
        .map(|m| super::normalize(&m.body_md))
        .collect();
    if owners.is_empty() {
        return None;
    }
    let mut stmt = conn.prepare("SELECT DISTINCT v.id, m.data FROM session_v2 v JOIN session_message m ON m.session_id=v.id WHERE v.directory=?1 AND v.time_created>=?2 AND m.type='user' AND m.time_created>=?2").ok()?;
    let rows = stmt
        .query_map(
            params![s.cwd, s.created_ms.saturating_sub(2_000) as i64],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .ok()?;
    let mut matches = HashSet::new();
    for row in rows.flatten() {
        let Ok(data) = serde_json::from_str::<Value>(&row.1) else {
            continue;
        };
        if data
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| owners.contains(&super::normalize(text)))
        {
            matches.insert(row.0);
        }
    }
    if matches.len() == 1 {
        matches.into_iter().next()
    } else {
        None
    }
}

fn tool_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    (name.len() <= 48
        && !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')))
    .then(|| name.to_owned())
}

fn activity(
    conn: &Connection,
    id: &str,
    s: &SessionInfo,
    room: &tmgr_ipc::chat::RoomRef,
) -> ChatActivity {
    let mut calls = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT data FROM session_part WHERE session_id=?1 AND type='tool' AND time_created >= COALESCE((SELECT max(time_created) FROM session_message WHERE session_id=?1 AND type='user'),0) ORDER BY time_created DESC LIMIT 20") {
        if let Ok(rows) = stmt.query_map([id], |r| r.get::<_, String>(0)) {
            for raw in rows.flatten() {
                let Ok(v) = serde_json::from_str::<Value>(&raw) else { continue };
                let Some(name) = v.get("tool").and_then(Value::as_str).and_then(tool_name) else { continue };
                let status = v.pointer("/state/status").and_then(Value::as_str).unwrap_or("");
                calls.push(ToolCall { n: 0, name: name.clone(), summary: name, result: None,
                    running: matches!(status, "pending" | "running"), error: status == "error" });
            }
        }
    }
    calls.reverse();
    for (n, call) in calls.iter_mut().enumerate() {
        call.n = (n + 1) as u32;
    }
    let working = s.state.kind == StateKind::Working;
    let current = if working {
        calls
            .iter()
            .rev()
            .find(|c| c.running)
            .map(|c| c.name.clone())
    } else {
        None
    };
    let used = calls.iter().map(|c| c.name.clone()).collect();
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
        "SELECT data FROM session_part WHERE message_id=?1 AND type='text' ORDER BY ordinal",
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

fn poll(conn: &Connection, chat: &Chat, s: &SessionInfo, t: &mut OpenTail, dir: &Path) {
    let room = tail::room_of(chat, s);
    let event = activity(conn, &t.id, s, &room);
    if t.sent.as_ref() != Some(&event) {
        chat.publish_activity(&event);
        t.sent = Some(event);
    }
    let Ok(mut stmt) = conn.prepare("SELECT id,seq,type,data,time_created FROM session_message WHERE session_id=?1 AND seq>?2 ORDER BY seq LIMIT 100") else { return };
    let Ok(rows) = stmt.query_map(params![t.id, t.seq], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
        ))
    }) else {
        return;
    };
    let known: HashSet<String> = chat
        .history(&room, None, Some(200))
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.author.kind == AuthorKind::Session)
        .map(|m| super::normalize(&m.body_md))
        .collect();
    let mut caught_up = true;
    for row in rows.flatten() {
        let (message_id, seq, kind, raw, created) = row;
        if kind == "assistant" {
            let Ok(data) = serde_json::from_str::<Value>(&raw) else {
                caught_up = false;
                break;
            };
            if data.get("finish").and_then(Value::as_str).is_none() {
                caught_up = false;
                break;
            }
            let body = text(conn, &message_id);
            if !body.trim().is_empty() && !known.contains(&super::normalize(&body)) {
                let ts = chrono::DateTime::from_timestamp_millis(created).map(|t| t.to_rfc3339());
                let turn = Turn {
                    user: false,
                    text: body,
                    ts,
                    end: seq as u64,
                };
                let meta = SessionMeta {
                    agent: s.profile.clone(),
                    ..SessionMeta::default()
                };
                if tail::post(chat, &room, s, &meta, turn).is_err() {
                    caught_up = false;
                    break;
                }
            }
        }
        t.seq = seq;
        save(dir, &s.id, t);
    }
    chat.mention_pass(&room, caught_up);
}

pub(super) fn capture(chat: &Chat, sessions: &[SessionInfo], allowed: bool) {
    let Some(store) = chat.store.as_ref() else {
        return;
    };
    let mut tails = lock(&chat.opencode_tails);
    if !allowed {
        for (id, t) in tails.drain() {
            if let Some(s) = sessions.iter().find(|s| s.id == id) {
                if t.sent.is_some() {
                    chat.retire_activity(&tail::room_of(chat, s));
                }
            }
        }
        return;
    }
    for s in sessions
        .iter()
        .filter(|s| s.profile.as_deref() == Some("opencode") && s.state.kind != StateKind::Exited)
    {
        let room = tail::room_of(chat, s);
        if room.validate().is_err() {
            continue;
        }
        let Some(conn) = db_path(s).and_then(|p| open(&p)) else {
            continue;
        };
        if !tails.contains_key(&s.id) {
            let saved = load(store.dir(), &s.id).filter(|t| exists(&conn, &t.id, &s.cwd));
            let Some(t) = saved.or_else(|| {
                resolve(&conn, chat, s).map(|id| OpenTail {
                    id,
                    seq: 0,
                    sent: None,
                })
            }) else {
                continue;
            };
            save(store.dir(), &s.id, &t);
            tails.insert(s.id.clone(), t);
        }
        if let Some(t) = tails.get_mut(&s.id) {
            poll(&conn, chat, s, t, store.dir());
        }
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

    fn session(created: u64) -> SessionInfo {
        serde_json::from_value(json!({
            "id":"s_abcdefghij", "name":"OpenCode", "argv":["opencode"],
            "cwd":"/work", "profile":"opencode", "created_ms":created,
            "state":{"kind":"working","since_ms":created,"detail":null},
            "cols":80,"rows":24,"shim_pid":1,"child_pid":2,"no_sandbox":true
        }))
        .unwrap()
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE session_v2(id TEXT, directory TEXT, time_created INTEGER);
            CREATE TABLE session_message(id TEXT, session_id TEXT, seq INTEGER, type TEXT, data TEXT, time_created INTEGER);
            CREATE TABLE session_part(message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, data TEXT, time_created INTEGER);").unwrap();
        c
    }

    #[test]
    fn matching_requires_exact_owner_text_and_rejects_ambiguous_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms();
        let s = session(now - 100);
        chat.post(
            chat.session_room(&s.id),
            Chat::owner(),
            "unique prompt".into(),
            None,
            vec![],
        )
        .unwrap();
        let c = db();
        c.execute(
            "INSERT INTO session_v2 VALUES('ses_one','/work',?1)",
            [now as i64],
        )
        .unwrap();
        c.execute(
            "INSERT INTO session_v2 VALUES('ses_two','/work',?1)",
            [now as i64],
        )
        .unwrap();
        c.execute(
            "INSERT INTO session_message VALUES('msg_one','ses_one',1,'user',?1,?2)",
            params![json!({"text":"unique prompt"}).to_string(), now as i64],
        )
        .unwrap();
        c.execute(
            "INSERT INTO session_message VALUES('msg_two','ses_two',1,'user',?1,?2)",
            params![json!({"text":"different prompt"}).to_string(), now as i64],
        )
        .unwrap();
        assert_eq!(resolve(&c, &chat, &s).as_deref(), Some("ses_one"));
        c.execute(
            "UPDATE session_message SET data=?1 WHERE id='msg_two'",
            [json!({"text":"unique prompt"}).to_string()],
        )
        .unwrap();
        assert_eq!(resolve(&c, &chat, &s), None);
    }

    #[test]
    fn completed_reply_is_posted_once_and_tool_arguments_never_enter_activity() {
        let tmp = tempfile::tempdir().unwrap();
        let chat = Chat::open(tmp.path());
        let now = super::super::now_ms();
        let s = session(now - 100);
        let c = db();
        c.execute(
            "INSERT INTO session_v2 VALUES('ses_one','/work',?1)",
            [now as i64],
        )
        .unwrap();
        c.execute(
            "INSERT INTO session_message VALUES('msg_assistant','ses_one',1,'assistant',?1,?2)",
            params![json!({"finish":"stop"}).to_string(), now as i64],
        )
        .unwrap();
        c.execute(
            "INSERT INTO session_part VALUES('msg_assistant','ses_one',1,'text',?1,?2)",
            params![
                json!({"type":"text","text":"reply from OpenCode"}).to_string(),
                now as i64
            ],
        )
        .unwrap();
        c.execute("INSERT INTO session_part VALUES('msg_assistant','ses_one',2,'tool',?1,?2)", params![json!({"type":"tool","tool":"bash","state":{"status":"completed","input":{"command":"SECRET_ARG"},"output":"SECRET_OUTPUT"}}).to_string(), now as i64]).unwrap();
        let event = activity(&c, "ses_one", &s, &chat.session_room(&s.id));
        let encoded = serde_json::to_string(&event).unwrap();
        assert!(encoded.contains("bash"));
        assert!(!encoded.contains("SECRET_ARG") && !encoded.contains("SECRET_OUTPUT"));
        let mut t = OpenTail {
            id: "ses_one".into(),
            seq: 0,
            sent: None,
        };
        poll(&c, &chat, &s, &mut t, tmp.path());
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
}
