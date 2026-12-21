use chrono::DateTime;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_DEPTH: usize = 4;
const MAX_NODES: usize = 50;
const TAIL_READ_BYTES: u64 = 2 * 1024 * 1024;
const CHILD_TAIL_BYTES: u64 = 256 * 1024;
const RUNNING_WINDOW_MS: i64 = 60_000;
const STALE_RUNNING_MS: i64 = 10 * 60 * 1000;
const MAX_SUMMARY_CHARS: usize = 160;
const MAX_WALK_ENTRIES: usize = 2048;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubagentNode {
  pub id: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub parent_id: Option<String>,
  pub role: String,
  pub agent: String,
  pub status: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub model: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub started_at_ms: Option<i64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub last_step_ms: Option<i64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub last_summary: Option<String>,
}

#[derive(Deserialize)]
struct SavedTail {
  path: PathBuf,
}

#[derive(Deserialize)]
struct SavedOpenCode {
  id: String,
}

#[derive(Deserialize, Default)]
struct SessionMetaFile {
  #[serde(default)]
  profile: Option<String>,
  #[serde(default)]
  agent: Option<String>,
  #[serde(default)]
  argv: Vec<String>,
  #[serde(default)]
  cwd: Option<String>,
  #[serde(default)]
  conversation_id: Option<String>,
  #[serde(default)]
  no_sandbox: Option<bool>,
}

#[cfg(unix)]
fn runner_dir() -> Option<PathBuf> {
  tmgr_ipc::dirs::runner_dir().ok()
}

#[cfg(not(unix))]
fn runner_dir() -> Option<PathBuf> {
  None
}

#[cfg(unix)]
fn homes_dir() -> Option<PathBuf> {
  tmgr_ipc::dirs::homes_dir().ok()
}

#[cfg(not(unix))]
fn homes_dir() -> Option<PathBuf> {
  None
}

pub fn inspect_session_subagents(session: &str) -> Vec<SubagentNode> {
  if !valid_session_key(session) {
    return Vec::new();
  }
  let rdir = runner_dir();
  let hdir = homes_dir();
  let home = user_home_dir();
  inspect_session_in(session, rdir.as_deref(), hdir.as_deref(), home.as_deref(), now_ms())
}

pub fn inspect_session_in(
  session: &str,
  runner_dir: Option<&Path>,
  homes_dir: Option<&Path>,
  home: Option<&Path>,
  now: i64,
) -> Vec<SubagentNode> {
  if !valid_session_key(session) {
    return Vec::new();
  }

  let mut nodes = Vec::new();

  if let Some(rdir) = runner_dir {
    let chat_dir = rdir.join("chat");

    if let Some(saved) = read_json::<SavedTail>(&chat_dir.join(format!("agy-tail-{session}.json"))) {
      let path = prefer_compact_agy_transcript(&saved.path);
      if let Some(brain_dir) = agy_brain_dir_from_transcript(&path).or_else(|| home.map(default_agy_brain_dir)) {
        nodes = parse_agy_tree(&path, &brain_dir, now);
        if !nodes.is_empty() {
          return finalize_nodes(nodes);
        }
      }
    }

    if let Some(saved) = read_json::<SavedTail>(&chat_dir.join(format!("tail-{session}.json"))) {
      if is_codex_path(&saved.path) {
        nodes = parse_codex_rollout(&saved.path, now);
      } else {
        nodes = parse_claude_transcript(&saved.path, now);
      }
      if !nodes.is_empty() {
        return finalize_nodes(nodes);
      }
    }

    if let Some(saved) = read_json::<SavedOpenCode>(&chat_dir.join(format!("opencode-tail-{session}.json"))) {
      let eff_home = effective_home_for_session(session, rdir, homes_dir, home);
      if let Some(h) = eff_home.as_deref() {
        let db = h.join(".local").join("share").join("opencode").join("opencode.db");
        nodes = parse_opencode_subagents(&db, &saved.id, now);
        if !nodes.is_empty() {
          return finalize_nodes(nodes);
        }
      }
    }

    if let Some(meta) = read_json::<SessionMetaFile>(&rdir.join("sessions").join(session).join("meta.json")) {
      let eff_home = if meta.no_sandbox == Some(false) {
        homes_dir.map(|d| d.join(session)).filter(|p| p.is_dir()).or_else(|| home.map(Path::to_path_buf))
      } else {
        home.map(Path::to_path_buf)
      };
      if let Some(h) = eff_home.as_deref() {
        let runtime = detect_runtime(&meta);
        match runtime.as_deref() {
          Some("agy") => {
            if let Some(conv_id) = meta.conversation_id.as_deref().filter(|id| valid_conv_id(id)) {
              let brain = default_agy_brain_dir(h);
              if let Some(p) = agy_transcript_for_id(&brain, conv_id) {
                nodes = parse_agy_tree(&p, &brain, now);
              }
            }
          }
          Some("claude") => {
            if let Some(conv_id) = meta.conversation_id.as_deref().filter(|id| valid_conv_id(id)) {
              if let Some(p) = locate_claude_transcript(h, conv_id, meta.cwd.as_deref()) {
                nodes = parse_claude_transcript(&p, now);
              }
            }
          }
          Some("codex") => {
            if let Some(conv_id) = meta.conversation_id.as_deref().filter(|id| valid_conv_id(id)) {
              if let Some(p) = locate_codex_rollout(h, conv_id) {
                nodes = parse_codex_rollout(&p, now);
              }
            }
          }
          Some("opencode") => {
            if let Some(conv_id) = meta.conversation_id.as_deref().filter(|id| valid_conv_id(id)) {
              let db = h.join(".local").join("share").join("opencode").join("opencode.db");
              nodes = parse_opencode_subagents(&db, conv_id, now);
            }
          }
          _ => {}
        }
        if !nodes.is_empty() {
          return finalize_nodes(nodes);
        }
      }
    }
  }

  if let Some(h) = home {
    let brain = default_agy_brain_dir(h);
    if valid_conv_id(session) {
      if let Some(p) = agy_transcript_for_id(&brain, session) {
        nodes = parse_agy_tree(&p, &brain, now);
      }
    }
  }

  finalize_nodes(nodes)
}

fn valid_session_key(s: &str) -> bool {
  !s.is_empty()
    && s.len() <= 128
    && !s.contains("..")
    && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn valid_conv_id(s: &str) -> bool {
  !s.is_empty()
    && s.len() <= 128
    && !s.contains("..")
    && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn user_home_dir() -> Option<PathBuf> {
  std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

fn effective_home_for_session(
  session: &str,
  runner_dir: &Path,
  homes_dir: Option<&Path>,
  home: Option<&Path>,
) -> Option<PathBuf> {
  if let Some(meta) = read_json::<SessionMetaFile>(&runner_dir.join("sessions").join(session).join("meta.json")) {
    if meta.no_sandbox == Some(false) {
      if let Some(jailed) = homes_dir.map(|d| d.join(session)).filter(|p| p.is_dir()) {
        return Some(jailed);
      }
    }
  }
  home.map(Path::to_path_buf)
}

fn detect_runtime(meta: &SessionMetaFile) -> Option<String> {
  let raw = meta
    .profile
    .as_deref()
    .or(meta.agent.as_deref())
    .or_else(|| meta.argv.first().and_then(|a| Path::new(a).file_name()?.to_str()))?;
  match raw {
    "agy" => Some("agy".into()),
    "claude" | "claude-code" => Some("claude".into()),
    "codex" | "codex.js" => Some("codex".into()),
    "opencode" => Some("opencode".into()),
    _ => None,
  }
}

fn is_codex_path(path: &Path) -> bool {
  let file_match = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-"));
  file_match || path.components().any(|c| c.as_os_str() == ".codex")
}

fn default_agy_brain_dir(home: &Path) -> PathBuf {
  home.join(".gemini").join("antigravity-cli").join("brain")
}

fn agy_brain_dir_from_transcript(path: &Path) -> Option<PathBuf> {
  // .../<brain>/<conv_id>/.system_generated/logs/transcript*.jsonl
  let logs = path.parent()?;
  let sysgen = logs.parent()?;
  let conv = sysgen.parent()?;
  let brain = conv.parent()?;
  if logs.file_name().and_then(|n| n.to_str()) == Some("logs")
    && sysgen.file_name().and_then(|n| n.to_str()) == Some(".system_generated")
  {
    Some(brain.to_path_buf())
  } else {
    None
  }
}

fn prefer_compact_agy_transcript(path: &Path) -> PathBuf {
  if path.file_name().and_then(|n| n.to_str()) == Some("transcript_full.jsonl") {
    let compact = path.with_file_name("transcript.jsonl");
    if is_regular_file(&compact) {
      return compact;
    }
  }
  path.to_path_buf()
}

fn agy_transcript_for_id(brain_dir: &Path, conv_id: &str) -> Option<PathBuf> {
  if !valid_conv_id(conv_id) {
    return None;
  }
  let logs = brain_dir.join(conv_id).join(".system_generated").join("logs");
  let compact = logs.join("transcript.jsonl");
  if is_regular_file(&compact) {
    return Some(compact);
  }
  let full = logs.join("transcript_full.jsonl");
  if is_regular_file(&full) {
    return Some(full);
  }
  None
}

fn is_regular_file(path: &Path) -> bool {
  fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
  if !is_regular_file(path) {
    return None;
  }
  let bytes = fs::read(path).ok()?;
  serde_json::from_slice(&bytes).ok()
}

fn read_tail_lines(path: &Path, max_bytes: u64) -> Option<Vec<String>> {
  if !is_regular_file(path) {
    return None;
  }
  let mut file = File::open(path).ok()?;
  let len = file.metadata().ok()?.len();
  let start = len.saturating_sub(max_bytes);
  if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
    return None;
  }
  let mut buf = Vec::new();
  file.take(max_bytes).read_to_end(&mut buf).ok()?;
  let text = String::from_utf8_lossy(&buf);
  let mut lines = text.lines();
  if start > 0 {
    // Drop partial first line when seeking into the middle of a file.
    lines.next();
  }
  Some(lines.map(str::to_owned).collect())
}

fn file_mtime_ms(path: &Path) -> Option<i64> {
  let modified = fs::symlink_metadata(path).ok()?.modified().ok()?;
  system_time_ms(modified)
}

fn system_time_ms(t: SystemTime) -> Option<i64> {
  let d = t.duration_since(UNIX_EPOCH).ok()?;
  i64::try_from(d.as_millis()).ok()
}

fn now_ms() -> i64 {
  system_time_ms(SystemTime::now()).unwrap_or(0)
}

fn parse_rfc3339_ms(raw: &str) -> Option<i64> {
  DateTime::parse_from_rfc3339(raw).ok().map(|dt| dt.timestamp_millis())
}

fn unwrap_json_str(val: &Value) -> Option<String> {
  let s = val.as_str()?.trim();
  if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
    if let Ok(inner) = serde_json::from_str::<String>(s) {
      return Some(inner);
    }
  }
  Some(s.to_owned())
}

fn unwrap_json_str_list(val: &Value) -> Vec<String> {
  if let Some(arr) = val.as_array() {
    return arr.iter().filter_map(unwrap_json_str).filter(|s| !s.is_empty()).collect();
  }
  if let Some(s) = val.as_str() {
    if let Ok(arr) = serde_json::from_str::<Vec<String>>(s) {
      return arr.into_iter().filter(|x| !x.is_empty()).collect();
    }
  }
  Vec::new()
}

fn sanitize_summary(raw: &str) -> Option<String> {
  let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
  let trimmed = collapsed.trim();
  if trimmed.is_empty() {
    return None;
  }
  if trimmed.chars().count() <= MAX_SUMMARY_CHARS {
    return Some(trimmed.to_owned());
  }
  let clipped: String = trimmed.chars().take(MAX_SUMMARY_CHARS - 1).collect();
  Some(format!("{clipped}…"))
}

// ---------------------------------------------------------------------------
// 1. Antigravity (agy)
// ---------------------------------------------------------------------------

struct PendingAgyInvoke {
  role: String,
  model: Option<String>,
  started_at_ms: Option<i64>,
}

struct AgyChildTailInfo {
  model: Option<String>,
  last_step_ms: Option<i64>,
  last_summary: Option<String>,
  is_error: bool,
}

pub fn parse_agy_tree(transcript: &Path, brain_dir: &Path, now: i64) -> Vec<SubagentNode> {
  let mut out = Vec::new();
  let mut visited = HashSet::new();
  if let Some(root_id) = transcript
    .parent()
    .and_then(|p| p.parent())
    .and_then(|p| p.parent())
    .and_then(|p| p.file_name())
    .and_then(|n| n.to_str())
  {
    visited.insert(root_id.to_owned());
  }
  parse_agy_recursive(transcript, brain_dir, None, 0, now, &mut visited, &mut out);
  out
}

fn parse_agy_recursive(
  transcript: &Path,
  brain_dir: &Path,
  parent_id: Option<&str>,
  depth: usize,
  now: i64,
  visited: &mut HashSet<String>,
  out: &mut Vec<SubagentNode>,
) {
  if depth >= MAX_DEPTH || out.len() >= MAX_NODES * 2 {
    return;
  }
  let Some(lines) = read_tail_lines(transcript, TAIL_READ_BYTES) else {
    return;
  };

  let mut current_model: Option<String> = None;
  let mut pending: VecDeque<PendingAgyInvoke> = VecDeque::new();
  let mut children: Vec<(String, String, Option<String>, Option<i64>)> = Vec::new();
  let mut child_idx: HashMap<String, usize> = HashMap::new();
  let mut killed: HashSet<String> = HashSet::new();
  let mut swarm_nodes: Vec<SubagentNode> = Vec::new();
  let mut swarm_idx: HashMap<String, usize> = HashMap::new();

  for line in &lines {
    if !line.contains("invoke_subagent")
      && !line.contains("manage_subagents")
      && !line.contains("conversationId")
      && !line.contains("\"swarm\"")
      && !line.contains("\"model\"")
    {
      continue;
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else {
      continue;
    };
    let step_ts = v.get("created_at").and_then(Value::as_str).and_then(parse_rfc3339_ms);
    if let Some(m) = v.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()) {
      current_model = Some(m.to_owned());
    }

    if let Some(calls) = v.get("tool_calls").and_then(Value::as_array) {
      for tc in calls {
        let name = tc.get("name").and_then(Value::as_str).unwrap_or("");
        let args = tc.get("args").unwrap_or(&Value::Null);
        match name {
          "invoke_subagent" => {
            let role = args
              .get("Role")
              .and_then(unwrap_json_str)
              .filter(|s| !s.is_empty())
              .or_else(|| args.get("TypeName").and_then(unwrap_json_str).filter(|s| !s.is_empty()))
              .unwrap_or_else(|| "Subagent".to_owned());
            let raw_model = args.get("Model").and_then(unwrap_json_str).filter(|s| !s.is_empty());
            let model = match raw_model.as_deref() {
              None | Some("inherit") => current_model.clone(),
              Some(m) => Some(m.to_owned()),
            };
            pending.push_back(PendingAgyInvoke { role, model, started_at_ms: step_ts });
          }
          "manage_subagents" => {
            let action = args.get("Action").and_then(unwrap_json_str).unwrap_or_default();
            if action == "kill" {
              if let Some(ids) = args.get("ConversationIds") {
                for id in unwrap_json_str_list(ids) {
                  killed.insert(id);
                }
              }
            } else if action == "kill_all" {
              for (id, _, _, _) in &children {
                killed.insert(id.clone());
              }
            }
          }
          "swarm" => {
            let action = args.get("action").and_then(unwrap_json_str).unwrap_or_default();
            let base = args.get("name").and_then(unwrap_json_str).filter(|s| !s.is_empty());
            if action == "add" {
              if let Some(base_name) = base {
                let raw_model = args.get("model").and_then(unwrap_json_str).filter(|s| !s.is_empty());
                let model = raw_model.or_else(|| current_model.clone());
                let tasks_len = args.get("tasks").map(unwrap_json_str_list).map(|t| t.len()).unwrap_or(0);
                let count = if tasks_len > 1 {
                  tasks_len
                } else {
                  args
                    .get("n")
                    .and_then(|v| v.as_u64().or_else(|| unwrap_json_str(v).and_then(|s| s.parse().ok())))
                    .unwrap_or(1) as usize
                };
                let names: Vec<String> = if count > 1 {
                  (1..=count.min(16)).map(|k| format!("{base_name}-{k}")).collect()
                } else {
                  vec![base_name]
                };
                let status = if step_ts.is_some_and(|ts| now - ts <= RUNNING_WINDOW_MS) {
                  "running"
                } else {
                  "idle"
                };
                for wname in names {
                  let wid = format!("swarm:{wname}");
                  let node = SubagentNode {
                    id: wid.clone(),
                    parent_id: parent_id.map(str::to_owned),
                    role: wname,
                    agent: "agy".to_owned(),
                    status: status.to_owned(),
                    model: model.clone(),
                    started_at_ms: step_ts,
                    last_step_ms: step_ts,
                    last_summary: None,
                  };
                  if let Some(&idx) = swarm_idx.get(&wid) {
                    swarm_nodes[idx] = node;
                  } else {
                    swarm_idx.insert(wid, swarm_nodes.len());
                    swarm_nodes.push(node);
                  }
                }
              }
            } else if action == "kill" {
              if let Some(base_name) = base {
                let exact = format!("swarm:{base_name}");
                let prefix = format!("swarm:{base_name}-");
                for node in &mut swarm_nodes {
                  if node.id == exact || node.id.starts_with(&prefix) {
                    node.status = "done".to_owned();
                    if let Some(ts) = step_ts {
                      node.last_step_ms = Some(ts);
                    }
                  }
                }
              }
            }
          }
          _ => {}
        }
      }
    }

    if let Some(content) = v.get("content").and_then(Value::as_str) {
      if let Some(conv_id) = extract_agy_subagent_conv_id(content) {
        let info = pending.pop_front();
        let role = info.as_ref().map(|p| p.role.clone()).unwrap_or_else(|| "Subagent".to_owned());
        let model = info.as_ref().and_then(|p| p.model.clone()).or_else(|| current_model.clone());
        let started_at_ms = info.and_then(|p| p.started_at_ms).or(step_ts);
        if let Some(&idx) = child_idx.get(&conv_id) {
          children[idx] = (conv_id, role, model, started_at_ms);
        } else {
          child_idx.insert(conv_id.clone(), children.len());
          children.push((conv_id, role, model, started_at_ms));
        }
      }
    }
  }

  for (conv_id, role, model, started_at_ms) in children {
    if !visited.insert(conv_id.clone()) {
      continue;
    }
    let child_path = agy_transcript_for_id(brain_dir, &conv_id);
    let tail_info = child_path.as_deref().map(inspect_agy_child_tail);
    let mtime_ms = child_path.as_deref().and_then(file_mtime_ms);
    let last_step_ms = tail_info.as_ref().and_then(|t| t.last_step_ms).or(mtime_ms).or(started_at_ms);
    let is_error = tail_info.as_ref().is_some_and(|t| t.is_error);
    let recent = mtime_ms.or(last_step_ms).is_some_and(|ts| now - ts <= RUNNING_WINDOW_MS);

    let status = if killed.contains(&conv_id) {
      "done"
    } else if is_error {
      "error"
    } else if recent {
      "running"
    } else {
      "idle"
    };

    let eff_model = tail_info.as_ref().and_then(|t| t.model.clone()).or(model);
    let last_summary = tail_info.and_then(|t| t.last_summary);

    out.push(SubagentNode {
      id: conv_id.clone(),
      parent_id: parent_id.map(str::to_owned),
      role,
      agent: "agy".to_owned(),
      status: status.to_owned(),
      model: eff_model,
      started_at_ms,
      last_step_ms,
      last_summary,
    });

    if let Some(cp) = child_path {
      if depth + 1 < MAX_DEPTH {
        parse_agy_recursive(&cp, brain_dir, Some(&conv_id), depth + 1, now, visited, out);
      }
    }
  }

  for (idx, p) in pending.into_iter().enumerate() {
    let status = if p.started_at_ms.is_some_and(|ts| now - ts <= RUNNING_WINDOW_MS) {
      "running"
    } else {
      "idle"
    };
    out.push(SubagentNode {
      id: format!("pending-{depth}-{idx}"),
      parent_id: parent_id.map(str::to_owned),
      role: p.role,
      agent: "agy".to_owned(),
      status: status.to_owned(),
      model: p.model,
      started_at_ms: p.started_at_ms,
      last_step_ms: p.started_at_ms,
      last_summary: None,
    });
  }

  out.extend(swarm_nodes);
}

fn extract_agy_subagent_conv_id(content: &str) -> Option<String> {
  if !content.contains("conversationId") {
    return None;
  }
  let brace = content.find('{')?;
  let rest = &content[brace..];
  let end = rest.find('}')?;
  let slice = &rest[..=end];
  let v: Value = serde_json::from_str(slice).ok()?;
  let id = v.get("conversationId")?.as_str()?.trim();
  valid_conv_id(id).then(|| id.to_owned())
}

fn inspect_agy_child_tail(path: &Path) -> AgyChildTailInfo {
  let mut info = AgyChildTailInfo { model: None, last_step_ms: None, last_summary: None, is_error: false };
  let Some(lines) = read_tail_lines(path, CHILD_TAIL_BYTES) else {
    return info;
  };
  for line in lines.iter().rev() {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
      continue;
    };
    if info.last_step_ms.is_none() {
      info.last_step_ms = v.get("created_at").and_then(Value::as_str).and_then(parse_rfc3339_ms);
      if v.get("status").and_then(Value::as_str) == Some("ERROR") {
        info.is_error = true;
      }
    }
    if info.model.is_none() {
      info.model = v.get("model").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    }
    if info.last_summary.is_none() {
      if let Some(text) = v.get("content").and_then(Value::as_str) {
        if v.get("type").and_then(Value::as_str) == Some("PLANNER_RESPONSE") {
          info.last_summary = sanitize_summary(text);
        }
      }
      if info.last_summary.is_none() {
        if let Some(calls) = v.get("tool_calls").and_then(Value::as_array) {
          if let Some(last_call) = calls.last() {
            if let Some(name) = last_call.get("name").and_then(Value::as_str) {
              let summary = last_call
                .get("args")
                .and_then(|a| a.get("toolSummary").or_else(|| a.get("Role")).or_else(|| a.get("Path")))
                .and_then(unwrap_json_str)
                .filter(|s| !s.is_empty());
              info.last_summary = match summary {
                Some(s) => sanitize_summary(&format!("{name}: {s}")),
                None => sanitize_summary(name),
              };
            }
          }
        }
      }
    }
    if info.model.is_some() && info.last_step_ms.is_some() && info.last_summary.is_some() {
      break;
    }
  }
  info
}

// ---------------------------------------------------------------------------
// 2. Claude Code (claude)
// ---------------------------------------------------------------------------

fn locate_claude_transcript(home: &Path, conv_id: &str, cwd: Option<&str>) -> Option<PathBuf> {
  let projects = home.join(".claude").join("projects");
  if !projects.is_dir() {
    return None;
  }
  if let Some(c) = cwd {
    let slug: String = c.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect();
    let candidate = projects.join(slug).join(format!("{conv_id}.jsonl"));
    if is_regular_file(&candidate) {
      return Some(candidate);
    }
  }
  let target = format!("{conv_id}.jsonl");
  let entries = fs::read_dir(&projects).ok()?;
  for entry in entries.take(MAX_WALK_ENTRIES).flatten() {
    let candidate = entry.path().join(&target);
    if is_regular_file(&candidate) {
      return Some(candidate);
    }
  }
  None
}

pub fn parse_claude_transcript(path: &Path, now: i64) -> Vec<SubagentNode> {
  let Some(lines) = read_tail_lines(path, TAIL_READ_BYTES) else {
    return Vec::new();
  };

  let mut nodes: Vec<SubagentNode> = Vec::new();
  let mut by_id: HashMap<String, usize> = HashMap::new();

  for line in &lines {
    if !line.contains("\"Agent\"") && !line.contains("\"Task\"") && !line.contains("tool_result") {
      continue;
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else {
      continue;
    };
    let ts = v.get("timestamp").and_then(Value::as_str).and_then(parse_rfc3339_ms);
    let msg = v.get("message");
    let parent_model = msg.and_then(|m| m.get("model")).and_then(Value::as_str).map(str::to_owned);
    let Some(blocks) = msg.and_then(|m| m.get("content")).and_then(Value::as_array) else {
      continue;
    };

    for b in blocks {
      match b.get("type").and_then(Value::as_str) {
        Some("tool_use") => {
          let name = b.get("name").and_then(Value::as_str).unwrap_or("");
          if !matches!(name, "Agent" | "Task") {
            continue;
          }
          let Some(id) = b.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
          };
          let input = b.get("input").unwrap_or(&Value::Null);
          let role = input
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| input.get("name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
            .or_else(|| input.get("subagent_type").and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
            .unwrap_or("Subagent")
            .trim()
            .to_owned();
          let model = input
            .get("model")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| parent_model.clone());
          let status = if ts.is_none_or(|t| now - t <= STALE_RUNNING_MS) { "running" } else { "idle" };
          let node = SubagentNode {
            id: id.to_owned(),
            parent_id: None,
            role,
            agent: "claude".to_owned(),
            status: status.to_owned(),
            model,
            started_at_ms: ts,
            last_step_ms: ts,
            last_summary: None,
          };
          if let Some(&idx) = by_id.get(id) {
            nodes[idx] = node;
          } else {
            by_id.insert(id.to_owned(), nodes.len());
            nodes.push(node);
          }
        }
        Some("tool_result") => {
          let Some(tid) = b.get("tool_use_id").and_then(Value::as_str) else {
            continue;
          };
          if let Some(&idx) = by_id.get(tid) {
            let is_err = b.get("is_error").and_then(Value::as_bool).unwrap_or(false);
            nodes[idx].status = if is_err { "error".to_owned() } else { "done".to_owned() };
            if let Some(t) = ts {
              nodes[idx].last_step_ms = Some(t);
            }
            if let Some(summary) = extract_claude_result_summary(b) {
              nodes[idx].last_summary = Some(summary);
            }
          }
        }
        _ => {}
      }
    }
  }

  enrich_claude_subagents_dir(path, now, &mut nodes, &mut by_id);
  nodes
}

fn extract_claude_result_summary(block: &Value) -> Option<String> {
  match block.get("content") {
    Some(Value::String(s)) => sanitize_summary(s),
    Some(Value::Array(arr)) => {
      for item in arr {
        if let Some(t) = item.get("text").and_then(Value::as_str) {
          if let Some(s) = sanitize_summary(t) {
            return Some(s);
          }
        }
      }
      None
    }
    _ => None,
  }
}

fn enrich_claude_subagents_dir(
  transcript: &Path,
  now: i64,
  nodes: &mut Vec<SubagentNode>,
  by_id: &mut HashMap<String, usize>,
) {
  let sub_dir = transcript.with_extension("").join("subagents");
  if !sub_dir.is_dir() {
    return;
  }
  let Ok(rd) = fs::read_dir(&sub_dir) else {
    return;
  };
  for entry in rd.take(MAX_NODES * 2).flatten() {
    let p = entry.path();
    let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
      continue;
    };
    if !fname.starts_with("agent-") || !fname.ends_with(".jsonl") || !is_regular_file(&p) {
      continue;
    }
    let stem = fname.trim_end_matches(".jsonl");
    let meta_path = sub_dir.join(format!("{stem}.meta.json"));
    let meta: Option<Value> = read_json(&meta_path);
    let linked_id = meta
      .as_ref()
      .and_then(|m| m.get("toolUseId").or_else(|| m.get("parentToolUseId")).and_then(Value::as_str))
      .map(str::to_owned);
    let (child_model, child_ts, child_summary) = inspect_claude_subagent_tail(&p);
    let mtime_ms = file_mtime_ms(&p);
    let last_step_ms = child_ts.or(mtime_ms);

    if let Some(tid) = linked_id.as_deref() {
      if let Some(&idx) = by_id.get(tid) {
        if nodes[idx].model.is_none() {
          nodes[idx].model = child_model;
        }
        if let Some(ts) = last_step_ms {
          nodes[idx].last_step_ms = Some(nodes[idx].last_step_ms.map_or(ts, |prev| prev.max(ts)));
        }
        if nodes[idx].last_summary.is_none() {
          nodes[idx].last_summary = child_summary;
        }
        if nodes[idx].status != "done" && nodes[idx].status != "error" {
          nodes[idx].status = if last_step_ms.is_some_and(|t| now - t <= RUNNING_WINDOW_MS) {
            "running".to_owned()
          } else {
            "idle".to_owned()
          };
        }
        continue;
      }
    }

    if by_id.contains_key(stem) {
      continue;
    }
    let role = meta
      .as_ref()
      .and_then(|m| {
        m.get("description")
          .or_else(|| m.get("agentType"))
          .and_then(Value::as_str)
          .filter(|s| !s.trim().is_empty())
      })
      .unwrap_or(stem)
      .to_owned();
    let status = if last_step_ms.is_some_and(|t| now - t <= RUNNING_WINDOW_MS) { "running" } else { "idle" };
    by_id.insert(stem.to_owned(), nodes.len());
    nodes.push(SubagentNode {
      id: stem.to_owned(),
      parent_id: None,
      role,
      agent: "claude".to_owned(),
      status: status.to_owned(),
      model: child_model,
      started_at_ms: last_step_ms,
      last_step_ms,
      last_summary: child_summary,
    });
  }
}

fn inspect_claude_subagent_tail(path: &Path) -> (Option<String>, Option<i64>, Option<String>) {
  let Some(lines) = read_tail_lines(path, CHILD_TAIL_BYTES) else {
    return (None, None, None);
  };
  let mut model = None;
  let mut last_ts = None;
  let mut summary = None;
  for line in lines.iter().rev() {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
      continue;
    };
    if last_ts.is_none() {
      last_ts = v.get("timestamp").and_then(Value::as_str).and_then(parse_rfc3339_ms);
    }
    if let Some(msg) = v.get("message") {
      if model.is_none() {
        model = msg.get("model").and_then(Value::as_str).map(str::to_owned);
      }
      if summary.is_none() && v.get("type").and_then(Value::as_str) == Some("assistant") {
        if let Some(blocks) = msg.get("content").and_then(Value::as_array) {
          for b in blocks.iter().rev() {
            match b.get("type").and_then(Value::as_str) {
              Some("text") => {
                if let Some(t) = b.get("text").and_then(Value::as_str).and_then(sanitize_summary) {
                  summary = Some(t);
                  break;
                }
              }
              Some("tool_use") => {
                if let Some(name) = b.get("name").and_then(Value::as_str).and_then(sanitize_summary) {
                  summary = Some(name);
                  break;
                }
              }
              _ => {}
            }
          }
        }
      }
    }
    if model.is_some() && last_ts.is_some() && summary.is_some() {
      break;
    }
  }
  (model, last_ts, summary)
}

// ---------------------------------------------------------------------------
// 3. Codex (codex)
// ---------------------------------------------------------------------------

fn locate_codex_rollout(home: &Path, conv_id: &str) -> Option<PathBuf> {
  let root = home.join(".codex").join("sessions");
  if !root.is_dir() {
    return None;
  }
  let suffix = format!("-{conv_id}.jsonl");
  let mut stack = vec![root];
  let mut budget = MAX_WALK_ENTRIES;
  while let Some(dir) = stack.pop() {
    let Ok(rd) = fs::read_dir(&dir) else {
      continue;
    };
    for entry in rd.flatten() {
      if budget == 0 {
        return None;
      }
      budget -= 1;
      let p = entry.path();
      let Ok(meta) = fs::symlink_metadata(&p) else {
        continue;
      };
      if meta.file_type().is_symlink() {
        continue;
      }
      if meta.is_dir() {
        stack.push(p);
      } else if meta.is_file() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(&suffix)) {
        return Some(p);
      }
    }
  }
  None
}

pub fn parse_codex_rollout(path: &Path, now: i64) -> Vec<SubagentNode> {
  let Some(lines) = read_tail_lines(path, TAIL_READ_BYTES) else {
    return Vec::new();
  };

  let mut nodes: Vec<SubagentNode> = Vec::new();
  let mut by_id: HashMap<String, usize> = HashMap::new();
  let mut by_call_id: HashMap<String, usize> = HashMap::new();
  let mut default_model: Option<String> = None;

  for line in &lines {
    if !line.contains("spawn_agent")
      && !line.contains("close_agent")
      && !line.contains("wait_agent")
      && !line.contains("function_call_output")
      && !line.contains("session_meta")
      && !line.contains("turn_context")
    {
      continue;
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else {
      continue;
    };
    let ts = v.get("timestamp").and_then(Value::as_str).and_then(parse_rfc3339_ms);
    let payload = v.get("payload").unwrap_or(&Value::Null);

    if let Some(m) = payload.get("model").and_then(Value::as_str).filter(|s| !s.is_empty()) {
      default_model = Some(m.to_owned());
    }

    match (v.get("type").and_then(Value::as_str), payload.get("type").and_then(Value::as_str)) {
      (Some("response_item"), Some("function_call") | Some("custom_tool_call")) => {
        let name = payload.get("name").and_then(Value::as_str).unwrap_or("");
        let call_id = payload.get("call_id").and_then(Value::as_str).unwrap_or("");
        let args_val = parse_embedded_json(payload.get("arguments").or_else(|| payload.get("input")));
        match name {
          "spawn_agent" => {
            let role = args_val
              .as_ref()
              .and_then(|a| {
                a.get("nickname")
                  .or_else(|| a.get("role"))
                  .or_else(|| a.get("agent_type"))
                  .and_then(Value::as_str)
                  .filter(|s| !s.trim().is_empty())
              })
              .unwrap_or("Subagent")
              .trim()
              .to_owned();
            let model = args_val
              .as_ref()
              .and_then(|a| a.get("model").and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
              .map(str::to_owned)
              .or_else(|| default_model.clone());
            let summary = args_val
              .as_ref()
              .and_then(|a| a.get("message").or_else(|| a.get("prompt")).and_then(Value::as_str))
              .and_then(sanitize_summary);
            let temp_id = if !call_id.is_empty() { call_id.to_owned() } else { format!("codex-{}", nodes.len()) };
            let status = if ts.is_some_and(|t| now - t <= RUNNING_WINDOW_MS) { "running" } else { "idle" };
            let idx = nodes.len();
            by_id.insert(temp_id.clone(), idx);
            if !call_id.is_empty() {
              by_call_id.insert(call_id.to_owned(), idx);
            }
            nodes.push(SubagentNode {
              id: temp_id,
              parent_id: None,
              role,
              agent: "codex".to_owned(),
              status: status.to_owned(),
              model,
              started_at_ms: ts,
              last_step_ms: ts,
              last_summary: summary,
            });
          }
          "close_agent" => {
            let target = args_val
              .as_ref()
              .and_then(|a| a.get("id").or_else(|| a.get("agent_id")).and_then(Value::as_str));
            if let Some(id) = target {
              if let Some(&idx) = by_id.get(id) {
                nodes[idx].status = "done".to_owned();
                if let Some(t) = ts {
                  nodes[idx].last_step_ms = Some(t);
                }
              }
            }
          }
          "wait_agent" | "wait" => {
            if let Some(ids) = args_val.as_ref().and_then(|a| a.get("ids").and_then(Value::as_array)) {
              for id in ids.iter().filter_map(Value::as_str) {
                if let Some(&idx) = by_id.get(id) {
                  if let Some(t) = ts {
                    nodes[idx].last_step_ms = Some(t);
                  }
                }
              }
            }
          }
          _ => {}
        }
      }
      (Some("response_item"), Some("function_call_output") | Some("custom_tool_call_output")) => {
        let Some(call_id) = payload.get("call_id").and_then(Value::as_str) else {
          continue;
        };
        if let Some(&idx) = by_call_id.get(call_id) {
          if let Some(out_val) = parse_embedded_json(payload.get("output")) {
            if let Some(agent_id) = out_val.get("agent_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
              let old_id = nodes[idx].id.clone();
              by_id.remove(&old_id);
              nodes[idx].id = agent_id.to_owned();
              by_id.insert(agent_id.to_owned(), idx);
            }
            if let Some(nick) = out_val.get("nickname").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
              if nodes[idx].role == "Subagent" {
                nodes[idx].role = nick.trim().to_owned();
              }
            }
            if let Some(t) = ts {
              nodes[idx].last_step_ms = Some(t);
            }
          }
        }
      }
      _ => {}
    }
  }

  nodes
}

fn parse_embedded_json(val: Option<&Value>) -> Option<Value> {
  match val? {
    Value::Object(_) | Value::Array(_) => val.cloned(),
    Value::String(s) => serde_json::from_str(s).ok(),
    _ => None,
  }
}

// ---------------------------------------------------------------------------
// 4. OpenCode (opencode)
// ---------------------------------------------------------------------------

pub fn parse_opencode_subagents(db_path: &Path, root_session_id: &str, now: i64) -> Vec<SubagentNode> {
  if !is_regular_file(db_path) {
    return Vec::new();
  }
  let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
  let Ok(conn) = Connection::open_with_flags(db_path, flags) else {
    return Vec::new();
  };
  let _ = conn.busy_timeout(Duration::from_millis(100));
  let _ = conn.execute_batch("PRAGMA query_only = ON;");

  let mut out = Vec::new();
  let mut visited = HashSet::new();
  visited.insert(root_session_id.to_owned());
  let mut queue: VecDeque<(String, Option<String>, usize)> = VecDeque::new();
  queue.push_back((root_session_id.to_owned(), None, 0));

  while let Some((pid, node_parent, depth)) = queue.pop_front() {
    if depth >= MAX_DEPTH || out.len() >= MAX_NODES * 2 {
      break;
    }
    let Ok(mut stmt) = conn.prepare(
      "SELECT id, agent, model, time_created, time_updated \
       FROM session WHERE parent_id = ?1 ORDER BY time_updated DESC LIMIT 50",
    ) else {
      break;
    };
    let Ok(rows) = stmt.query_map([&pid], |row| {
      Ok((
        row.get::<_, String>(0)?,
        row.get::<_, Option<String>>(1)?,
        row.get::<_, Option<String>>(2)?,
        row.get::<_, Option<i64>>(3)?,
        row.get::<_, Option<i64>>(4)?,
      ))
    }) else {
      break;
    };

    for row in rows.flatten() {
      let (id, agent, model, created, updated) = row;
      if !visited.insert(id.clone()) {
        continue;
      }
      let last_step_ms = updated.filter(|&t| t > 0).or(created);
      let status = if last_step_ms.is_some_and(|t| now - t <= RUNNING_WINDOW_MS) { "running" } else { "idle" };
      let role = agent.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Subagent".to_owned());
      out.push(SubagentNode {
        id: id.clone(),
        parent_id: node_parent.clone(),
        role,
        agent: "opencode".to_owned(),
        status: status.to_owned(),
        model: model.filter(|s| !s.trim().is_empty()),
        started_at_ms: created,
        last_step_ms,
        last_summary: None,
      });
      if depth + 1 < MAX_DEPTH {
        queue.push_back((id.clone(), Some(id), depth + 1));
      }
    }
  }

  out
}

// ---------------------------------------------------------------------------
// Sorting & Capping
// ---------------------------------------------------------------------------

fn status_rank(status: &str) -> u8 {
  match status {
    "running" => 0,
    "error" => 1,
    "idle" => 2,
    _ => 3,
  }
}

fn finalize_nodes(mut nodes: Vec<SubagentNode>) -> Vec<SubagentNode> {
  if nodes.is_empty() {
    return nodes;
  }
  nodes.sort_by(|a, b| {
    status_rank(&a.status)
      .cmp(&status_rank(&b.status))
      .then_with(|| b.last_step_ms.unwrap_or(0).cmp(&a.last_step_ms.unwrap_or(0)))
      .then_with(|| b.started_at_ms.unwrap_or(0).cmp(&a.started_at_ms.unwrap_or(0)))
      .then_with(|| a.id.cmp(&b.id))
  });
  if nodes.len() > MAX_NODES {
    nodes.truncate(MAX_NODES);
  }
  let kept: HashSet<String> = nodes.iter().map(|n| n.id.clone()).collect();
  for n in &mut nodes {
    if let Some(pid) = n.parent_id.as_deref() {
      if !kept.contains(pid) {
        n.parent_id = None;
      }
    }
  }
  nodes
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;
  use tempfile::TempDir;

  fn write_file(path: &Path, content: &str) {
    if let Some(p) = path.parent() {
      fs::create_dir_all(p).unwrap();
    }
    fs::write(path, content).unwrap();
  }

  #[test]
  fn agy_parses_nested_subagents_status_and_kill() {
    let tmp = TempDir::new().unwrap();
    let brain = tmp.path().join(".gemini/antigravity-cli/brain");
    let now = parse_rfc3339_ms("2026-12-21T10:00:30Z").unwrap();

    let root_log = brain.join("root-conv/.system_generated/logs/transcript.jsonl");
    let root_lines = [
      json!({
        "type": "PLANNER_RESPONSE",
        "created_at": "2026-12-21T09:50:00Z",
        "model": "gemini-4-neon-medium",
        "tool_calls": [
          { "name": "invoke_subagent", "args": { "Role": "\"Frontend Lead\"", "TypeName": "\"self\"", "Model": "\"inherit\"" } },
          { "name": "invoke_subagent", "args": { "Role": "\"Old Worker\"", "TypeName": "\"research\"", "Model": "\"flash\"" } }
        ]
      })
      .to_string(),
      json!({
        "type": "GENERIC",
        "created_at": "2026-12-21T09:50:02Z",
        "content": "Created the following subagent:\n{\n  \"conversationId\": \"child-1\"\n}"
      })
      .to_string(),
      json!({
        "type": "GENERIC",
        "created_at": "2026-12-21T09:50:05Z",
        "content": "Created the following subagent:\n{\n  \"conversationId\": \"child-2\"\n}"
      })
      .to_string(),
      json!({
        "type": "PLANNER_RESPONSE",
        "created_at": "2026-12-21T09:55:00Z",
        "tool_calls": [
          { "name": "manage_subagents", "args": { "Action": "\"kill\"", "ConversationIds": "[\"child-2\"]" } }
        ]
      })
      .to_string(),
    ]
    .join("\n");
    write_file(&root_log, &root_lines);

    let child1_log = brain.join("child-1/.system_generated/logs/transcript.jsonl");
    let child1_lines = [
      json!({
        "type": "PLANNER_RESPONSE",
        "created_at": "2026-12-21T10:00:10Z",
        "model": "gemini-4-neon-medium",
        "content": "Building HierarchyTab component",
        "tool_calls": [
          { "name": "invoke_subagent", "args": { "Role": "\"Nested Helper\"", "TypeName": "\"research\"", "Model": "\"flash\"" } }
        ]
      })
      .to_string(),
      json!({
        "type": "GENERIC",
        "created_at": "2026-12-21T10:00:12Z",
        "content": "Created the following subagent:\n{\n  \"conversationId\": \"grandchild-1\"\n}"
      })
      .to_string(),
    ]
    .join("\n");
    write_file(&child1_log, &child1_lines);

    let grandchild_log = brain.join("grandchild-1/.system_generated/logs/transcript.jsonl");
    let grandchild_lines = json!({
      "type": "PLANNER_RESPONSE",
      "created_at": "2026-12-21T10:00:20Z",
      "model": "flash",
      "content": "Scanning locales"
    })
    .to_string();
    write_file(&grandchild_log, &grandchild_lines);

    let nodes = finalize_nodes(parse_agy_tree(&root_log, &brain, now));
    assert_eq!(nodes.len(), 3);

    let c1 = nodes.iter().find(|n| n.id == "child-1").unwrap();
    assert_eq!(c1.parent_id, None);
    assert_eq!(c1.role, "Frontend Lead");
    assert_eq!(c1.agent, "agy");
    assert_eq!(c1.model.as_deref(), Some("gemini-4-neon-medium"));
    assert_eq!(c1.last_summary.as_deref(), Some("Building HierarchyTab component"));

    let gc = nodes.iter().find(|n| n.id == "grandchild-1").unwrap();
    assert_eq!(gc.parent_id.as_deref(), Some("child-1"));
    assert_eq!(gc.role, "Nested Helper");
    assert_eq!(gc.model.as_deref(), Some("flash"));
    assert_eq!(gc.last_summary.as_deref(), Some("Scanning locales"));

    let c2 = nodes.iter().find(|n| n.id == "child-2").unwrap();
    assert_eq!(c2.status, "done");
    assert_eq!(c2.role, "Old Worker");
  }

  #[test]
  fn claude_parses_agent_and_task_tool_calls_and_results() {
    let tmp = TempDir::new().unwrap();
    let now = parse_rfc3339_ms("2026-12-21T10:00:30Z").unwrap();
    let transcript = tmp.path().join("sess-1.jsonl");
    let lines = [
      json!({
        "type": "assistant",
        "timestamp": "2026-12-21T10:00:00Z",
        "message": {
          "model": "claude-sonnet-4",
          "content": [
            { "type": "tool_use", "id": "tu_1", "name": "Agent", "input": { "description": "Explore auth routes", "subagent_type": "Explore" } },
            { "type": "tool_use", "id": "tu_2", "name": "Task", "input": { "description": "Run security audit", "model": "claude-opus-4" } }
          ]
        }
      })
      .to_string(),
      json!({
        "type": "user",
        "timestamp": "2026-12-21T10:00:25Z",
        "message": {
          "content": [
            { "type": "tool_result", "tool_use_id": "tu_1", "content": "Found 4 routes in api.php" }
          ]
        }
      })
      .to_string(),
    ]
    .join("\n");
    write_file(&transcript, &lines);

    let nodes = finalize_nodes(parse_claude_transcript(&transcript, now));
    assert_eq!(nodes.len(), 2);

    let t2 = nodes.iter().find(|n| n.id == "tu_2").unwrap();
    assert_eq!(t2.role, "Run security audit");
    assert_eq!(t2.status, "running");
    assert_eq!(t2.model.as_deref(), Some("claude-opus-4"));

    let t1 = nodes.iter().find(|n| n.id == "tu_1").unwrap();
    assert_eq!(t1.role, "Explore auth routes");
    assert_eq!(t1.status, "done");
    assert_eq!(t1.model.as_deref(), Some("claude-sonnet-4"));
    assert_eq!(t1.last_summary.as_deref(), Some("Found 4 routes in api.php"));
  }

  #[test]
  fn codex_parses_spawn_agent_and_close_agent() {
    let tmp = TempDir::new().unwrap();
    let now = parse_rfc3339_ms("2026-12-21T10:00:30Z").unwrap();
    let rollout = tmp.path().join("rollout-2026-12-21T10-00-00-abc.jsonl");
    let lines = [
      json!({
        "type": "session_meta",
        "timestamp": "2026-12-21T10:00:00Z",
        "payload": { "id": "abc", "model": "gpt-5-codex" }
      })
      .to_string(),
      json!({
        "type": "response_item",
        "timestamp": "2026-12-21T10:00:05Z",
        "payload": {
          "type": "function_call",
          "name": "spawn_agent",
          "call_id": "call_1",
          "arguments": "{\"nickname\":\"reviewer\",\"role\":\"code-reviewer\",\"message\":\"Review diff\"}"
        }
      })
      .to_string(),
      json!({
        "type": "response_item",
        "timestamp": "2026-12-21T10:00:06Z",
        "payload": {
          "type": "function_call_output",
          "call_id": "call_1",
          "output": "{\"agent_id\":\"agent_42\",\"nickname\":\"reviewer\"}"
        }
      })
      .to_string(),
      json!({
        "type": "response_item",
        "timestamp": "2026-12-21T10:00:10Z",
        "payload": {
          "type": "function_call",
          "name": "spawn_agent",
          "call_id": "call_2",
          "arguments": "{\"role\":\"tester\",\"message\":\"Run tests\"}"
        }
      })
      .to_string(),
      json!({
        "type": "response_item",
        "timestamp": "2026-12-21T10:00:11Z",
        "payload": {
          "type": "function_call_output",
          "call_id": "call_2",
          "output": "{\"agent_id\":\"agent_99\"}"
        }
      })
      .to_string(),
      json!({
        "type": "response_item",
        "timestamp": "2026-12-21T10:00:20Z",
        "payload": {
          "type": "function_call",
          "name": "close_agent",
          "call_id": "call_3",
          "arguments": "{\"id\":\"agent_42\"}"
        }
      })
      .to_string(),
    ]
    .join("\n");
    write_file(&rollout, &lines);

    let nodes = finalize_nodes(parse_codex_rollout(&rollout, now));
    assert_eq!(nodes.len(), 2);

    let active = nodes.iter().find(|n| n.id == "agent_99").unwrap();
    assert_eq!(active.role, "tester");
    assert_eq!(active.status, "running");
    assert_eq!(active.model.as_deref(), Some("gpt-5-codex"));

    let closed = nodes.iter().find(|n| n.id == "agent_42").unwrap();
    assert_eq!(closed.role, "reviewer");
    assert_eq!(closed.status, "done");
  }

  #[test]
  fn missing_files_and_invalid_sessions_return_empty() {
    let tmp = TempDir::new().unwrap();
    assert!(inspect_session_in("s_nonexistent", Some(tmp.path()), None, Some(tmp.path()), 1000).is_empty());
    assert!(inspect_session_in("../escape", Some(tmp.path()), None, Some(tmp.path()), 1000).is_empty());
    assert!(inspect_session_in("", Some(tmp.path()), None, Some(tmp.path()), 1000).is_empty());
  }

  #[test]
  fn enforces_max_depth_and_max_nodes_caps() {
    let tmp = TempDir::new().unwrap();
    let brain = tmp.path().join("brain");
    let now = parse_rfc3339_ms("2026-12-21T10:00:30Z").unwrap();

    // Chain of depth 6 -> capped at MAX_DEPTH (4)
    for d in 0..6 {
      let id = format!("node-{d}");
      let next = format!("node-{}", d + 1);
      let log = brain.join(&id).join(".system_generated/logs/transcript.jsonl");
      let lines = [
        json!({
          "type": "PLANNER_RESPONSE",
          "created_at": "2026-12-21T10:00:20Z",
          "tool_calls": [{ "name": "invoke_subagent", "args": { "Role": format!("\"Level {d}\"") } }]
        })
        .to_string(),
        json!({
          "type": "GENERIC",
          "created_at": "2026-12-21T10:00:21Z",
          "content": format!("Created the following subagent:\n{{\"conversationId\":\"{next}\"}}")
        })
        .to_string(),
      ]
      .join("\n");
      write_file(&log, &lines);
    }
    let root_log = brain.join("node-0/.system_generated/logs/transcript.jsonl");
    let deep = finalize_nodes(parse_agy_tree(&root_log, &brain, now));
    assert_eq!(deep.len(), MAX_DEPTH);

    // 70 flat nodes -> capped at MAX_NODES (50)
    let many: Vec<SubagentNode> = (0..70)
      .map(|i| SubagentNode {
        id: format!("n-{i}"),
        parent_id: None,
        role: format!("Worker {i}"),
        agent: "agy".to_owned(),
        status: if i < 5 { "running".to_owned() } else { "idle".to_owned() },
        model: None,
        started_at_ms: Some(i),
        last_step_ms: Some(i),
        last_summary: None,
      })
      .collect();
    let capped = finalize_nodes(many);
    assert_eq!(capped.len(), MAX_NODES);
    assert_eq!(capped.iter().filter(|n| n.status == "running").count(), 5);
  }

  #[test]
  fn opencode_reads_nested_child_sessions_from_sqlite() {
    let tmp = TempDir::new().unwrap();
    let db = tmp.path().join("opencode.db");
    let conn = Connection::open(&db).unwrap();
    conn
      .execute_batch(
        "CREATE TABLE session(id TEXT PRIMARY KEY, parent_id TEXT, agent TEXT, model TEXT, time_created INTEGER, time_updated INTEGER);
         INSERT INTO session VALUES('ses_root', NULL, 'main', 'gpt-5', 1000, 2000);
         INSERT INTO session VALUES('ses_child', 'ses_root', 'coder', 'claude-sonnet', 1500, 95000);
         INSERT INTO session VALUES('ses_grand', 'ses_child', 'tester', 'claude-haiku', 1600, 99000);",
      )
      .unwrap();
    drop(conn);

    let nodes = finalize_nodes(parse_opencode_subagents(&db, "ses_root", 100_000));
    assert_eq!(nodes.len(), 2);
    let child = nodes.iter().find(|n| n.id == "ses_child").unwrap();
    assert_eq!(child.parent_id, None);
    assert_eq!(child.role, "coder");
    assert_eq!(child.status, "running");
    let grand = nodes.iter().find(|n| n.id == "ses_grand").unwrap();
    assert_eq!(grand.parent_id.as_deref(), Some("ses_child"));
    assert_eq!(grand.role, "tester");
  }
}
