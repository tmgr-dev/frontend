use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use tauri::Runtime;

use super::{blocking, is_manager_label};

pub const MAX_AUDIT_ENTRIES: usize = 200;
const MAX_TAIL_BYTES: u64 = 512 * 1024;
const MGR_RPC_AUDIT_FILE: &str = "mgr-rpc-audit.jsonl";
const RUNNER_LOG_FILE: &str = "runner.log";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct AuditEntryOut {
  pub ts_ms: u64,
  pub action: String,
  pub detail: String,
  pub needs_approval: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub actor: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub source: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub outcome: Option<String>,
}

#[derive(serde::Deserialize)]
struct RpcAuditLine {
  ts_ms: u64,
  #[serde(default)]
  from: String,
  #[serde(default)]
  op: Option<String>,
  #[serde(default)]
  session: Option<String>,
  #[serde(default)]
  card_id: Option<String>,
  #[serde(default)]
  outcome: String,
}

#[cfg(unix)]
fn default_runner_dir() -> Option<PathBuf> {
  tmgr_ipc::dirs::runner_dir().ok()
}

#[cfg(not(unix))]
fn default_runner_dir() -> Option<PathBuf> {
  std::env::var_os("TMGR_RUNNER_DIR")
    .filter(|v| !v.is_empty())
    .map(PathBuf::from)
}

fn sanitize_token(raw: &str, max_len: usize) -> String {
  raw
    .chars()
    .filter(|c| !c.is_control())
    .take(max_len)
    .collect::<String>()
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}

fn cmd_basename(raw: &str) -> String {
  let clean = sanitize_token(raw, 256);
  let base = clean.rsplit(['/', '\\']).next().unwrap_or(&clean);
  sanitize_token(base, 48)
}

fn read_tail_lines(path: &Path) -> Vec<String> {
  let Ok(meta) = fs::symlink_metadata(path) else {
    return Vec::new();
  };
  if meta.file_type().is_symlink() || !meta.is_file() {
    return Vec::new();
  }
  let Ok(mut file) = File::open(path) else {
    return Vec::new();
  };
  let len = meta.len();
  let truncated = len > MAX_TAIL_BYTES;
  if truncated && file.seek(SeekFrom::Start(len - MAX_TAIL_BYTES)).is_err() {
    return Vec::new();
  }
  let mut buf = Vec::with_capacity(len.min(MAX_TAIL_BYTES) as usize);
  if file.take(MAX_TAIL_BYTES).read_to_end(&mut buf).is_err() {
    return Vec::new();
  }
  let text = String::from_utf8_lossy(&buf);
  let mut lines = text.lines();
  if truncated {
    let _ = lines.next();
  }
  lines.map(str::to_owned).collect()
}

fn rotated_path(path: &Path) -> PathBuf {
  let mut os = path.as_os_str().to_os_string();
  os.push(".1");
  PathBuf::from(os)
}

fn parse_rpc_line(line: &str) -> Option<AuditEntryOut> {
  let trimmed = line.trim();
  if trimmed.is_empty() {
    return None;
  }
  let rec: RpcAuditLine = serde_json::from_str(trimmed).ok()?;
  let op = rec
    .op
    .as_deref()
    .map(|s| sanitize_token(s, 48))
    .filter(|s| !s.is_empty());
  let from = sanitize_token(&rec.from, 64);
  let outcome = sanitize_token(&rec.outcome, 48);
  let session = rec
    .session
    .as_deref()
    .map(|s| sanitize_token(s, 48))
    .filter(|s| !s.is_empty());
  let card_id = rec
    .card_id
    .as_deref()
    .map(|s| sanitize_token(s, 48))
    .filter(|s| !s.is_empty());

  let action = match op.as_deref() {
    Some(o) => format!("rpc:{o}"),
    None => "rpc".to_owned(),
  };
  let needs_approval = card_id.is_some()
    || matches!(
      op.as_deref(),
      Some("spawn" | "spawn_challenge" | "resume_challenge" | "switch" | "switch_challenge")
    );

  let mut parts = Vec::new();
  if !from.is_empty() {
    parts.push(format!("from {from}"));
  }
  if let Some(s) = &session {
    parts.push(format!("session {s}"));
  }
  if let Some(c) = &card_id {
    parts.push(format!("card {c}"));
  }
  if !outcome.is_empty() {
    parts.push(outcome.clone());
  }

  Some(AuditEntryOut {
    ts_ms: rec.ts_ms,
    action,
    detail: parts.join(" \u{00b7} "),
    needs_approval,
    actor: (!from.is_empty()).then_some(from),
    source: Some("rpc".to_owned()),
    outcome: (!outcome.is_empty()).then_some(outcome),
  })
}

fn parse_audit_kv(rest: &str) -> (Option<String>, Option<String>) {
  let mut actor = None;
  let mut reason = None;
  for token in rest.split_whitespace() {
    if let Some(v) = token.strip_prefix("actor=") {
      let clean = sanitize_token(v, 64);
      if !clean.is_empty() {
        actor = Some(clean);
      }
    } else if let Some(v) = token.strip_prefix("reason=") {
      let clean = sanitize_token(v, 64);
      if !clean.is_empty() {
        reason = Some(clean);
      }
    }
  }
  (actor, reason)
}

fn join_parts(parts: &[Option<String>]) -> String {
  parts
    .iter()
    .filter_map(|p| p.as_deref())
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" \u{00b7} ")
}

fn parse_runner_log_line(line: &str) -> Option<AuditEntryOut> {
  let (ts_str, rest) = line.trim().split_once(' ')?;
  let dt = chrono::DateTime::parse_from_rfc3339(ts_str).ok()?;
  let ts_ms = u64::try_from(dt.timestamp_millis()).ok()?;
  let rest = rest.trim();

  if let Some(after) = rest.strip_prefix("runner ") {
    if after.starts_with("stopped") {
      let (actor, reason) = parse_audit_kv(rest);
      let detail = reason.clone().unwrap_or_else(|| "shutdown".to_owned());
      return Some(AuditEntryOut {
        ts_ms,
        action: "runner.stopped".to_owned(),
        detail,
        needs_approval: false,
        actor,
        source: Some("runner".to_owned()),
        outcome: Some("stopped".to_owned()),
      });
    }
    let mut parts = after.split_whitespace();
    let version = parts.next().map(|v| sanitize_token(v, 32))?;
    if parts.next() == Some("starting") {
      let (actor, reason) = parse_audit_kv(rest);
      let detail = join_parts(&[Some(format!("v{version}")), reason]);
      return Some(AuditEntryOut {
        ts_ms,
        action: "runner.start".to_owned(),
        detail,
        needs_approval: false,
        actor,
        source: Some("runner".to_owned()),
        outcome: Some("ok".to_owned()),
      });
    }
    return None;
  }

  if rest == "stop requested" || rest.starts_with("stop requested ") {
    let (actor, reason) = parse_audit_kv(rest);
    let detail = reason.clone().unwrap_or_else(|| "stop requested".to_owned());
    return Some(AuditEntryOut {
      ts_ms,
      action: "runner.stop_requested".to_owned(),
      detail,
      needs_approval: false,
      actor,
      source: Some("runner".to_owned()),
      outcome: Some("requested".to_owned()),
    });
  }

  if let Some(after) = rest.strip_prefix("chat relay: dropped a message (") {
    let reason = after
      .strip_suffix(')')
      .map(|s| sanitize_token(s, 100))
      .filter(|s| !s.is_empty())
      .unwrap_or_else(|| "dropped".to_owned());
    return Some(AuditEntryOut {
      ts_ms,
      action: "relay.dropped".to_owned(),
      detail: reason,
      needs_approval: false,
      actor: Some("chat-relay".to_owned()),
      source: Some("runner".to_owned()),
      outcome: Some("dropped".to_owned()),
    });
  }

  let after_session = rest.strip_prefix("session ")?;
  let tokens: Vec<&str> = after_session.split_whitespace().collect();
  if tokens.len() < 2 {
    return None;
  }
  let sid = sanitize_token(tokens[0], 48);
  if sid.is_empty() {
    return None;
  }
  let (actor, reason) = parse_audit_kv(rest);

  match tokens[1] {
    "created:" => {
      let cmd = tokens
        .get(2)
        .filter(|t| !t.starts_with("actor=") && !t.starts_with("reason="))
        .map(|t| cmd_basename(t))
        .filter(|s| !s.is_empty());
      let subject = match cmd {
        Some(c) => format!("{sid} ({c})"),
        None => sid,
      };
      let needs_approval = reason.as_deref() == Some("manager-spawn");
      Some(AuditEntryOut {
        ts_ms,
        action: "session.created".to_owned(),
        detail: join_parts(&[Some(subject), reason]),
        needs_approval,
        actor,
        source: Some("runner".to_owned()),
        outcome: Some("ok".to_owned()),
      })
    }
    "exited" => {
      let outcome = reason.clone().or_else(|| Some("exited".to_owned()));
      Some(AuditEntryOut {
        ts_ms,
        action: "session.exited".to_owned(),
        detail: join_parts(&[Some(sid), reason]),
        needs_approval: false,
        actor,
        source: Some("runner".to_owned()),
        outcome,
      })
    }
    "signal" => {
      let sig = tokens.get(2).map(|s| sanitize_token(s, 24)).filter(|s| !s.is_empty());
      let subject = match sig {
        Some(s) => format!("{sid} ({s})"),
        None => sid,
      };
      Some(AuditEntryOut {
        ts_ms,
        action: "session.signal".to_owned(),
        detail: join_parts(&[Some(subject), reason]),
        needs_approval: false,
        actor,
        source: Some("runner".to_owned()),
        outcome: Some("signaled".to_owned()),
      })
    }
    "restored" if tokens.get(2) == Some(&"as") => {
      let new_id = tokens.get(3).map(|s| sanitize_token(s, 48))?;
      Some(AuditEntryOut {
        ts_ms,
        action: "session.restored".to_owned(),
        detail: join_parts(&[Some(format!("{sid} \u{2192} {new_id}")), reason]),
        needs_approval: false,
        actor,
        source: Some("runner".to_owned()),
        outcome: Some("ok".to_owned()),
      })
    }
    "resumed" if tokens.get(2) == Some(&"as") => {
      let new_id = tokens.get(3).map(|s| sanitize_token(s, 48))?;
      Some(AuditEntryOut {
        ts_ms,
        action: "session.resumed".to_owned(),
        detail: join_parts(&[Some(format!("{sid} \u{2192} {new_id}")), reason]),
        needs_approval: false,
        actor,
        source: Some("runner".to_owned()),
        outcome: Some("ok".to_owned()),
      })
    }
    "forked" if tokens.get(2) == Some(&"from") => {
      let old_id = tokens.get(3).map(|s| sanitize_token(s, 48))?;
      Some(AuditEntryOut {
        ts_ms,
        action: "session.forked".to_owned(),
        detail: join_parts(&[Some(format!("{old_id} \u{2192} {sid}")), reason]),
        needs_approval: false,
        actor,
        source: Some("runner".to_owned()),
        outcome: Some("ok".to_owned()),
      })
    }
    "switched" if tokens.get(2) == Some(&"to") => {
      let new_id = tokens.get(3).map(|s| sanitize_token(s, 48))?;
      Some(AuditEntryOut {
        ts_ms,
        action: "session.switched".to_owned(),
        detail: join_parts(&[Some(format!("{sid} \u{2192} {new_id}")), reason]),
        needs_approval: false,
        actor,
        source: Some("runner".to_owned()),
        outcome: Some("ok".to_owned()),
      })
    }
    "removed" => Some(AuditEntryOut {
      ts_ms,
      action: "session.removed".to_owned(),
      detail: join_parts(&[Some(sid), reason]),
      needs_approval: false,
      actor,
      source: Some("runner".to_owned()),
      outcome: Some("ok".to_owned()),
    }),
    "adopted" => Some(AuditEntryOut {
      ts_ms,
      action: "session.adopted".to_owned(),
      detail: join_parts(&[Some(sid), reason]),
      needs_approval: false,
      actor,
      source: Some("runner".to_owned()),
      outcome: Some("ok".to_owned()),
    }),
    _ => None,
  }
}

fn load_source_entries(
  path: &Path,
  limit: usize,
  parse: fn(&str) -> Option<AuditEntryOut>,
) -> Vec<AuditEntryOut> {
  let mut current: Vec<AuditEntryOut> = read_tail_lines(path).iter().filter_map(|l| parse(l)).collect();
  if current.len() < limit {
    let mut older: Vec<AuditEntryOut> = read_tail_lines(&rotated_path(path))
      .iter()
      .filter_map(|l| parse(l))
      .collect();
    older.append(&mut current);
    current = older;
  }
  current
}

pub fn load_audit_entries(runner_dir: &Path, limit: usize) -> Vec<AuditEntryOut> {
  if limit == 0 {
    return Vec::new();
  }
  let mut combined: Vec<(usize, AuditEntryOut)> = Vec::new();
  let mut seq = 0usize;

  for entry in load_source_entries(&runner_dir.join(MGR_RPC_AUDIT_FILE), limit, parse_rpc_line) {
    combined.push((seq, entry));
    seq += 1;
  }
  for entry in load_source_entries(&runner_dir.join(RUNNER_LOG_FILE), limit, parse_runner_log_line) {
    combined.push((seq, entry));
    seq += 1;
  }

  combined.sort_by(|(seq_a, a), (seq_b, b)| b.ts_ms.cmp(&a.ts_ms).then_with(|| seq_b.cmp(seq_a)));
  combined.into_iter().take(limit).map(|(_, entry)| entry).collect()
}

#[tauri::command]
pub async fn manager_audit<R: Runtime>(window: tauri::Webview<R>) -> Result<Vec<AuditEntryOut>, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  blocking(|| {
    let Some(dir) = default_runner_dir() else {
      return Ok(Vec::new());
    };
    Ok(load_audit_entries(&dir, MAX_AUDIT_ENTRIES))
  })
  .await
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  #[test]
  fn missing_files_return_empty_vec() {
    let dir = tempfile::tempdir().unwrap();
    assert!(load_audit_entries(dir.path(), MAX_AUDIT_ENTRIES).is_empty());
  }

  #[test]
  fn parses_mgr_rpc_audit_jsonl_and_skips_malformed_lines() {
    let dir = tempfile::tempdir().unwrap();
    let content = [
      r#"{"ts_ms":1700000001000,"from":"mx_peer_1","rpc":"r1","op":"send","session":"s_abc123","outcome":"ok"}"#,
      "not json at all",
      r#"{"missing_ts":true}"#,
      r#"{"ts_ms":1700000005000,"from":"mx_peer_2","rpc":"r2","op":"spawn","session":"s_def456","card_id":"c_1234","outcome":"ok"}"#,
      r#"{"ts_ms":1700000003000,"from":"mx_stranger","rpc":null,"op":null,"session":null,"outcome":"not_allowed"}"#,
    ]
    .join("\n");
    fs::write(dir.path().join(MGR_RPC_AUDIT_FILE), content).unwrap();

    let entries = load_audit_entries(dir.path(), MAX_AUDIT_ENTRIES);
    assert_eq!(entries.len(), 3);

    assert_eq!(entries[0].ts_ms, 1700000005000);
    assert_eq!(entries[0].action, "rpc:spawn");
    assert!(entries[0].needs_approval);
    assert_eq!(entries[0].actor.as_deref(), Some("mx_peer_2"));
    assert_eq!(entries[0].source.as_deref(), Some("rpc"));
    assert_eq!(entries[0].outcome.as_deref(), Some("ok"));
    assert!(entries[0].detail.contains("from mx_peer_2"));
    assert!(entries[0].detail.contains("card c_1234"));

    assert_eq!(entries[1].ts_ms, 1700000003000);
    assert_eq!(entries[1].action, "rpc");
    assert!(!entries[1].needs_approval);
    assert_eq!(entries[1].outcome.as_deref(), Some("not_allowed"));

    assert_eq!(entries[2].ts_ms, 1700000001000);
    assert_eq!(entries[2].action, "rpc:send");
    assert!(!entries[2].needs_approval);
  }

  #[test]
  fn parses_runner_log_lifecycle_lines_and_ignores_noise() {
    let dir = tempfile::tempdir().unwrap();
    let content = [
      "2026-12-19T09:15:00Z runner 0.9.354 starting actor=daemon reason=startup",
      "2026-12-19T09:15:05Z session s_1111111111 created: /usr/local/bin/claude actor=manager reason=manager-spawn",
      "2026-12-19T09:15:10Z session s_1111111111: some noisy debug line with SECRET_TOKEN=abc",
      "2026-12-19T09:15:15Z session s_1111111111 resumed as s_2222222222 (claude) actor=desktop reason=resume",
      "2026-12-19T09:15:20Z chat relay: dropped a message (rate limited)",
      "2026-12-19T09:15:25Z session s_2222222222 exited code=Some(0) signal=None actor=shim reason=exited(code=0)",
      "2026-12-19T09:15:28Z stop requested actor=cli:self-update reason=self-update",
      "2026-12-19T09:15:30Z runner stopped actor=cli:self-update reason=self-update",
      "garbage line without timestamp",
    ]
    .join("\n");
    fs::write(dir.path().join(RUNNER_LOG_FILE), content).unwrap();

    let entries = load_audit_entries(dir.path(), MAX_AUDIT_ENTRIES);
    assert_eq!(entries.len(), 7);
    assert!(entries.iter().all(|e| !e.detail.contains("SECRET_TOKEN")));

    assert_eq!(entries[0].action, "runner.stopped");
    assert_eq!(entries[0].actor.as_deref(), Some("cli:self-update"));
    assert_eq!(entries[1].action, "runner.stop_requested");
    assert_eq!(entries[2].action, "session.exited");
    assert_eq!(entries[2].outcome.as_deref(), Some("exited(code=0)"));
    assert_eq!(entries[3].action, "relay.dropped");
    assert_eq!(entries[3].detail, "rate limited");
    assert_eq!(entries[4].action, "session.resumed");
    assert!(entries[4].detail.contains("s_1111111111 \u{2192} s_2222222222"));
    assert_eq!(entries[5].action, "session.created");
    assert!(entries[5].needs_approval);
    assert!(entries[5].detail.contains("(claude)"));
    assert!(!entries[5].detail.contains("/usr/local/bin/"));
    assert_eq!(entries[6].action, "runner.start");
    assert_eq!(entries[6].detail, "v0.9.354 \u{00b7} startup");
  }

  #[test]
  fn merges_sources_newest_first_and_caps_at_limit() {
    let dir = tempfile::tempdir().unwrap();
    let mut rpc_lines = Vec::new();
    for i in 0..150u64 {
      rpc_lines.push(format!(
        r#"{{"ts_ms":{},"from":"mx_peer","rpc":"r{i}","op":"list","session":null,"outcome":"ok"}}"#,
        1_700_000_000_000 + i * 2000
      ));
    }
    fs::write(dir.path().join(MGR_RPC_AUDIT_FILE), rpc_lines.join("\n")).unwrap();

    let mut runner_lines = Vec::new();
    for i in 0..150u64 {
      let ts = chrono::DateTime::from_timestamp_millis((1_700_000_001_000 + i * 2000) as i64)
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ");
      runner_lines.push(format!("{ts} runner 0.9.354 starting actor=daemon reason=boot{i}"));
    }
    fs::write(dir.path().join(RUNNER_LOG_FILE), runner_lines.join("\n")).unwrap();

    let entries = load_audit_entries(dir.path(), MAX_AUDIT_ENTRIES);
    assert_eq!(entries.len(), MAX_AUDIT_ENTRIES);
    assert!(entries.windows(2).all(|w| w[0].ts_ms >= w[1].ts_ms));
    assert_eq!(entries[0].ts_ms, 1_700_000_001_000 + 149 * 2000);
    assert_eq!(entries[0].source.as_deref(), Some("runner"));
    assert_eq!(entries[1].ts_ms, 1_700_000_000_000 + 149 * 2000);
    assert_eq!(entries[1].source.as_deref(), Some("rpc"));
  }

  #[test]
  fn falls_back_to_rotated_file_when_current_has_few_entries() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
      dir.path().join(format!("{MGR_RPC_AUDIT_FILE}.1")),
      r#"{"ts_ms":1000,"from":"mx_old","rpc":"r0","op":"read","session":"s_old","outcome":"ok"}"#,
    )
    .unwrap();
    fs::write(
      dir.path().join(MGR_RPC_AUDIT_FILE),
      r#"{"ts_ms":2000,"from":"mx_new","rpc":"r1","op":"send","session":"s_new","outcome":"ok"}"#,
    )
    .unwrap();

    let entries = load_audit_entries(dir.path(), 10);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].ts_ms, 2000);
    assert_eq!(entries[1].ts_ms, 1000);
  }
}
