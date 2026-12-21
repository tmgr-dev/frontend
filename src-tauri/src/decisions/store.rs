use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::phone;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tmgr_phone::AckResult;
use tmgr_ipc::actions::{ActionDecision, ActionIn, OPT_APPROVE, OPT_REJECT};
use tmgr_ipc::loopback;
use tmgr_ipc::decisions::{
  new_card_id, valid_card_id, BulkWithdrawResult, CardIn, CardPatch, Check, ChoiceOut, CodeIn, DiffSpec, DrainedDelivery, Event, Fact, Found,
  Inbox, LineComment, LinkItem, Links, Opt, PatchIn, PendingDelivery, Secret, SkippedCard, Source, ThreadRef, MAX_BULK_WITHDRAW, MAX_DIFFS,
  MAX_LINKS, MAX_PATCHES, MAX_PATCH_BYTES, MAX_WITHDRAW_REASON, OUTCOME_CREATED, OUTCOME_DUPLICATE, OUTCOME_FINAL, OUTCOME_SIMILAR,
  OUTCOME_UPDATED, PRIORITIES, SCOPE_CREATOR, SCOPE_WORKSPACE,
};

mod action_runs;
mod decision_events;
pub use action_runs::{ActionView, PendingAction};
use decision_events::{
  agent_actor_of, card_created_ms, card_text_len, entity_key_of, priority_bucket, record_decision_event,
  DecisionEventIn,
};

pub const TITLE_MAX: usize = 300;
pub const TEXT_MAX: usize = 64 * 1024;
const LABEL_MAX: usize = 300;
const FACT_MAX: usize = 1000;
const FIELD_MAX: usize = 1024;
const URL_MAX: usize = 2048;
const KEY_MAX: usize = 200;
const MAX_OPTIONS: usize = 9;
const MAX_ROWS: usize = 50;
const MAX_LINE_COMMENTS: usize = 200;
const THREADS_LISTED: usize = 3;
const LIST_FINISHED: i64 = 200;
const WITHDRAWN_LIST_MS: i64 = 24 * 3600 * 1000;
const LINK_KINDS: [&str; 5] = ["pr", "commit", "tag", "task", "url"];
pub const FIND_LIMIT: usize = 10;
const FIND_MAX: usize = 50;
const FIND_SCAN: usize = 2000;
const SIMILAR_WINDOW_MS: i64 = 7 * 24 * 3600 * 1000;
const SIMILAR_SCAN: usize = 50;
const SIMILAR_MAX: usize = 3;
const SIMILAR_MIN_SCORE: f64 = 0.8;
const FOUND_TEXT_MAX: usize = 2000;
const UNPICKED_MS: i64 = 30 * 60 * 1000;
const UNPICKED_WINDOW_MS: i64 = 7 * 24 * 3600 * 1000;
const COMMENT_BODY_MAX: usize = 8000;
const COMMENT_TAIL_FIELD_MAX: usize = 2000;
const NOT_TASK_KEYS: [&str; 8] = ["utf", "sha", "gpt", "iso", "rfc", "node", "python", "es"];

pub const KINDS: [&str; 7] = ["decision", "review", "release", "check", "question", "permission", "stopped"];
const REPLY_VIA: [&str; 3] = ["mcp", "cli", "hook"];
pub const CLOSED_SUPERSEDED: &str = "superseded";
pub const CLOSED_IN_SESSION: &str = "answered in the session";
pub const CLOSED_WITHDRAWN: &str = "withdrawn";
pub const OUTCOME_WITHDRAWN: &str = "withdrawn";
pub const OUTCOME_ALREADY_WITHDRAWN: &str = "already_withdrawn";
pub const OUTCOME_SAME: &str = "same";
const DEFAULT_PRIORITY: &str = "medium";
const MAX_CREATOR_IDS: usize = 8;

pub fn now_ms() -> i64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn cap(s: &str, max: usize) -> String {
  let s = s.trim();
  if s.len() <= max {
    return s.to_owned();
  }
  let mut end = max;
  while !s.is_char_boundary(end) {
    end -= 1;
  }
  s[..end].to_owned()
}

fn cap_opt(s: Option<String>, max: usize) -> Option<String> {
  s.map(|v| cap(&v, max)).filter(|v| !v.is_empty())
}

fn pick(value: &str, allowed: &[&str], fallback: &str) -> String {
  if allowed.contains(&value) {
    value.to_owned()
  } else {
    fallback.to_owned()
  }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum ChoiceEntry {
  Pair(String, Option<String>),
  Object {
    id: String,
    #[serde(default)]
    note: Option<String>,
  },
}

fn deserialize_answer_choices<'de, D>(deserializer: D) -> Result<Vec<(String, Option<String>)>, D::Error>
where
  D: serde::Deserializer<'de>,
{
  let entries = Vec::<ChoiceEntry>::deserialize(deserializer)?;
  Ok(
    entries
      .into_iter()
      .map(|entry| match entry {
        ChoiceEntry::Pair(id, note) => (id, note),
        ChoiceEntry::Object { id, note } => (id, note),
      })
      .collect(),
  )
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AnswerIn {
  #[serde(default)]
  pub choice: Option<String>,
  #[serde(default)]
  pub note: Option<String>,
  #[serde(default, deserialize_with = "deserialize_answer_choices")]
  pub choices: Vec<(String, Option<String>)>,
  #[serde(default)]
  pub free_text: Option<String>,
  #[serde(default)]
  pub line_comments: Vec<LineComment>,
  #[serde(default)]
  pub deferred: bool,
  #[serde(default)]
  pub dismissed: bool,
  #[serde(default)]
  pub seen_ms: Option<i64>,
  #[serde(default)]
  pub action: Option<ActionDecision>,
  #[serde(default)]
  pub relayed: bool,
  #[serde(default)]
  pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MessageIn {
  pub text: String,
  #[serde(default)]
  pub file: Option<String>,
  #[serde(default)]
  pub line: Option<u32>,
  #[serde(default)]
  pub side: Option<String>,
  #[serde(default)]
  pub action: Option<String>,
  #[serde(default)]
  pub reply_to: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MessageView {
  pub seq: u64,
  pub author: String,
  pub text: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub file: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub line: Option<u32>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub side: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reply_to: Option<u64>,
  pub created_ms: i64,
  pub delivered: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CardView {
  pub id: String,
  pub created_ms: i64,
  pub state: String,
  pub session_gone: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub closed_reason: Option<String>,
  pub can_reply: bool,
  pub listening: bool,
  pub push: bool,
  pub delivery: Option<DeliveryView>,
  pub source: Source,
  pub kind: String,
  pub blocking: bool,
  pub title: String,
  pub context: Option<String>,
  pub question: Option<String>,
  pub facts: Vec<Fact>,
  pub options: Vec<Opt>,
  pub diff: Option<DiffSpec>,
  pub diffs: Vec<DiffSpec>,
  pub patches: Vec<PatchInfo>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub updated_ms: Option<i64>,
  pub checks: Vec<Check>,
  pub links: Links,
  pub reply_via: String,
  pub answer: Option<Event>,
  pub messages: Vec<MessageView>,
  pub unpicked: bool,
  pub reopened: Option<ReopenedView>,
  pub priority: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub manual_rank: Option<i64>,
  pub withdrawn: Option<WithdrawnView>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub action: Option<ActionView>,
  #[serde(skip)]
  pub rev: String,
  #[serde(skip)]
  pub code: Option<CodeIn>,
  #[serde(skip)]
  pub first_patch: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReopenedView {
  pub at_ms: i64,
  pub previous: Option<Event>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WithdrawnView {
  pub reason: String,
  pub at_ms: i64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub actor: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub superseded_by: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MutationAuth<'a> {
  pub creator: &'a [String],
  pub scope: Option<&'a str>,
  pub caller_dir: Option<&'a str>,
  pub caller_agent: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PendingTaskComment {
  pub card_id: String,
  pub seq: u64,
  pub task_id: i64,
  pub origin: String,
  pub workspace: String,
  pub body: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DeliveryView {
  pub state: String,
  pub via: String,
  pub detail: String,
  pub at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct Target {
  pub kind: String,
  pub endpoint: String,
  pub token: Option<Secret>,
  pub session: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
  Same,
  New,
  Changed,
}

pub struct Routing {
  pub id: String,
  pub card: CardIn,
  pub state: String,
  pub gone: bool,
  pub latest_seq: u64,
  pub reopened_seq: u64,
  pub targets: Vec<Target>,
  pub target: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PatchInfo {
  pub label: String,
  pub bytes: u64,
}

pub struct Created {
  pub id: String,
  pub fresh: bool,
  pub changed: bool,
  pub outcome: &'static str,
  pub reopened: bool,
  pub card: CardIn,
  pub similar: Vec<Found>,
}

const PHONE_ANSWER_KEEP_MS: i64 = 72 * 3600 * 1000;

pub struct PhoneReq {
  pub answer_id: String,
  pub phone_fp: String,
  pub card_id: String,
  pub card_digest: String,
  pub session: String,
  pub action: tmgr_phone::Action,
  pub choice: Option<String>,
  pub text: Option<String>,
  pub reply_to: Option<u64>,
  pub choices: Option<Vec<tmgr_phone::Choice>>,
  pub issued_at: i64,
}

#[derive(Debug)]
pub struct PhoneOutcome {
  pub result: AckResult,
  pub winner: Option<String>,
  pub label: Option<String>,
  pub applied: Option<(Event, CardIn)>,
  pub target: String,
}

impl PhoneOutcome {
  fn rejected(result: AckResult, winner: Option<String>, label: Option<String>) -> PhoneOutcome {
    PhoneOutcome { result, winner, label, applied: None, target: String::new() }
  }
}

#[derive(Serialize, Deserialize)]
struct StoredAck {
  result: String,
  winner: Option<String>,
  label: Option<String>,
  #[serde(default)]
  routed: bool,
}

fn event_label(e: &Event) -> String {
  if e.dismissed {
    "Dismissed".into()
  } else if e.deferred {
    "Deferred".into()
  } else {
    match e.choices.as_slice() {
      [] => e.choice_label.clone().unwrap_or_else(|| "Text reply".into()),
      picked => picked.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join(", "),
    }
  }
}

fn choices_note(choices: &[ChoiceOut], note: Option<String>) -> Option<String> {
  if let [only] = choices {
    return only.note.clone().or(note);
  }
  let ids: Vec<&str> = choices.iter().map(|c| c.id.as_str()).collect();
  let mut lines = vec![format!("Chosen: {}", ids.join(", "))];
  lines.extend(choices.iter().filter_map(|c| c.note.as_ref().map(|n| format!("{}: {n}", c.id))));
  Some(lines.join("\n"))
}

fn phone_answer_in_of(r: &PhoneReq, card: &CardIn, multi: bool, notes: bool) -> Option<AnswerIn> {
  use tmgr_phone::Action;
  let text_ok = r.text.as_deref().is_none_or(|t| !t.trim().is_empty() && tmgr_phone::check_text(t).is_ok());
  if let Some(picked) = &r.choices {
    let body = tmgr_phone::AnswerBody {
      card_id: r.card_id.clone(),
      card_digest: r.card_digest.clone(),
      session: r.session.clone(),
      answer_id: r.answer_id.clone(),
      issued_at: r.issued_at,
      action: r.action,
      choice: r.choice.clone(),
      text: r.text.clone(),
      choices: Some(picked.clone()),
      reply_to: None,
    };
    let known = picked.iter().all(|c| card.options.iter().any(|o| o.id == c.id));
    let capable = (picked.len() < 2 || multi) && (notes || picked.iter().all(|c| c.note.is_none()));
    if tmgr_phone::check_choices(&body).is_err() || !known || !capable || !text_ok {
      return None;
    }
    let choices = picked.iter().map(|c| (c.id.clone(), c.note.clone())).collect();
    return Some(AnswerIn { choice: r.choice.clone(), choices, free_text: r.text.clone(), ..Default::default() });
  }
  match r.action {
    Action::Chat => None,
    Action::Defer | Action::Dismiss if r.choice.is_some() || r.text.is_some() => None,
    Action::Defer => Some(AnswerIn { deferred: true, ..Default::default() }),
    Action::Dismiss => Some(AnswerIn { dismissed: true, ..Default::default() }),
    Action::Answer => {
      let choice_ok = match &r.choice {
        Some(c) => card.options.iter().any(|o| &o.id == c),
        None => true,
      };
      if !choice_ok || !text_ok || (r.choice.is_none() && r.text.is_none()) {
        return None;
      }
      Some(AnswerIn { choice: r.choice.clone(), free_text: r.text.clone(), ..Default::default() })
    }
  }
}

pub struct Store {
  conn: Connection,
}

fn sanitize(mut c: CardIn) -> Result<CardIn, String> {
  if let Some(id) = &c.id {
    if !valid_card_id(id) {
      return Err("invalid card id".into());
    }
  }
  c.title = cap(&c.title, TITLE_MAX);
  if c.title.is_empty() {
    return Err("title is required".into());
  }
  if c.kind.is_empty() {
    c.kind = "decision".into();
  } else if !KINDS.contains(&c.kind.as_str()) {
    return Err(format!("unknown kind {}", cap(&c.kind, 40)));
  }
  if c.reply_via.is_empty() {
    c.reply_via = "mcp".into();
  } else if !REPLY_VIA.contains(&c.reply_via.as_str()) {
    return Err(format!("unknown reply_via {}", cap(&c.reply_via, 40)));
  }
  c.context = cap_opt(c.context, TEXT_MAX);
  c.question = cap_opt(c.question, TEXT_MAX);
  c.source.agent = cap(&c.source.agent, 128);
  if c.source.agent.is_empty() {
    c.source.agent = "agent".into();
  }
  c.source.session = cap_opt(c.source.session, FIELD_MAX);
  c.source.cwd = cap_opt(c.source.cwd, FIELD_MAX * 4);
  c.source.title = cap_opt(c.source.title, TITLE_MAX);
  c.source.runner_session = cap_opt(c.source.runner_session, 64);
  c.options.truncate(MAX_OPTIONS);
  for (i, o) in c.options.iter_mut().enumerate() {
    o.label = cap(&o.label, LABEL_MAX);
    o.id = cap(&o.id, 64);
    if o.id.is_empty() {
      o.id = (i + 1).to_string();
    }
  }
  c.facts.truncate(MAX_ROWS);
  for f in &mut c.facts {
    f.state = pick(&f.state, &["ok", "bad", "wait"], "wait");
    f.text = cap(&f.text, FACT_MAX);
    f.link = safe_ref(f.link.take());
  }
  c.checks.truncate(MAX_ROWS);
  for k in &mut c.checks {
    k.state = pick(&k.state, &["ok", "bad", "todo"], "todo");
    k.text = cap(&k.text, FACT_MAX);
  }
  if usize::from(c.diff.is_some()) + c.diffs.len() > MAX_DIFFS {
    return Err(format!("a card takes at most {MAX_DIFFS} repositories"));
  }
  c.diff = c.diff.take().and_then(clean_diff);
  c.diffs = std::mem::take(&mut c.diffs).into_iter().filter_map(clean_diff).collect();
  if c.patches.len() > MAX_PATCHES {
    return Err(format!("a card takes at most {MAX_PATCHES} patches"));
  }
  if c.patches.iter().map(|p| p.text.len()).sum::<usize>() > MAX_PATCH_BYTES {
    return Err(format!("patches are over {} KiB in total", MAX_PATCH_BYTES / 1024));
  }
  for p in &mut c.patches {
    p.label = cap(&p.label, LABEL_MAX);
  }
  if c.links.items.len() > MAX_LINKS {
    return Err(format!("a card takes at most {MAX_LINKS} links"));
  }
  c.code = c.code.take().and_then(|k| {
    let text = cap(&k.text, TEXT_MAX);
    (!text.trim().is_empty()).then(|| CodeIn { file: cap(&k.file, FIELD_MAX * 4), start: k.start.max(1), text })
  });
  c.links.items = std::mem::take(&mut c.links.items).into_iter().filter_map(clean_link).collect();
  c.links.task = safe_ref(c.links.task.take());
  c.links.pr = safe_ref(c.links.pr.take());
  c.replaces = cap_opt(c.replaces.take(), 64);
  c.key = cap_opt(c.key.take(), KEY_MAX);
  c.priority = clean_priority(c.priority.take())?;
  c.creator = clean_creator(std::mem::take(&mut c.creator));
  if let Some(a) = &c.action {
    a.validate()?;
    if c.replaces.is_some() {
      return Err("an action card cannot replace another card".into());
    }
    if c.reply_via == "hook" {
      return Err("an action card cannot come from a terminal session".into());
    }
    c.supersede = false;
    c.options = vec![
      Opt { id: OPT_APPROVE.into(), label: "Approve".into(), recommended: false },
      Opt { id: OPT_REJECT.into(), label: "Reject".into(), recommended: false },
    ];
  }
  Ok(c)
}

fn clean_priority(p: Option<String>) -> Result<Option<String>, String> {
  let Some(p) = p.map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()) else { return Ok(None) };
  if !PRIORITIES.contains(&p.as_str()) {
    return Err(format!("unknown priority {}; use {}", cap(&p, 40), PRIORITIES.join(", ")));
  }
  Ok((p != DEFAULT_PRIORITY).then_some(p))
}

fn clean_creator(ids: Vec<String>) -> Vec<String> {
  let mut out: Vec<String> = Vec::new();
  for id in ids {
    let id = cap(&id, 200);
    if !id.is_empty() && !out.contains(&id) {
      out.push(id);
    }
  }
  out.truncate(MAX_CREATOR_IDS);
  out
}

fn is_creator(card: &CardIn, ids: &[String], gone: bool) -> bool {
  let reused = card.source.pid.filter(|_| gone).map(|p| format!("pid:{p}"));
  card.creator.iter().any(|c| Some(c) != reused.as_ref() && ids.contains(c))
}

fn normalize_path(raw: &str) -> PathBuf {
  let trimmed = raw.trim();
  let p = Path::new(trimmed);
  if let Ok(canon) = std::fs::canonicalize(p) {
    return canon;
  }
  let mut out = PathBuf::new();
  for comp in p.components() {
    match comp {
      Component::CurDir => {}
      Component::ParentDir => {
        out.pop();
      }
      other => out.push(other.as_os_str()),
    }
  }
  out
}

fn git_common_root(path: &Path) -> Option<PathBuf> {
  let start = if path.is_file() { path.parent()? } else { path };
  for dir in start.ancestors() {
    let dot_git = dir.join(".git");
    let Ok(meta) = std::fs::metadata(&dot_git) else { continue };
    if meta.is_dir() {
      return Some(std::fs::canonicalize(&dot_git).unwrap_or(dot_git));
    }
    if meta.is_file() {
      let Ok(content) = std::fs::read_to_string(&dot_git) else { continue };
      let Some(rest) = content.lines().next().and_then(|l| l.trim().strip_prefix("gitdir:")) else { continue };
      let raw_gitdir = Path::new(rest.trim());
      let gitdir = if raw_gitdir.is_absolute() { raw_gitdir.to_path_buf() } else { dir.join(raw_gitdir) };
      let commondir_file = gitdir.join("commondir");
      if let Ok(cd) = std::fs::read_to_string(&commondir_file) {
        let cd_path = Path::new(cd.trim());
        let resolved = if cd_path.is_absolute() { cd_path.to_path_buf() } else { gitdir.join(cd_path) };
        return Some(std::fs::canonicalize(&resolved).unwrap_or(resolved));
      }
      return Some(std::fs::canonicalize(&gitdir).unwrap_or(gitdir));
    }
  }
  None
}

fn is_too_broad_dir(p: &Path) -> bool {
  if p.components().count() < 2 {
    return true;
  }
  if matches!(p.to_str(), Some("/" | "/tmp" | "/private/tmp" | "/Users" | "/home" | "/var")) {
    return true;
  }
  if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
    let home_norm = normalize_path(&home.to_string_lossy());
    if p == home_norm {
      return true;
    }
  }
  false
}

fn same_workspace(caller_dir: &str, card_dir: &str) -> bool {
  let (caller_dir, card_dir) = (caller_dir.trim(), card_dir.trim());
  if caller_dir.is_empty() || card_dir.is_empty() {
    return false;
  }
  let a = normalize_path(caller_dir);
  let b = normalize_path(card_dir);
  if is_too_broad_dir(&a) || is_too_broad_dir(&b) {
    return false;
  }
  match (git_common_root(&a), git_common_root(&b)) {
    (Some(ra), Some(rb)) => ra == rb,
    _ => a == b,
  }
}

fn card_workspace_dir(card: &CardIn) -> Option<&str> {
  card
    .source
    .cwd
    .as_deref()
    .map(str::trim)
    .filter(|s| !s.is_empty())
    .or_else(|| card.diff.as_ref().map(|d| d.repo.trim()).filter(|s| !s.is_empty()))
    .or_else(|| card.diffs.first().map(|d| d.repo.trim()).filter(|s| !s.is_empty()))
}

fn clean_scope(scope: Option<&str>) -> Result<bool, String> {
  match scope.map(str::trim).filter(|s| !s.is_empty()) {
    None | Some(SCOPE_CREATOR) => Ok(false),
    Some(SCOPE_WORKSPACE) => Ok(true),
    Some(other) => Err(format!("unknown scope {}; use {} or {}", cap(other, 40), SCOPE_CREATOR, SCOPE_WORKSPACE)),
  }
}

fn format_actor(auth: &MutationAuth<'_>, delegated: bool) -> String {
  let agent = auth.caller_agent.map(str::trim).filter(|s| !s.is_empty());
  let session_tag = auth.creator.iter().find(|id| !id.starts_with("pid:")).map(String::as_str);
  let base = match (agent, session_tag) {
    (Some(a), Some(s)) if s.starts_with(a) => s.to_owned(),
    (Some(a), Some(s)) => format!("{a} ({s})"),
    (Some(a), None) => a.to_owned(),
    (None, Some(s)) => s.to_owned(),
    (None, None) => "agent".to_owned(),
  };
  let full = if delegated { format!("{base} [workspace]") } else { base };
  cap(&full, 200)
}

fn normalize_pr_ref(raw: &str) -> Option<String> {
  let s = raw.trim();
  if s.is_empty() {
    return None;
  }
  let lower = s.to_ascii_lowercase();
  if let Some(rest) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) {
    let no_frag = rest.split('#').next().unwrap_or(rest);
    let no_query = no_frag.split('?').next().unwrap_or(no_frag).trim_end_matches('/');
    let parts: Vec<&str> = no_query.split('/').filter(|p| !p.is_empty()).collect();
    if let Some(pos) = parts.iter().position(|&p| p == "pull" || p == "pulls") {
      if pos >= 3 {
        if let Some(num) = parts.get(pos + 1).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
          return Some(format!("{}#{num}", parts[..pos].join("/")));
        }
      }
    }
    if let Some(pos) = parts.iter().position(|&p| p == "merge_requests") {
      let end = if pos >= 2 && parts[pos - 1] == "-" { pos - 1 } else { pos };
      if end >= 2 {
        if let Some(num) = parts.get(pos + 1).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
          return Some(format!("{}!{num}", parts[..end].join("/")));
        }
      }
    }
    return (!no_query.is_empty()).then(|| no_query.to_owned());
  }
  if lower.bytes().all(|b| b.is_ascii_digit()) {
    return Some(format!("#{lower}"));
  }
  Some(lower)
}

fn card_pr_refs(card: &CardIn) -> Vec<String> {
  let mut out = Vec::new();
  let mut push = |raw: &str| {
    if let Some(norm) = normalize_pr_ref(raw) {
      if !out.contains(&norm) {
        out.push(norm);
      }
    }
  };
  if let Some(pr) = &card.links.pr {
    push(pr);
  }
  for item in &card.links.items {
    if item.kind == "pr" {
      push(&item.url);
      if let Some(label) = &item.label {
        if label.contains('#') || label.contains('!') {
          push(label);
        }
      }
    }
  }
  out
}

fn pr_ref_matches_filter(card_ref: &str, filter: &str) -> bool {
  let Some(norm) = normalize_pr_ref(filter) else { return false };
  if card_ref == norm {
    return true;
  }
  if let Some(num) = norm.strip_prefix('#').or_else(|| norm.strip_prefix('!')) {
    if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) {
      return card_ref.ends_with(&format!("#{num}")) || card_ref.ends_with(&format!("!{num}"));
    }
  }
  card_ref.ends_with(&format!("/{norm}"))
}

fn extract_commit_sha_from_str(s: &str) -> Option<String> {
  let trimmed = s.trim();
  if trimmed.is_empty() {
    return None;
  }
  let lower = trimmed.to_ascii_lowercase();
  if lower.starts_with("http://") || lower.starts_with("https://") {
    let clean = lower.split(['?', '#']).next().unwrap_or(&lower).trim_end_matches('/');
    let parts: Vec<&str> = clean.split('/').collect();
    if let Some(pos) = parts.iter().position(|&p| p == "commit" || p == "commits") {
      if let Some(sha) = parts.get(pos + 1).filter(|s| s.len() >= 7 && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Some((*sha).to_owned());
      }
    }
    return None;
  }
  let token = lower.split_whitespace().next().unwrap_or("");
  if token.len() >= 7 && token.len() <= 40 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
    return Some(token.to_owned());
  }
  None
}

fn extract_head_sha(card: &CardIn) -> Option<String> {
  if let Some(head) = card
    .diffs
    .first()
    .and_then(|d| d.head.as_deref())
    .or_else(|| card.diff.as_ref().and_then(|d| d.head.as_deref()))
    .map(str::trim)
    .filter(|s| !s.is_empty())
  {
    return Some(head.to_ascii_lowercase());
  }
  for item in &card.links.items {
    if item.kind == "commit" {
      if let Some(sha) = extract_commit_sha_from_str(&item.url)
        .or_else(|| item.label.as_deref().and_then(extract_commit_sha_from_str))
      {
        return Some(sha);
      }
    }
  }
  None
}

fn is_hex_sha(s: &str) -> bool {
  (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn same_head(a: &str, b: &str) -> bool {
  is_hex_sha(a) && is_hex_sha(b) && (a.starts_with(b) || b.starts_with(a))
}

fn is_repo_qualified_pr(norm_pr: &str) -> bool {
  norm_pr.contains('/')
}

fn pr_refs_match(pa: &str, pb: &str, shared_ws: bool) -> bool {
  if pa == pb {
    return is_repo_qualified_pr(pa) || shared_ws;
  }
  if shared_ws {
    return pr_ref_matches_filter(pa, pb) || pr_ref_matches_filter(pb, pa);
  }
  if is_repo_qualified_pr(pa) && is_repo_qualified_pr(pb) {
    return pa.ends_with(&format!("/{pb}")) || pb.ends_with(&format!("/{pa}"));
  }
  false
}

fn cards_match_pr_head(a: &CardIn, b: &CardIn) -> bool {
  let (Some(ha), Some(hb)) = (extract_head_sha(a), extract_head_sha(b)) else { return false };
  if !same_head(&ha, &hb) {
    return false;
  }
  let prs_a = card_pr_refs(a);
  if prs_a.is_empty() {
    return false;
  }
  let prs_b = card_pr_refs(b);
  let shared_ws = card_workspace_dir(a).zip(card_workspace_dir(b)).is_some_and(|(da, db)| same_workspace(da, db));
  prs_a.iter().any(|pa| prs_b.iter().any(|pb| pr_refs_match(pa, pb, shared_ws)))
}

fn clean_reason(s: &str) -> String {
  let kept: String = s
    .chars()
    .filter_map(|c| match c {
      '\n' | '\r' | '\t' => Some(' '),
      c if c.is_control() || invisible(c) => None,
      c => Some(c),
    })
    .collect();
  kept.trim().to_owned()
}

fn invisible(c: char) -> bool {
  matches!(c,
    '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
    | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
    | '\u{e0000}'..='\u{e007f}')
}

fn apply_patch(old: &CardIn, p: CardPatch) -> Result<(CardIn, Vec<String>), String> {
  let mut c = old.clone();
  if let Some(t) = p.title {
    c.title = t;
  }
  if let Some(q) = p.question {
    c.question = Some(q);
  }
  if let Some(x) = p.context {
    c.context = Some(x);
  }
  if let Some(o) = p.options {
    c.options = o;
  }
  if let Some(n) = p.recommended {
    let n = n as usize;
    if n == 0 || n > c.options.len() {
      return Err("recommended must be the 1-based number of an option".into());
    }
    for (i, o) in c.options.iter_mut().enumerate() {
      o.recommended = i + 1 == n;
    }
  }
  if let Some(f) = p.facts {
    c.facts = f;
  }
  if let Some(k) = p.checks {
    c.checks = k;
  }
  for (kind, items) in [("pr", p.prs), ("commit", p.commits), ("tag", p.tags), ("url", p.links)] {
    if let Some(items) = items {
      c.links.items.retain(|i| i.kind != kind);
      c.links.items.extend(items.into_iter().map(|i| LinkItem { kind: kind.to_owned(), ..i }));
      if kind == "pr" {
        c.links.pr = c.links.items.iter().find(|i| i.kind == "pr").map(|i| i.url.clone());
      }
    }
  }
  let c = sanitize(c)?;
  let mut changes = Vec::new();
  if c.title != old.title {
    changes.push("title changed".to_owned());
  }
  if c.question != old.question {
    changes.push("question changed".to_owned());
  }
  if c.context != old.context {
    changes.push("context changed".to_owned());
  }
  let labels = |c: &CardIn| c.options.iter().map(|o| o.label.clone()).collect::<Vec<_>>();
  if labels(&c) != labels(old) {
    changes.push("options changed".to_owned());
  }
  let rec = |c: &CardIn| c.options.iter().position(|o| o.recommended);
  if rec(&c) != rec(old) || (labels(&c) != labels(old) && rec(&c).is_some()) {
    match rec(&c) {
      Some(i) => changes.push(format!("recommended \u{2192} option {}", i + 1)),
      None => changes.push("recommendation removed".to_owned()),
    }
  }
  if c.facts != old.facts {
    changes.push("facts changed".to_owned());
  }
  if c.checks != old.checks {
    changes.push("checks changed".to_owned());
  }
  if c.links != old.links {
    changes.push("links changed".to_owned());
  }
  Ok((c, changes))
}

fn safe_ref(v: Option<String>) -> Option<String> {
  cap_opt(v, URL_MAX).filter(|s| !tmgr_ipc::decisions::has_foreign_scheme(s))
}

fn clean_diff(mut d: DiffSpec) -> Option<DiffSpec> {
  d.repo = cap(&d.repo, FIELD_MAX * 4);
  d.base = cap_opt(d.base, 200);
  d.head = cap_opt(d.head, 200);
  (!d.repo.is_empty()).then_some(d)
}

fn clean_link(mut l: LinkItem) -> Option<LinkItem> {
  let url = l.url.trim();
  if url.len() > URL_MAX || !url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
    return None;
  }
  l.url = url.to_owned();
  l.kind = pick(&l.kind, &LINK_KINDS, "url");
  l.label = cap_opt(l.label.take(), LABEL_MAX);
  Some(l)
}

fn json_err(e: serde_json::Error) -> String {
  e.to_string()
}

fn sql_err(e: rusqlite::Error) -> String {
  e.to_string()
}

fn key_len(title: &str) -> Option<usize> {
  let t = title.trim_start();
  let letters = t.bytes().take_while(u8::is_ascii_alphabetic).count();
  if !(2..=6).contains(&letters) {
    return None;
  }
  let digits = t[letters..].strip_prefix('-')?.bytes().take_while(u8::is_ascii_digit).count();
  let word = t[..letters].to_ascii_lowercase();
  (digits > 0 && !NOT_TASK_KEYS.contains(&word.as_str())).then_some(letters + 1 + digits)
}

fn title_key(title: &str) -> Option<String> {
  let t = title.trim_start();
  key_len(t).map(|n| t[..n].to_ascii_lowercase())
}

fn title_body(title: &str) -> &str {
  let t = title.trim_start();
  &t[key_len(t).unwrap_or(0)..]
}

fn task_path(link: &str) -> String {
  match link.rsplit_once("/tasks/") {
    Some((_, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => format!("tasks/{n}"),
    _ => link.to_owned(),
  }
}

fn task_ids(task: Option<&str>, title: &str) -> BTreeSet<String> {
  let mut ids: BTreeSet<String> = title_key(title).into_iter().collect();
  if let Some(t) = task.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()) {
    ids.insert(task_path(&t));
  }
  ids
}

fn is_exact_token(t: &str) -> bool {
  t.bytes().any(|b| b.is_ascii_digit()) || (t.chars().count() == 1 && t.is_ascii())
}

fn tokens(c: &CardIn) -> Vec<String> {
  let question = c.question.as_deref().unwrap_or("");
  format!("{} {}", title_body(&c.title), question)
    .split(|ch: char| !ch.is_alphanumeric())
    .filter(|t| !t.is_empty())
    .map(str::to_lowercase)
    .collect()
}

fn words(c: &CardIn) -> (BTreeSet<String>, BTreeSet<String>) {
  let (mut exact, mut stems) = (BTreeSet::new(), BTreeSet::new());
  for t in tokens(c) {
    if is_exact_token(&t) {
      exact.insert(t);
    } else if t.chars().count() >= 3 {
      stems.insert(t.chars().take(5).collect());
    }
  }
  (exact, stems)
}

fn has_question(c: &CardIn) -> bool {
  c.question.as_deref().is_some_and(|q| !q.trim().is_empty())
}

fn similarity(new: &CardIn, old: &CardIn) -> Option<f64> {
  if !has_question(new) || !has_question(old) {
    return None;
  }
  let new_ids = task_ids(new.links.task.as_deref(), &new.title);
  if new_ids.is_disjoint(&task_ids(old.links.task.as_deref(), &old.title)) {
    return None;
  }
  let ((exact_a, a), (exact_b, b)) = (words(new), words(old));
  if exact_a != exact_b {
    return None;
  }
  let (inter, union) = (a.intersection(&b).count(), a.union(&b).count());
  let score = if union == 0 { 0.0 } else { inter as f64 / union as f64 };
  (score >= SIMILAR_MIN_SCORE).then_some(score)
}

fn parse_answer(r: &Row) -> Result<Option<Event>, String> {
  r.answer.as_deref().map(serde_json::from_str::<Event>).transpose().map_err(json_err)
}

fn capped_choices(choices: &[ChoiceOut]) -> Vec<ChoiceOut> {
  choices.iter().map(|c| ChoiceOut { note: cap_opt(c.note.clone(), FOUND_TEXT_MAX), ..c.clone() }).collect()
}

fn found(r: &Row, c: &CardIn, answer: Option<&Event>) -> Found {
  let dismissed = r.state == "dismissed";
  Found {
    card_id: r.id.clone(),
    title: c.title.clone(),
    question: cap_opt(c.question.clone(), FOUND_TEXT_MAX),
    state: r.state.clone(),
    choice_label: answer.filter(|_| !dismissed).and_then(|a| a.choice_label.clone()),
    choices: answer.filter(|_| !dismissed).map(|a| capped_choices(&a.choices)).unwrap_or_default(),
    free_text: cap_opt(answer.and_then(|a| a.free_text.clone()), FOUND_TEXT_MAX),
    note: cap_opt(answer.and_then(|a| a.note.clone()), FOUND_TEXT_MAX),
    dismissed,
    key: c.key.clone(),
    task: c.links.task.clone().or_else(|| title_key(&c.title)),
    created_ms: r.created_ms,
  }
}

pub(crate) fn agent_expected(reply_via: &str, kind: &str) -> bool {
  matches!(reply_via, "mcp" | "cli") || (reply_via == "hook" && kind == "stopped")
}

fn expects_agent(c: &CardIn) -> bool {
  agent_expected(&c.reply_via, &c.kind)
}

pub(crate) fn cloud_task_of(links: &Links) -> Option<(String, String, i64)> {
  let urls = links.task.iter().map(String::as_str).chain(links.items.iter().filter(|i| i.kind == "task").map(|i| i.url.as_str()));
  urls.filter_map(parse_cloud_task).next()
}

fn cloud_task(c: &CardIn) -> Option<(String, String, i64)> {
  cloud_task_of(&c.links)
}

fn parse_cloud_task(link: &str) -> Option<(String, String, i64)> {
  let url = url::Url::parse(link.trim()).ok()?;
  if !matches!(url.scheme(), "http" | "https") {
    return None;
  }
  let host = url.host_str()?;
  let segments: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
  let [ws, "tasks", id] = segments[..] else { return None };
  if ws.is_empty() || id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
    return None;
  }
  let origin = match url.port() {
    Some(port) => format!("{}://{host}:{port}", url.scheme()),
    None => format!("{}://{host}", url.scheme()),
  };
  Some((origin, ws.to_owned(), id.parse().ok()?))
}

fn unmarked(s: &str) -> String {
  let mut out = s.to_owned();
  while out.contains("[decision ") {
    out = out.replace("[decision ", "");
  }
  out
}

pub(super) fn comment_body(c: &CardIn, a: &Event, card_id: &str) -> String {
  let mut head = vec![format!("Decision answered: {}", unmarked(&c.title))];
  if let Some(q) = c.question.as_deref().filter(|q| !q.trim().is_empty()) {
    head.push(format!("Question: {}", unmarked(q)));
  }
  let mut tail = Vec::new();
  if !a.choices.is_empty() {
    let labels: Vec<&str> = a.choices.iter().map(|c| c.label.as_str()).collect();
    tail.push(format!("Answer: {}", cap(&unmarked(&labels.join(", ")), COMMENT_TAIL_FIELD_MAX)));
    for c in &a.choices {
      if let Some(n) = c.note.as_deref().filter(|n| !n.trim().is_empty()) {
        let label = cap(&unmarked(&c.label), COMMENT_TAIL_FIELD_MAX);
        tail.push(format!("Note on {label}: {}", cap(&unmarked(n), COMMENT_TAIL_FIELD_MAX)));
      }
    }
  } else if let Some(choice) = a.choice_label.as_deref().or(a.choice.as_deref()).filter(|v| !v.is_empty()) {
    tail.push(format!("Answer: {}", cap(&unmarked(choice), COMMENT_TAIL_FIELD_MAX)));
  }
  if let Some(t) = a.free_text.as_deref().filter(|t| !t.trim().is_empty()) {
    tail.push(format!("Free text: {}", cap(&unmarked(t), COMMENT_TAIL_FIELD_MAX)));
  }
  if let Some(n) = a.note.as_deref().filter(|n| !n.trim().is_empty() && a.choices.is_empty()) {
    tail.push(format!("Note: {}", cap(&unmarked(n), COMMENT_TAIL_FIELD_MAX)));
  }
  tail.push(format!("Card: {card_id}"));
  tail.push(format!("[decision {card_id}#{}]", a.seq));
  let tail = tail.join("\n\n");
  let head = head.join("\n\n");
  let room = COMMENT_BODY_MAX.saturating_sub(tail.len() + 2);
  format!("{}\n\n{tail}", cap(&head, room))
}

const QUOTE_MAX: usize = 200;

fn quote_of(author: &str, text: &str) -> String {
  let who = if author == "owner" { "You" } else { "Agent" };
  let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
  format!("{who}: {}", flat.chars().take(QUOTE_MAX).collect::<String>())
}

fn message_comment_body(c: &CardIn, text: &str, quote: Option<&str>, card_id: &str, seq: u64) -> String {
  let head = format!("Message on decision: {}", unmarked(&c.title));
  let tail = [
    quote.map(|q| format!("> {}", cap(&unmarked(q), COMMENT_TAIL_FIELD_MAX))).unwrap_or_default(),
    format!("Message: {}", cap(&unmarked(text), COMMENT_TAIL_FIELD_MAX)),
    format!("Card: {card_id}"),
    format!("[decision {card_id}#{seq}]"),
  ]
  .into_iter()
  .filter(|p| !p.is_empty())
  .collect::<Vec<_>>()
  .join("\n\n");
  let room = COMMENT_BODY_MAX.saturating_sub(tail.len() + 2);
  format!("{}\n\n{tail}", cap(&head, room))
}

fn same_content(new: &CardIn, old: &CardIn) -> bool {
  let mut probe = new.clone();
  probe.source = old.source.clone();
  probe.replaces = old.replaces.clone();
  probe.force_new = old.force_new;
  probe.supersede = old.supersede;
  matches!((serde_json::to_string(&probe), serde_json::to_string(old)), (Ok(a), Ok(b)) if a == b)
}

fn is_live(state: &str) -> bool {
  state == "open" || state == "deferred"
}

fn pid_of(endpoint: &str) -> Option<String> {
  let name = endpoint.rsplit('/').next()?;
  let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
  (!digits.is_empty()).then_some(digits)
}

fn endpoint_alive(kind: &str, endpoint: &str) -> bool {
  if kind != "claude" {
    return true;
  }
  match pid_of(endpoint).and_then(|p| p.parse::<u32>().ok()) {
    Some(pid) => super::hub::pid_alive(pid),
    None => !endpoint.starts_with('/') || Path::new(endpoint).exists(),
  }
}

fn plain(s: String, max: usize) -> Option<String> {
  (!s.is_empty() && s.chars().count() <= max && !s.chars().any(|c| c.is_control() || c == '|')).then_some(s)
}

fn endpoint_tag(endpoint: &str) -> String {
  tmgr_phone::hex(&Sha256::digest(endpoint.as_bytes())).chars().take(16).collect()
}

pub fn delivery_target(conn: &Connection, card_id: &str) -> Option<String> {
  let mut parts: Vec<String> = Vec::new();
  let mut has_runner_override = false;
  if let Ok(mut stmt) = conn.prepare("SELECT kind, endpoint, session FROM push_targets WHERE card_id=?1") {
    let rows = stmt
      .query_map([card_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))
      .map(|rows| rows.filter_map(Result::ok).collect::<Vec<_>>())
      .unwrap_or_default();
    for (kind, endpoint, session) in rows {
      if kind == "runner" && session.as_deref().is_some_and(|s| !s.is_empty()) {
        has_runner_override = true;
      }
      let who = match session.filter(|s| !s.is_empty()) {
        Some(s) if kind == "claude" || kind == "opencode" => format!("{s}@{}", endpoint_tag(&endpoint)),
        Some(s) => s,
        None => pid_of(&endpoint).unwrap_or_else(|| "unknown".into()),
      };
      parts.push(format!("{kind}:{who}"));
    }
  }
  if !has_runner_override {
    let runner: Option<String> = conn
      .query_row("SELECT json_extract(card,'$.source.runner_session') FROM cards WHERE id=?1", [card_id], |r| r.get(0))
      .ok()
      .flatten();
    parts.extend(runner.and_then(|r| plain(r, 64)).map(|r| format!("runner:{r}")));
  }
  parts.sort();
  parts.dedup();
  (!parts.is_empty()).then(|| parts.join("|"))
}

fn canon_in(conn: &Connection, id: &str) -> Result<String, String> {
  conn
    .query_row(
      "SELECT id FROM cards WHERE id=?1 UNION ALL SELECT card_id FROM aliases WHERE alias=?1 LIMIT 1",
      [id],
      |r| r.get(0),
    )
    .optional()
    .map_err(sql_err)?
    .ok_or_else(|| "unknown card".to_owned())
}

fn answered_ms_in(conn: &Connection, r: &Row, seq: u64) -> Result<i64, String> {
  conn
    .query_row(
      "SELECT COALESCE((SELECT at_ms FROM events WHERE card_id=?1 AND seq=?2),
                       (SELECT updated_ms FROM cards WHERE id=?1),
                       (SELECT at_ms FROM deliveries WHERE card_id=?1 AND seq=?2),
                       ?3)",
      params![r.id, seq as i64, r.created_ms],
      |t| t.get(0),
    )
    .map_err(sql_err)
}

fn delivery_state_in(conn: &Connection, id: &str, seq: u64) -> Result<Option<String>, String> {
  conn
    .query_row("SELECT state FROM deliveries WHERE card_id=?1 AND seq=?2", params![id, seq as i64], |t| t.get(0))
    .optional()
    .map_err(sql_err)
}

fn insert_patches(tx: &rusqlite::Transaction<'_>, id: &str, patches: &[PatchIn]) -> Result<(), String> {
  for (i, p) in patches.iter().enumerate() {
    tx.execute(
      "INSERT INTO patches(card_id, idx, label, text) VALUES(?1, ?2, ?3, ?4)",
      params![id, i as i64, p.label, p.text],
    )
    .map_err(sql_err)?;
  }
  Ok(())
}

struct Row {
  id: String,
  created_ms: i64,
  card: String,
  state: String,
  session_gone: bool,
  answer: Option<String>,
  closed_reason: Option<String>,
  updated_ms: Option<i64>,
  manual_rank: Option<i64>,
}

const CARD_COLS: &str = "id, created_ms, card, state, session_gone, answer, closed_reason, updated_ms, manual_rank";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
  Ok(Row {
    id: r.get(0)?,
    created_ms: r.get(1)?,
    card: r.get(2)?,
    state: r.get(3)?,
    session_gone: r.get::<_, i64>(4)? != 0,
    answer: r.get(5)?,
    closed_reason: r.get(6)?,
    updated_ms: r.get(7)?,
    manual_rank: r.get(8)?,
  })
}

type Thread = (String, u32, Option<String>);
type Item = (String, Option<String>, Option<u32>, Option<String>);

struct ThreadRow {
  owner: bool,
  thread: Option<Thread>,
}

fn resolve_side(rows: &[ThreadRow], file: &str, line: u32, given: Option<String>) -> Option<String> {
  if given.is_some() {
    return given;
  }
  let mut threads: Vec<(&Option<String>, bool)> = Vec::new();
  for row in rows {
    if let Some((f, l, side)) = &row.thread {
      if f == file && *l == line {
        match threads.iter_mut().find(|(s, _)| *s == side) {
          Some(t) => t.1 = row.owner,
          None => threads.push((side, row.owner)),
        }
      }
    }
  }
  match threads.iter().find(|(_, pending)| *pending).or(threads.last()) {
    Some((side, _)) => (*side).clone(),
    None => None,
  }
}

impl Store {
  pub fn open(path: &Path) -> Result<Store, String> {
    let conn = Connection::open(path).map_err(sql_err)?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(sql_err)?;
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    let tx = conn.unchecked_transaction().map_err(sql_err)?;
    let had_comments: bool = tx
      .query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='task_comments')", [], |r| r.get(0))
      .map_err(sql_err)?;
    tx
      .execute_batch(
        "CREATE TABLE IF NOT EXISTS cards(
           id TEXT PRIMARY KEY, created_ms INTEGER NOT NULL, card TEXT NOT NULL, state TEXT NOT NULL,
           session_gone INTEGER NOT NULL DEFAULT 0, answer TEXT, closed_reason TEXT);
         CREATE INDEX IF NOT EXISTS cards_state ON cards(state);
         CREATE TABLE IF NOT EXISTS events(
           card_id TEXT NOT NULL, seq INTEGER NOT NULL, json TEXT NOT NULL, PRIMARY KEY(card_id, seq));
         CREATE TABLE IF NOT EXISTS messages(
           card_id TEXT NOT NULL, seq INTEGER NOT NULL, author TEXT NOT NULL, text TEXT NOT NULL,
           file TEXT, line INTEGER, created_ms INTEGER NOT NULL, PRIMARY KEY(card_id, seq));
         CREATE TABLE IF NOT EXISTS patches(
           card_id TEXT NOT NULL, idx INTEGER NOT NULL, label TEXT NOT NULL, text TEXT NOT NULL,
           PRIMARY KEY(card_id, idx));
         CREATE TABLE IF NOT EXISTS aliases(alias TEXT PRIMARY KEY, card_id TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS phone_answers(
           answer_id TEXT PRIMARY KEY, phone_fp TEXT NOT NULL, card_id TEXT NOT NULL, ack TEXT NOT NULL,
           received_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS push_targets(
           card_id TEXT NOT NULL, endpoint TEXT NOT NULL, kind TEXT NOT NULL, token TEXT, session TEXT,
           updated_ms INTEGER NOT NULL, PRIMARY KEY(card_id, endpoint));
         CREATE TABLE IF NOT EXISTS deliveries(
           card_id TEXT NOT NULL, seq INTEGER NOT NULL, state TEXT NOT NULL, via TEXT NOT NULL,
           detail TEXT NOT NULL, at_ms INTEGER NOT NULL, PRIMARY KEY(card_id, seq));
         CREATE TABLE IF NOT EXISTS task_comments(
           card_id TEXT NOT NULL, seq INTEGER NOT NULL, posted_ms INTEGER NOT NULL, skipped TEXT, PRIMARY KEY(card_id, seq));
         CREATE TABLE IF NOT EXISTS action_runs(
           run_id TEXT PRIMARY KEY, card_id TEXT NOT NULL, kind TEXT NOT NULL, final_sha TEXT NOT NULL, payload TEXT NOT NULL,
           state TEXT NOT NULL, claimed_ms INTEGER, created_ms INTEGER NOT NULL, result TEXT, finished_ms INTEGER);
         CREATE INDEX IF NOT EXISTS action_runs_card ON action_runs(card_id);
         CREATE TABLE IF NOT EXISTS action_approvals(
           card_id TEXT PRIMARY KEY, kind TEXT NOT NULL, agent TEXT NOT NULL, proposed_sha TEXT NOT NULL, final_sha TEXT NOT NULL,
           edited INTEGER NOT NULL, outcome TEXT NOT NULL, via TEXT NOT NULL, decided_ms INTEGER NOT NULL);
         UPDATE deliveries SET state='undelivered', detail='desktop restarted' WHERE state='queued';",
      )
      .map_err(sql_err)?;
    tx.execute_batch(decision_events::SCHEMA).map_err(sql_err)?;
    let has_updated: i64 = tx
      .query_row("SELECT COUNT(*) FROM pragma_table_info('cards') WHERE name='updated_ms'", [], |r| r.get(0))
      .map_err(sql_err)?;
    if has_updated == 0 {
      tx.execute("ALTER TABLE cards ADD COLUMN updated_ms INTEGER", []).map_err(sql_err)?;
    }
    let has_side: i64 = tx
      .query_row("SELECT COUNT(*) FROM pragma_table_info('messages') WHERE name='side'", [], |r| r.get(0))
      .map_err(sql_err)?;
    if has_side == 0 {
      tx.execute("ALTER TABLE messages ADD COLUMN side TEXT", []).map_err(sql_err)?;
    }
    let has_reply_to: i64 = tx
      .query_row("SELECT COUNT(*) FROM pragma_table_info('messages') WHERE name='reply_to'", [], |r| r.get(0))
      .map_err(sql_err)?;
    if has_reply_to == 0 {
      tx.execute("ALTER TABLE messages ADD COLUMN reply_to INTEGER", []).map_err(sql_err)?;
    }
    let has_at: i64 = tx
      .query_row("SELECT COUNT(*) FROM pragma_table_info('events') WHERE name='at_ms'", [], |r| r.get(0))
      .map_err(sql_err)?;
    if has_at == 0 {
      tx.execute("ALTER TABLE events ADD COLUMN at_ms INTEGER", []).map_err(sql_err)?;
    }
    let has_skipped: i64 = tx
      .query_row("SELECT COUNT(*) FROM pragma_table_info('task_comments') WHERE name='skipped'", [], |r| r.get(0))
      .map_err(sql_err)?;
    if has_skipped == 0 {
      tx.execute("ALTER TABLE task_comments ADD COLUMN skipped TEXT", []).map_err(sql_err)?;
    }
    let has_rank: i64 = tx
      .query_row("SELECT COUNT(*) FROM pragma_table_info('cards') WHERE name='manual_rank'", [], |r| r.get(0))
      .map_err(sql_err)?;
    if has_rank == 0 {
      tx.execute("ALTER TABLE cards ADD COLUMN manual_rank INTEGER", []).map_err(sql_err)?;
    }
    for col in ["reopened_ms", "reopened_seq"] {
      let has: i64 = tx
        .query_row("SELECT COUNT(*) FROM pragma_table_info('cards') WHERE name=?1", [col], |r| r.get(0))
        .map_err(sql_err)?;
      if has == 0 {
        tx.execute(&format!("ALTER TABLE cards ADD COLUMN {col} INTEGER"), []).map_err(sql_err)?;
      }
    }
    if !had_comments {
      tx
        .execute(
          "INSERT OR IGNORE INTO task_comments(card_id, seq, posted_ms)
           SELECT c.id, json_extract(c.answer, '$.seq'), 0 FROM cards c
           WHERE c.state IN ('answered','dismissed') AND c.answer IS NOT NULL
             AND (EXISTS(SELECT 1 FROM deliveries d WHERE d.card_id=c.id AND d.seq=json_extract(c.answer, '$.seq')
                         AND d.state IN ('delivered','sent'))
                  OR COALESCE((SELECT e.at_ms FROM events e WHERE e.card_id=c.id AND e.seq=json_extract(c.answer, '$.seq')),
                              c.updated_ms,
                              (SELECT d.at_ms FROM deliveries d WHERE d.card_id=c.id AND d.seq=json_extract(c.answer, '$.seq')),
                              c.created_ms) < ?1)",
          [now_ms() - UNPICKED_WINDOW_MS],
        )
        .map_err(sql_err)?;
    }
    tx.commit().map_err(sql_err)?;
    let store = Store { conn };
    store.sweep_executing()?;
    Ok(store)
  }

  pub fn check(card: &CardIn) -> Result<(), String> {
    sanitize(card.clone()).map(|_| ())
  }

  pub fn create(&mut self, card: CardIn) -> Result<Created, String> {
    self.create_with(card, None)
  }

  pub fn create_with(&mut self, card: CardIn, inbox: Option<Inbox>) -> Result<Created, String> {
    let created = self.create_card(card)?;
    if let Some(inbox) = inbox.filter(|_| matches!(created.outcome, OUTCOME_CREATED | OUTCOME_UPDATED)) {
      self.upsert_target(&created.id, inbox)?;
    }
    Ok(created)
  }

  fn upsert_target(&self, id: &str, inbox: Inbox) -> Result<(), String> {
    let (Some(kind), Some(endpoint)) = (plain(inbox.kind, 32), plain(inbox.endpoint, 512)) else { return Ok(()) };
    let token = inbox.token.map(|t| t.expose().to_owned()).filter(|t| !t.is_empty());
    let session = inbox.session.and_then(|s| plain(s, 256));
    if kind == "opencode" {
      let canonical = loopback::parse_url(&endpoint).is_some_and(|a| loopback::canonical_url(a) == endpoint);
      if !canonical || !session.as_deref().is_some_and(loopback::valid_session_id) {
        return Ok(());
      }
    }
    self
      .conn
      .execute(
        "INSERT INTO push_targets(card_id, endpoint, kind, token, session, updated_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(card_id, endpoint) DO UPDATE SET kind=?3, token=?4, session=?5, updated_ms=?6",
        params![id, endpoint, kind, token, session, now_ms()],
      )
      .map(drop)
      .map_err(sql_err)
  }

  pub fn drop_target(&self, id: &str, endpoint: &str) {
    let _ = self.conn.execute("DELETE FROM push_targets WHERE card_id=?1 AND endpoint=?2", params![id, endpoint]);
  }

  pub fn record_delivery(&self, id: &str, seq: u64, state: &str, via: &str, detail: &str) -> Result<Recorded, String> {
    let same = self
      .conn
      .query_row(
        "SELECT state=?3 AND via=?4 AND detail=?5,
                (state IN ('delivered','sent') AND ?3 NOT IN ('delivered','sent')) OR (state='delivered' AND ?3='sent')
         FROM deliveries WHERE card_id=?1 AND seq=?2",
        params![id, seq as i64, state, via, detail],
        |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?)),
      )
      .optional()
      .map_err(sql_err)?;
    if matches!(same, Some((true, _) | (_, true))) {
      return Ok(Recorded::Same);
    }
    self
      .conn
      .execute(
        "INSERT INTO deliveries(card_id, seq, state, via, detail, at_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(card_id, seq) DO UPDATE SET state=?3, via=?4, detail=?5, at_ms=?6",
        params![id, seq as i64, state, via, detail, now_ms()],
      )
      .map_err(sql_err)?;
    Ok(if same.is_some() { Recorded::Changed } else { Recorded::New })
  }

  pub fn routing(&self, id: &str) -> Result<Option<Routing>, String> {
    let Some(id) = self.resolve(id)? else { return Ok(None) };
    let Some(r) = self.raw(&id)? else { return Ok(None) };
    let card = serde_json::from_str(&r.card).map_err(json_err)?;
    let latest_seq: i64 =
      self.conn.query_row("SELECT COALESCE(MAX(seq),0) FROM events WHERE card_id=?1", [&id], |r| r.get(0)).map_err(sql_err)?;
    let targets = self
      .conn
      .prepare("SELECT kind, endpoint, token, session FROM push_targets WHERE card_id=?1 ORDER BY endpoint")
      .map_err(sql_err)?
      .query_map([&id], |t| {
        Ok(Target {
          kind: t.get(0)?,
          endpoint: t.get(1)?,
          token: t.get::<_, Option<String>>(2)?.map(Secret::new),
          session: t.get(3)?,
        })
      })
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;
    let target = self.delivery_target(&id)?;
    let floor: i64 = self
      .conn
      .query_row("SELECT COALESCE(reopened_seq,0) FROM cards WHERE id=?1", [&id], |r| r.get(0))
      .map_err(sql_err)?;
    Ok(Some(Routing { id, card, state: r.state, gone: r.session_gone, latest_seq: latest_seq as u64, reopened_seq: floor as u64, targets, target }))
  }

  pub fn delivery_target(&self, id: &str) -> Result<Option<String>, String> {
    Ok(delivery_target(&self.conn, &self.canon(id)?))
  }

  fn create_card(&mut self, card: CardIn) -> Result<Created, String> {
    let priority_stated = card.priority.as_deref().is_some_and(|p| !p.trim().is_empty());
    let mut card = sanitize(card)?;
    let id = card.id.clone().unwrap_or_else(new_card_id);
    card.id = Some(id.clone());
    if let Some(canon) = self.resolve(&id)? {
      let existing = self.raw(&canon)?.ok_or_else(|| "unknown card".to_owned())?;
      let outcome = if canon == id {
        OUTCOME_CREATED
      } else if is_live(&existing.state) {
        OUTCOME_UPDATED
      } else {
        OUTCOME_FINAL
      };
      let card = serde_json::from_str(&existing.card).map_err(json_err)?;
      return Ok(Created { id: canon, fresh: false, changed: false, outcome, reopened: false, card, similar: Vec::new() });
    }
    if let Some(ActionIn::Pr(p)) = &card.action {
      let spec = card
        .diffs
        .iter()
        .find(|d| d.base.as_deref() == Some(p.base_sha.as_str()) && d.head.as_deref() == Some(p.head_sha.as_str()))
        .ok_or_else(|| "a PR card needs a diff pinned to base_sha and head_sha".to_owned())?;
      super::actions::verify_pr_commits(p, Path::new(&spec.repo))?;
    }
    let patches = std::mem::take(&mut card.patches);
    let target =
      if card.action.is_some() { None } else { self.resend_target(&card)?.filter(|(t, _)| t.state != "closed") };
    if let Some((target, old)) = target {
      let tx = self.conn.transaction().map_err(sql_err)?;
      tx.execute("INSERT INTO aliases(alias, card_id) VALUES(?1, ?2)", params![id, target.id]).map_err(sql_err)?;
      let reopened = !is_live(&target.state);
      card.id = Some(target.id.clone());
      card.key = card.key.take().or(old.key.clone());
      if !priority_stated {
        card.priority = old.priority.clone();
      }
      if !old.creator.is_empty() {
        card.creator = old.creator.clone();
      }
      let incoming_actor = agent_actor_of(&card.source);
      let ent = entity_key_of(&card);
      if reopened && patches.is_empty() && same_content(&card, &old) {
        record_decision_event(
          &tx,
          &DecisionEventIn {
            ts: now_ms(),
            card_id: &target.id,
            entity_key: ent.as_deref(),
            event: "deduplicated",
            actor: &incoming_actor,
            reason: Some("key_final"),
            text_len: Some(card_text_len(&card)),
            latency_ms: None,
            from_bucket: None,
            to_bucket: Some(priority_bucket(&card.priority)),
            dedupe_key: None,
          },
        );
        tx.commit().map_err(sql_err)?;
        return Ok(Created { id: target.id, fresh: false, changed: false, outcome: OUTCOME_FINAL, reopened: false, card, similar: Vec::new() });
      }
      let resend_now = now_ms();
      tx.execute(
        "UPDATE cards SET card=?2, session_gone=0, updated_ms=?3 WHERE id=?1",
        params![target.id, serde_json::to_string(&card).map_err(json_err)?, resend_now],
      )
      .map_err(sql_err)?;
      if reopened {
        tx.execute(
          "UPDATE cards SET state='open', answer=NULL, reopened_ms=?2,
             reopened_seq=(SELECT COALESCE(MAX(seq),0) FROM events WHERE card_id=?1) WHERE id=?1",
          params![target.id, resend_now],
        )
        .map_err(sql_err)?;
        record_decision_event(
          &tx,
          &DecisionEventIn {
            ts: resend_now,
            card_id: &target.id,
            entity_key: ent.as_deref(),
            event: "reopened",
            actor: &incoming_actor,
            reason: Some("resend"),
            text_len: Some(card_text_len(&card)),
            latency_ms: None,
            from_bucket: None,
            to_bucket: Some(priority_bucket(&card.priority)),
            dedupe_key: None,
          },
        );
      }
      tx.execute("DELETE FROM patches WHERE card_id=?1", [&target.id]).map_err(sql_err)?;
      insert_patches(&tx, &target.id, &patches)?;
      tx.commit().map_err(sql_err)?;
      return Ok(Created { id: target.id, fresh: false, changed: true, outcome: OUTCOME_UPDATED, reopened, card, similar: Vec::new() });
    }
    let mut pr_head_to_supersede: Vec<(String, u64)> = Vec::new();
    if card.reply_via != "hook" && card.action.is_none() && card.force_new != Some(true) {
      let dups = self.pr_head_duplicates(&card)?;
      if !dups.is_empty() {
        if !card.supersede {
          let (dup_row, dup_card) = &dups[0];
          let incoming_actor = agent_actor_of(&card.source);
          let ent = entity_key_of(&card);
          record_decision_event(
            &self.conn,
            &DecisionEventIn {
              ts: now_ms(),
              card_id: &dup_row.id,
              entity_key: ent.as_deref(),
              event: "deduplicated",
              actor: &incoming_actor,
              reason: Some("pr_head_duplicate"),
              text_len: Some(card_text_len(&card)),
              latency_ms: None,
              from_bucket: None,
              to_bucket: Some(priority_bucket(&card.priority)),
              dedupe_key: None,
            },
          );
          let dup_found = vec![found(dup_row, dup_card, None)];
          return Ok(Created {
            id: dup_row.id.clone(),
            fresh: false,
            changed: false,
            outcome: OUTCOME_DUPLICATE,
            reopened: false,
            card: dup_card.clone(),
            similar: dup_found,
          });
        }
        for (dup_row, dup_card) in dups {
          if !self.has_undelivered_owner_message(&dup_row.id, &dup_card.reply_via)? {
            let seq = self.next_seq(&dup_row.id)?;
            pr_head_to_supersede.push((dup_row.id, seq));
          }
        }
      }
    }
    if pr_head_to_supersede.is_empty() {
      let similar = self.similar(&card, !patches.is_empty())?;
      if let Some(best) = similar.first().map(|f| f.card_id.clone()) {
        let incoming_actor = agent_actor_of(&card.source);
        let ent = entity_key_of(&card);
        record_decision_event(
          &self.conn,
          &DecisionEventIn {
            ts: now_ms(),
            card_id: &best,
            entity_key: ent.as_deref(),
            event: "deduplicated",
            actor: &incoming_actor,
            reason: Some("similar_card"),
            text_len: Some(card_text_len(&card)),
            latency_ms: None,
            from_bucket: None,
            to_bucket: Some(priority_bucket(&card.priority)),
            dedupe_key: None,
          },
        );
        return Ok(Created { id: best, fresh: false, changed: false, outcome: OUTCOME_SIMILAR, reopened: false, card, similar });
      }
    }
    let tx = self.conn.transaction().map_err(sql_err)?;
    let created_now = now_ms();
    let creator_actor = agent_actor_of(&card.source);
    let ent = entity_key_of(&card);
    if card.supersede && card.reply_via == "hook" {
      if let Some(session) = &card.source.session {
        let hook_closed_ids: Vec<String> = {
          let mut s = tx
            .prepare(
              "SELECT id FROM cards WHERE state='open'
                 AND json_extract(card,'$.reply_via')='hook'
                 AND json_extract(card,'$.source.agent')=?1 AND json_extract(card,'$.source.session')=?2",
            )
            .map_err(sql_err)?;
          let collected = s
            .query_map(params![card.source.agent, session], |r| r.get(0))
            .map_err(sql_err)?
            .collect::<Result<Vec<String>, _>>()
            .map_err(sql_err)?;
          collected
        };
        tx.execute(
          "DELETE FROM push_targets WHERE card_id IN (SELECT id FROM cards WHERE state='open'
             AND json_extract(card,'$.reply_via')='hook'
             AND json_extract(card,'$.source.agent')=?1 AND json_extract(card,'$.source.session')=?2)",
          params![card.source.agent, session],
        )
        .map_err(sql_err)?;
        tx.execute(
          "UPDATE cards SET state='closed', closed_reason=?1 WHERE state='open'
             AND json_extract(card,'$.reply_via')='hook'
             AND json_extract(card,'$.source.agent')=?2 AND json_extract(card,'$.source.session')=?3",
          params![CLOSED_SUPERSEDED, card.source.agent, session],
        )
        .map_err(sql_err)?;
        for old_id in hook_closed_ids {
          record_decision_event(
            &tx,
            &DecisionEventIn {
              ts: created_now,
              card_id: &old_id,
              entity_key: None,
              event: "auto_closed",
              actor: &creator_actor,
              reason: Some("superseded"),
              text_len: None,
              latency_ms: None,
              from_bucket: None,
              to_bucket: None,
              dedupe_key: None,
            },
          );
        }
      }
    }
    tx.execute(
      "INSERT INTO cards(id, created_ms, card, state) VALUES(?1, ?2, ?3, 'open')",
      params![id, created_now, serde_json::to_string(&card).map_err(json_err)?],
    )
    .map_err(sql_err)?;
    insert_patches(&tx, &id, &patches)?;
    let created_dedupe = format!("created:{id}");
    record_decision_event(
      &tx,
      &DecisionEventIn {
        ts: created_now,
        card_id: &id,
        entity_key: ent.as_deref(),
        event: "created",
        actor: &creator_actor,
        reason: None,
        text_len: Some(card_text_len(&card)),
        latency_ms: None,
        from_bucket: None,
        to_bucket: Some(priority_bucket(&card.priority)),
        dedupe_key: Some(&created_dedupe),
      },
    );
    if !pr_head_to_supersede.is_empty() {
      let actor = format_actor(
        &MutationAuth {
          creator: &card.creator,
          scope: None,
          caller_dir: card.source.cwd.as_deref(),
          caller_agent: (!card.source.agent.is_empty()).then_some(card.source.agent.as_str()),
        },
        true,
      );
      let reason = format!("Superseded by card {id}");
      for (old_id, seq) in pr_head_to_supersede {
        let event = Event {
          card_id: old_id.clone(),
          kind: "answer".into(),
          seq,
          dismissed: true,
          withdrawn: true,
          note: Some(reason.clone()),
          via: Some("agent".into()),
          actor: Some(actor.clone()),
          superseded_by: Some(id.clone()),
          ..Default::default()
        };
        tx.execute(
          "INSERT INTO events(card_id, seq, json, at_ms) VALUES(?1, ?2, ?3, ?4)",
          params![old_id, seq as i64, serde_json::to_string(&event).map_err(json_err)?, created_now],
        )
        .map_err(sql_err)?;
        tx.execute(
          "UPDATE cards SET state='closed', closed_reason=?2, updated_ms=?3 WHERE id=?1 AND state IN ('open','deferred')",
          params![old_id, CLOSED_WITHDRAWN, created_now],
        )
        .map_err(sql_err)?;
        tx.execute(
          "INSERT OR REPLACE INTO deliveries(card_id, seq, state, via, detail, at_ms) VALUES(?1, ?2, 'delivered', 'agent', '', ?3)",
          params![old_id, seq as i64, created_now],
        )
        .map_err(sql_err)?;
        tx.execute("DELETE FROM push_targets WHERE card_id=?1", [&old_id]).map_err(sql_err)?;
        let ac_dedupe = format!("auto_closed:{old_id}:{seq}");
        record_decision_event(
          &tx,
          &DecisionEventIn {
            ts: created_now,
            card_id: &old_id,
            entity_key: ent.as_deref(),
            event: "auto_closed",
            actor: &creator_actor,
            reason: Some("superseded"),
            text_len: None,
            latency_ms: None,
            from_bucket: None,
            to_bucket: None,
            dedupe_key: Some(&ac_dedupe),
          },
        );
      }
    }
    tx.commit().map_err(sql_err)?;
    Ok(Created { id, fresh: true, changed: true, outcome: OUTCOME_CREATED, reopened: false, card, similar: Vec::new() })
  }

  fn pr_head_duplicates(&self, card: &CardIn) -> Result<Vec<(Row, CardIn)>, String> {
    if extract_head_sha(card).is_none() || card_pr_refs(card).is_empty() {
      return Ok(Vec::new());
    }
    let mut stmt = self
      .conn
      .prepare(&format!(
        "SELECT {CARD_COLS} FROM cards WHERE state IN ('open','deferred')
           AND COALESCE(json_extract(card,'$.reply_via'),'')!='hook'
         ORDER BY created_ms DESC, rowid DESC"
      ))
      .map_err(sql_err)?;
    let rows = stmt.query_map([], row).map_err(sql_err)?.collect::<Result<Vec<_>, _>>().map_err(sql_err)?;
    let mut out = Vec::new();
    for r in rows {
      let old: CardIn = serde_json::from_str(&r.card).map_err(json_err)?;
      if old.action.is_some() {
        continue;
      }
      if cards_match_pr_head(card, &old) {
        out.push((r, old));
      }
    }
    Ok(out)
  }

  fn resolve(&self, id: &str) -> Result<Option<String>, String> {
    self
      .conn
      .query_row(
        "SELECT id FROM cards WHERE id=?1 UNION ALL SELECT card_id FROM aliases WHERE alias=?1 LIMIT 1",
        [id],
        |r| r.get(0),
      )
      .optional()
      .map_err(sql_err)
  }

  pub fn canon(&self, id: &str) -> Result<String, String> {
    self.resolve(id)?.ok_or_else(|| "unknown card".to_owned())
  }

  fn resend_target(&self, card: &CardIn) -> Result<Option<(Row, CardIn)>, String> {
    if card.reply_via == "hook" {
      return Ok(None);
    }
    let canon = if let Some(r) = &card.replaces {
      self.resolve(r)?
    } else if let Some(key) = &card.key {
      self
        .conn
        .query_row(
          "SELECT id FROM cards WHERE json_extract(card,'$.key')=?1 AND json_extract(card,'$.source.agent')=?2
             AND json_extract(card,'$.source.cwd') IS ?3 AND COALESCE(json_extract(card,'$.reply_via'),'')!='hook'
           ORDER BY created_ms DESC, rowid DESC LIMIT 1",
          params![key, card.source.agent, card.source.cwd],
          |r| r.get(0),
        )
        .optional()
        .map_err(sql_err)?
    } else {
      None
    };
    let Some(row) = canon.map(|c| self.raw(&c)).transpose()?.flatten() else { return Ok(None) };
    let old: CardIn = serde_json::from_str(&row.card).map_err(json_err)?;
    Ok((old.reply_via != "hook" && old.action.is_none()).then_some((row, old)))
  }

  fn similar(&self, card: &CardIn, carries_patches: bool) -> Result<Vec<Found>, String> {
    if card.force_new == Some(true)
      || card.action.is_some()
      || card.reply_via == "hook"
      || matches!(card.kind.as_str(), "review" | "release" | "check")
      || card.diff.is_some()
      || !card.diffs.is_empty()
      || carries_patches
    {
      return Ok(Vec::new());
    }
    let since = now_ms() - SIMILAR_WINDOW_MS;
    let mut stmt = self
      .conn
      .prepare(&format!(
        "SELECT {CARD_COLS} FROM cards WHERE state IN ('answered','dismissed','open','deferred') AND created_ms>=?1
           AND COALESCE(json_extract(card,'$.reply_via'),'')!='hook' ORDER BY created_ms DESC, rowid DESC LIMIT {SIMILAR_SCAN}"
      ))
      .map_err(sql_err)?;
    let rows = stmt.query_map([since], row).map_err(sql_err)?.collect::<Result<Vec<_>, _>>().map_err(sql_err)?;
    let mut hits = Vec::new();
    for r in rows {
      let old: CardIn = serde_json::from_str(&r.card).map_err(json_err)?;
      if old.reply_via == "hook" || old.action.is_some() || old.diff.is_some() || !old.diffs.is_empty() || !self.patch_info(&r.id)?.is_empty() {
        continue;
      }
      if let Some(score) = similarity(card, &old) {
        let answer = parse_answer(&r)?;
        hits.push((score, found(&r, &old, answer.as_ref())));
      }
    }
    Ok(hits.into_iter().take(SIMILAR_MAX).map(|(_, f)| f).collect())
  }

  pub fn find(
    &self,
    task: Option<&str>,
    key_prefix: Option<&str>,
    query: Option<&str>,
    limit: usize,
  ) -> Result<Vec<Found>, String> {
    let wanted = task.map(|t| task_ids(Some(t), t)).filter(|ids| !ids.is_empty());
    let key_prefix = key_prefix.filter(|p| !p.is_empty());
    let tokens: Vec<String> = query.unwrap_or("").split_whitespace().map(str::to_lowercase).collect();
    let limit = limit.clamp(1, FIND_MAX);
    let mut stmt = self
      .conn
      .prepare(&format!(
        "SELECT {CARD_COLS} FROM cards WHERE state IN ('answered','dismissed') ORDER BY created_ms DESC, rowid DESC LIMIT {FIND_SCAN}"
      ))
      .map_err(sql_err)?;
    let mut rows = stmt.query([]).map_err(sql_err)?;
    let mut out = Vec::new();
    while let Some(raw) = rows.next().map_err(sql_err)? {
      let r = row(raw).map_err(sql_err)?;
      let c: CardIn = serde_json::from_str(&r.card).map_err(json_err)?;
      if c.reply_via == "hook" {
        continue;
      }
      if let Some(ids) = &wanted {
        if task_ids(c.links.task.as_deref(), &c.title).is_disjoint(ids) {
          continue;
        }
      }
      if let Some(p) = key_prefix {
        if !c.key.as_deref().is_some_and(|k| k.starts_with(p)) {
          continue;
        }
      }
      let answer = parse_answer(&r)?;
      if !tokens.is_empty() {
        let text = [
          Some(c.title.as_str()),
          c.question.as_deref(),
          c.context.as_deref(),
          answer.as_ref().and_then(|a| a.choice_label.as_deref()),
          answer.as_ref().and_then(|a| a.free_text.as_deref()),
          answer.as_ref().and_then(|a| a.note.as_deref()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
        if !tokens.iter().all(|t| text.contains(t.as_str())) {
          continue;
        }
      }
      out.push(found(&r, &c, answer.as_ref()));
      if out.len() == limit {
        break;
      }
    }
    Ok(out)
  }

  fn raw(&self, id: &str) -> Result<Option<Row>, String> {
    self.conn.query_row(&format!("SELECT {CARD_COLS} FROM cards WHERE id=?1"), [id], row).optional().map_err(sql_err)
  }

  fn answered_ms(&self, r: &Row, seq: u64) -> Result<i64, String> {
    answered_ms_in(&self.conn, r, seq)
  }

  pub fn is_delivered(&self, id: &str, seq: u64) -> bool {
    matches!(self.delivery_state(id, seq).ok().flatten().as_deref(), Some("delivered" | "sent"))
  }

  fn delivery_state(&self, id: &str, seq: u64) -> Result<Option<String>, String> {
    delivery_state_in(&self.conn, id, seq)
  }

  fn unpicked(&self, r: &Row, c: &CardIn, answer: Option<&Event>, now: i64) -> Result<bool, String> {
    let Some(a) = answer.filter(|a| !a.deferred && matches!(r.state.as_str(), "answered" | "dismissed")) else {
      return Ok(false);
    };
    if !expects_agent(c) || matches!(self.delivery_state(&r.id, a.seq)?.as_deref(), Some("delivered" | "sent")) {
      return Ok(false);
    }
    let age = now - self.answered_ms(r, a.seq)?;
    Ok(age > UNPICKED_MS && age <= UNPICKED_WINDOW_MS)
  }

  fn reopened_view(&self, r: &Row) -> Result<Option<ReopenedView>, String> {
    if !is_live(&r.state) {
      return Ok(None);
    }
    let marks: (Option<i64>, Option<i64>) = self
      .conn
      .query_row("SELECT reopened_ms, reopened_seq FROM cards WHERE id=?1", [&r.id], |m| Ok((m.get(0)?, m.get(1)?)))
      .map_err(sql_err)?;
    let (Some(at_ms), Some(seq)) = marks else { return Ok(None) };
    let previous = self
      .events(&r.id)?
      .into_iter()
      .rev()
      .find(|e| e.seq <= seq as u64 && e.kind == "answer" && !e.deferred);
    Ok(Some(ReopenedView { at_ms, previous }))
  }

  fn view(&self, r: Row, now: i64) -> Result<CardView, String> {
    let c: CardIn = serde_json::from_str(&r.card).map_err(json_err)?;
    let answer = r.answer.as_deref().map(serde_json::from_str::<Event>).transpose().map_err(json_err)?;
    let live = is_live(&r.state);
    let patches = self.patch_info(&r.id)?;
    let first_patch = self
      .conn
      .query_row("SELECT text FROM patches WHERE card_id=?1 ORDER BY idx LIMIT 1", [&r.id], |t| t.get::<_, String>(0))
      .optional()
      .map_err(sql_err)?;
    let push = self.push_reachable(&r.id)?;
    let delivery = self
      .conn
      .query_row(
        "SELECT state, via, detail, at_ms FROM deliveries WHERE card_id=?1 ORDER BY seq DESC LIMIT 1",
        [&r.id],
        |t| Ok(DeliveryView { state: t.get(0)?, via: t.get(1)?, detail: t.get(2)?, at_ms: t.get(3)? }),
      )
      .optional()
      .map_err(sql_err)?;
    let mut stmt = self
      .conn
      .prepare("SELECT seq, author, text, file, line, side, created_ms, reply_to FROM messages WHERE card_id=?1 ORDER BY seq")
      .map_err(sql_err)?;
    let messages = stmt
      .query_map([&r.id], |m| {
        Ok(MessageView {
          seq: m.get::<_, i64>(0)? as u64,
          author: m.get(1)?,
          text: m.get(2)?,
          file: m.get(3)?,
          line: m.get::<_, Option<i64>>(4)?.map(|l| l as u32),
          side: m.get(5)?,
          reply_to: m.get::<_, Option<i64>>(7)?.map(|r| r as u64),
          created_ms: m.get(6)?,
          delivered: false,
        })
      })
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;
    let rev = self.revision(&r, &messages)?;
    let unpicked = self.unpicked(&r, &c, answer.as_ref(), now)?;
    let action = self.action_view(&r.id, &c)?;
    let withdrawn = self.withdrawn_view(&r)?;
    let reopened = self.reopened_view(&r)?;
    let manual_rank = r.manual_rank.filter(|_| is_live(&r.state));
    Ok(CardView {
      id: r.id,
      created_ms: r.created_ms,
      session_gone: r.session_gone,
      closed_reason: r.closed_reason,
      can_reply: live && (c.reply_via == "mcp" || c.reply_via == "cli"),
      listening: false,
      push,
      delivery,
      state: r.state,
      source: c.source,
      kind: c.kind,
      blocking: c.blocking,
      title: c.title,
      context: c.context,
      question: c.question,
      facts: c.facts,
      options: c.options,
      diff: c.diff,
      diffs: c.diffs,
      patches,
      updated_ms: r.updated_ms,
      checks: c.checks,
      links: c.links,
      reply_via: c.reply_via,
      answer,
      messages,
      unpicked,
      reopened,
      priority: c.priority.unwrap_or_else(|| DEFAULT_PRIORITY.into()),
      manual_rank,
      withdrawn,
      action,
      rev,
      code: c.code,
      first_patch,
    })
  }

  fn push_reachable(&self, id: &str) -> Result<bool, String> {
    let mut stmt = self.conn.prepare("SELECT kind, endpoint FROM push_targets WHERE card_id=?1").map_err(sql_err)?;
    let targets = stmt
      .query_map([id], |t| Ok((t.get::<_, String>(0)?, t.get::<_, String>(1)?)))
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;
    Ok(targets.iter().any(|(kind, endpoint)| endpoint_alive(kind, endpoint)))
  }

  fn withdrawn_view(&self, r: &Row) -> Result<Option<WithdrawnView>, String> {
    if r.state != "closed" || r.closed_reason.as_deref() != Some(CLOSED_WITHDRAWN) {
      return Ok(None);
    }
    let found = self
      .conn
      .query_row(
        "SELECT json, at_ms FROM events WHERE card_id=?1 AND json_extract(json,'$.withdrawn')=1 ORDER BY seq DESC LIMIT 1",
        [&r.id],
        |t| Ok((t.get::<_, String>(0)?, t.get::<_, Option<i64>>(1)?)),
      )
      .optional()
      .map_err(sql_err)?;
    let Some((json, at)) = found else { return Ok(None) };
    let event: Event = serde_json::from_str(&json).map_err(json_err)?;
    Ok(Some(WithdrawnView {
      reason: event.note.unwrap_or_default(),
      at_ms: at.or(r.updated_ms).unwrap_or(r.created_ms),
      actor: event.actor,
      superseded_by: event.superseded_by,
    }))
  }

  fn revision(&self, r: &Row, messages: &[MessageView]) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut put = |s: &str| {
      h.update((s.len() as u64).to_be_bytes());
      h.update(s.as_bytes());
    };
    let stable = match serde_json::from_str::<CardIn>(&r.card) {
      Ok(c) if c.priority.is_some() || !c.creator.is_empty() => {
        serde_json::to_string(&CardIn { priority: None, creator: Vec::new(), ..c }).map_err(json_err)?
      }
      _ => r.card.clone(),
    };
    put(&stable);
    put(&r.state);
    put(if r.session_gone { "gone" } else { "live" });
    for m in messages {
      put(&m.author);
      put(&m.text);
    }
    put("patches");
    for p in self.patches(&r.id)? {
      put(&p.label);
      put(&p.text);
    }
    Ok(tmgr_phone::hex(&h.finalize()))
  }

  fn patch_info(&self, id: &str) -> Result<Vec<PatchInfo>, String> {
    self
      .conn
      .prepare("SELECT label, length(CAST(text AS BLOB)) FROM patches WHERE card_id=?1 ORDER BY idx")
      .map_err(sql_err)?
      .query_map([id], |m| Ok(PatchInfo { label: m.get(0)?, bytes: m.get::<_, i64>(1)? as u64 }))
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)
  }

  pub fn patches(&self, id: &str) -> Result<Vec<PatchIn>, String> {
    let id = self.canon(id)?;
    self
      .conn
      .prepare("SELECT label, text FROM patches WHERE card_id=?1 ORDER BY idx")
      .map_err(sql_err)?
      .query_map([&id], |m| Ok(PatchIn { label: m.get(0)?, text: m.get(1)? }))
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)
  }

  pub fn get(&self, id: &str) -> Result<Option<CardView>, String> {
    self.get_at(id, now_ms())
  }

  pub fn get_at(&self, id: &str, now: i64) -> Result<Option<CardView>, String> {
    let Some(id) = self.resolve(id)? else { return Ok(None) };
    self.raw(&id)?.map(|r| self.view(r, now)).transpose()
  }

  pub fn list(&self) -> Result<Vec<CardView>, String> {
    self.list_at(now_ms())
  }

  pub fn list_at(&self, now: i64) -> Result<Vec<CardView>, String> {
    let mut stmt = self
      .conn
      .prepare(&format!(
        "SELECT {CARD_COLS} FROM cards WHERE state IN ('open','deferred') OR id IN
           (SELECT id FROM cards WHERE state NOT IN ('open','deferred') ORDER BY created_ms DESC LIMIT {LIST_FINISHED})
           OR (state='closed' AND closed_reason='{CLOSED_WITHDRAWN}' AND updated_ms >= ?1)
         ORDER BY created_ms DESC"
      ))
      .map_err(sql_err)?;
    let rows = stmt.query_map([now - WITHDRAWN_LIST_MS], row).map_err(sql_err)?.collect::<Result<Vec<_>, _>>().map_err(sql_err)?;
    rows.into_iter().map(|r| self.view(r, now)).collect()
  }

  pub fn open_count(&self) -> usize {
    self
      .conn
      .query_row("SELECT COUNT(*) FROM cards WHERE state IN ('open','deferred')", [], |r| r.get::<_, i64>(0))
      .unwrap_or(0) as usize
  }

  fn next_seq(&self, id: &str) -> Result<u64, String> {
    let n: i64 = self
      .conn
      .query_row("SELECT COALESCE(MAX(seq),0)+1 FROM events WHERE card_id=?1", [id], |r| r.get(0))
      .map_err(sql_err)?;
    Ok(n as u64)
  }

  fn next_message_seq(&self, id: &str) -> Result<i64, String> {
    self
      .conn
      .query_row("SELECT COALESCE(MAX(seq),0)+1 FROM messages WHERE card_id=?1", [id], |r| r.get(0))
      .map_err(sql_err)
  }

  fn live_card(&self, id: &str) -> Result<(Row, CardIn), String> {
    let r = self.raw(id)?.ok_or_else(|| "unknown card".to_owned())?;
    if !is_live(&r.state) {
      return Err("the card is already closed".into());
    }
    let c = serde_json::from_str(&r.card).map_err(json_err)?;
    Ok((r, c))
  }

  pub fn pending_task_comments(&self) -> Result<Vec<PendingTaskComment>, String> {
    self.pending_task_comments_at(now_ms())
  }

  fn pending_task_comments_at(&self, now: i64) -> Result<Vec<PendingTaskComment>, String> {
    let mut out = self.pending_answer_comments()?;
    out.extend(self.pending_phone_messages(now)?);
    Ok(out)
  }

  fn pending_phone_messages(&self, now: i64) -> Result<Vec<PendingTaskComment>, String> {
    let mut stmt = self
      .conn
      .prepare(
        "SELECT e.card_id, e.seq, e.json FROM events e
         WHERE json_extract(e.json,'$.type')='message' AND json_extract(e.json,'$.via')='phone'
           AND NOT EXISTS(SELECT 1 FROM deliveries d WHERE d.card_id=e.card_id AND d.seq=e.seq AND d.state='delivered')
           AND NOT EXISTS(SELECT 1 FROM task_comments t WHERE t.card_id=e.card_id AND t.seq=e.seq)",
      )
      .map_err(sql_err)?;
    let found = stmt
      .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64, r.get::<_, String>(2)?)))
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;
    let mut out: Vec<(i64, PendingTaskComment)> = Vec::new();
    for (card_id, seq, json) in found {
      let (Some(r), Ok(event)) = (self.raw(&card_id)?, serde_json::from_str::<Event>(&json)) else { continue };
      let Ok(c) = serde_json::from_str::<CardIn>(&r.card) else { continue };
      let Some(created) = self.owner_messages(&card_id)?.into_iter().find(|m| m.2 == seq).map(|m| m.1) else { continue };
      let age = now - created;
      let sent = self.delivery_state(&card_id, seq)?.as_deref() == Some("sent");
      if sent && c.reply_via != "mcp" {
        continue;
      }
      if !expects_agent(&c) || age > UNPICKED_WINDOW_MS || !(age > UNPICKED_MS || !is_live(&r.state)) {
        continue;
      }
      let Some((origin, workspace, task_id)) = cloud_task(&c) else { continue };
      let body = message_comment_body(&c, event.text.as_deref().unwrap_or_default(), event.reply_quote.as_deref(), &card_id, seq);
      out.push((created, PendingTaskComment { card_id, seq, task_id, origin, workspace, body }));
    }
    out.sort_by_key(|(created, _)| *created);
    Ok(out.into_iter().map(|(_, p)| p).collect())
  }

  fn pending_answer_comments(&self) -> Result<Vec<PendingTaskComment>, String> {
    let mut stmt = self
      .conn
      .prepare(&format!(
        "SELECT {CARD_COLS} FROM cards c WHERE state IN ('answered','dismissed') AND answer IS NOT NULL
           AND NOT EXISTS(SELECT 1 FROM task_comments t WHERE t.card_id=c.id AND t.seq=json_extract(c.answer, '$.seq'))
         ORDER BY created_ms, rowid"
      ))
      .map_err(sql_err)?;
    let rows = stmt.query_map([], row).map_err(sql_err)?.collect::<Result<Vec<_>, _>>().map_err(sql_err)?;
    let mut out = Vec::new();
    for r in rows {
      let (Some(a), Ok(c)) = (parse_answer(&r)?, serde_json::from_str::<CardIn>(&r.card)) else { continue };
      let text = a.free_text.as_deref().is_some_and(|t| !t.trim().is_empty());
      if a.deferred || (a.dismissed && !text) || !expects_agent(&c) {
        continue;
      }
      let Some((origin, workspace, task_id)) = cloud_task(&c) else { continue };
      out.push(PendingTaskComment { body: comment_body(&c, &a, &r.id), card_id: r.id, seq: a.seq, task_id, origin, workspace });
    }
    Ok(out)
  }

  pub fn mark_task_comment(&self, card_id: &str, seq: u64) -> Result<(), String> {
    self
      .conn
      .execute(
        "INSERT OR IGNORE INTO task_comments(card_id, seq, posted_ms) VALUES(?1, ?2, ?3)",
        params![card_id, seq as i64, now_ms()],
      )
      .map(drop)
      .map_err(sql_err)
  }

  pub fn skip_task_comment(&self, card_id: &str, seq: u64, reason: &str) -> Result<(), String> {
    let reason: String = reason.chars().take(64).collect();
    self
      .conn
      .execute(
        "INSERT OR IGNORE INTO task_comments(card_id, seq, posted_ms, skipped) VALUES(?1, ?2, 0, ?3)",
        params![card_id, seq as i64, reason],
      )
      .map(drop)
      .map_err(sql_err)
  }

  fn comment_skipped(&self, card_id: &str, seq: u64) -> Result<Option<String>, String> {
    self
      .conn
      .query_row("SELECT skipped FROM task_comments WHERE card_id=?1 AND seq=?2", params![card_id, seq as i64], |r| r.get(0))
      .optional()
      .map(Option::flatten)
      .map_err(sql_err)
  }

  pub fn pending_delivery(&self) -> Result<Vec<PendingDelivery>, String> {
    self.pending_delivery_at(now_ms())
  }

  fn pending_delivery_at(&self, now: i64) -> Result<Vec<PendingDelivery>, String> {
    let mut out = self
      .unpicked_pending_rows()?
      .into_iter()
      .filter(|p| now - p.answered_ms <= UNPICKED_WINDOW_MS)
      .collect::<Vec<_>>();
    out.sort_by(|x, y| x.answered_ms.cmp(&y.answered_ms).then_with(|| x.card_id.cmp(&y.card_id)));
    Ok(out)
  }

  fn unpicked_pending_rows(&self) -> Result<Vec<PendingDelivery>, String> {
    let mut stmt = self
      .conn
      .prepare(&format!("SELECT {CARD_COLS} FROM cards WHERE state IN ('answered','dismissed') AND answer IS NOT NULL"))
      .map_err(sql_err)?;
    let rows = stmt.query_map([], row).map_err(sql_err)?.collect::<Result<Vec<_>, _>>().map_err(sql_err)?;
    let mut out = Vec::new();
    for r in rows {
      let (Some(a), Ok(c)) = (parse_answer(&r)?, serde_json::from_str::<CardIn>(&r.card)) else { continue };
      let state = self.delivery_state(&r.id, a.seq)?;
      if a.deferred || !expects_agent(&c) || matches!(state.as_deref(), Some("delivered" | "sent")) {
        continue;
      }
      let answered_ms = self.answered_ms(&r, a.seq)?;
      out.push(PendingDelivery {
        answered_ms,
        task: c.links.task.clone().or_else(|| title_key(&c.title)),
        delivery_state: state.unwrap_or_else(|| "none".into()),
        comment_skipped: self.comment_skipped(&r.id, a.seq)?,
        card_id: r.id,
        seq: a.seq,
        title: c.title,
      });
    }
    out.sort_by(|x, y| x.answered_ms.cmp(&y.answered_ms).then_with(|| x.card_id.cmp(&y.card_id)));
    Ok(out)
  }

  pub fn drain_pending(
    &mut self,
    card_ids: &[String],
    older_than_ms: Option<u64>,
    all: bool,
    expire: bool,
    reason: Option<&str>,
  ) -> Result<Vec<DrainedDelivery>, String> {
    self.drain_pending_at(now_ms(), card_ids, older_than_ms, all, expire, reason)
  }

  fn drain_pending_at(
    &mut self,
    now: i64,
    card_ids: &[String],
    older_than_ms: Option<u64>,
    all: bool,
    expire: bool,
    reason: Option<&str>,
  ) -> Result<Vec<DrainedDelivery>, String> {
    if card_ids.is_empty() && older_than_ms.is_none() && !all {
      return Err("specify card ids, older_than_ms, or all".into());
    }
    let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
    let mut filter_ids: Option<BTreeSet<String>> = None;
    if !card_ids.is_empty() {
      let mut set = BTreeSet::new();
      for raw in card_ids {
        let canon = canon_in(&tx, raw)?;
        set.insert(canon);
      }
      filter_ids = Some(set);
    }
    let min_age = older_than_ms.map(|ms| i64::try_from(ms).unwrap_or(i64::MAX));
    let via = if expire { "expired" } else { "drain" };
    let detail = reason
      .map(|r| cap(r, FIELD_MAX))
      .filter(|r| !r.is_empty())
      .unwrap_or_else(|| if expire { "expired".into() } else { "acked".into() });
    let rows = {
      let mut stmt = tx
        .prepare(&format!("SELECT {CARD_COLS} FROM cards WHERE state IN ('answered','dismissed') AND answer IS NOT NULL"))
        .map_err(sql_err)?;
      let collected = stmt.query_map([], row).map_err(sql_err)?.collect::<Result<Vec<_>, _>>().map_err(sql_err)?;
      collected
    };
    let mut candidates: Vec<(i64, String, u64, String)> = Vec::new();
    for r in rows {
      if let Some(ids) = &filter_ids {
        if !ids.contains(&r.id) {
          continue;
        }
      }
      let (Some(a), Ok(c)) = (parse_answer(&r)?, serde_json::from_str::<CardIn>(&r.card)) else { continue };
      if a.deferred || !expects_agent(&c) {
        continue;
      }
      let state = delivery_state_in(&tx, &r.id, a.seq)?;
      if matches!(state.as_deref(), Some("delivered" | "sent")) {
        continue;
      }
      let answered_ms = answered_ms_in(&tx, &r, a.seq)?;
      if let Some(age_ms) = min_age {
        if now.saturating_sub(answered_ms) < age_ms {
          continue;
        }
      }
      candidates.push((answered_ms, r.id, a.seq, c.title));
    }
    candidates.sort_by(|x, y| x.0.cmp(&y.0).then_with(|| x.1.cmp(&y.1)));
    let mut drained = Vec::with_capacity(candidates.len());
    for (_, card_id, seq, title) in candidates {
      tx.execute(
        "INSERT INTO deliveries(card_id, seq, state, via, detail, at_ms) VALUES(?1, ?2, 'delivered', ?3, ?4, ?5)
         ON CONFLICT(card_id, seq) DO UPDATE SET state='delivered', via=?3, detail=?4, at_ms=?5
         WHERE state NOT IN ('delivered','sent')",
        params![card_id, seq as i64, via, detail, now],
      )
      .map_err(sql_err)?;
      if expire {
        let exp_dedupe = format!("auto_expired:{card_id}:{seq}");
        record_decision_event(
          &tx,
          &DecisionEventIn {
            ts: now,
            card_id: &card_id,
            entity_key: None,
            event: "auto_expired",
            actor: "system",
            reason: Some("expired"),
            text_len: None,
            latency_ms: None,
            from_bucket: None,
            to_bucket: None,
            dedupe_key: Some(&exp_dedupe),
          },
        );
      }
      drained.push(DrainedDelivery { card_id, seq, title, via: via.to_owned() });
    }
    tx.commit().map_err(sql_err)?;
    Ok(drained)
  }

  pub fn reassign_pending(
    &mut self,
    card_id: &str,
    runner_session: Option<&str>,
    reason: Option<&str>,
  ) -> Result<(String, Event), String> {
    if let Some(session) = runner_session {
      if !tmgr_ipc::proto::valid_session_id(session) {
        return Err("invalid runner session id".into());
      }
    }
    let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
    let canon = canon_in(&tx, card_id)?;
    let r = tx
      .query_row(&format!("SELECT {CARD_COLS} FROM cards WHERE id=?1"), [&canon], row)
      .optional()
      .map_err(sql_err)?
      .ok_or_else(|| "unknown card".to_owned())?;
    if !matches!(r.state.as_str(), "answered" | "dismissed") {
      return Err("card has no final answer".into());
    }
    let a = parse_answer(&r)?.ok_or_else(|| "card has no final answer".to_owned())?;
    if a.deferred {
      return Err("card answer is deferred".into());
    }
    let c: CardIn = serde_json::from_str(&r.card).map_err(json_err)?;
    if !expects_agent(&c) {
      return Err("card does not expect agent delivery".into());
    }
    let state = delivery_state_in(&tx, &canon, a.seq)?;
    if matches!(state.as_deref(), Some("delivered" | "sent")) {
      return Err("card answer was already delivered".into());
    }
    let now = now_ms();
    match runner_session {
      Some(session) => {
        let detail = reason
          .map(|v| cap(v, FIELD_MAX))
          .filter(|v| !v.is_empty())
          .unwrap_or_else(|| "reassigned".into());
        tx.execute("DELETE FROM push_targets WHERE card_id=?1", [&canon]).map_err(sql_err)?;
        tx.execute(
          "INSERT INTO push_targets(card_id, endpoint, kind, token, session, updated_ms) VALUES(?1, ?2, 'runner', NULL, ?3, ?4)",
          params![canon, format!("runner:{session}"), session, now],
        )
        .map_err(sql_err)?;
        tx.execute("UPDATE cards SET session_gone=0 WHERE id=?1", [&canon]).map_err(sql_err)?;
        tx.execute(
          "INSERT INTO deliveries(card_id, seq, state, via, detail, at_ms) VALUES(?1, ?2, 'queued', 'runner', ?3, ?4)
           ON CONFLICT(card_id, seq) DO UPDATE SET state='queued', via='runner', detail=?3, at_ms=?4
           WHERE state NOT IN ('delivered','sent')",
          params![canon, a.seq as i64, detail, now],
        )
        .map_err(sql_err)?;
      }
      None => {
        let detail = reason
          .map(|v| cap(v, FIELD_MAX))
          .filter(|v| !v.is_empty())
          .unwrap_or_else(|| "picked up".into());
        tx.execute(
          "INSERT INTO deliveries(card_id, seq, state, via, detail, at_ms) VALUES(?1, ?2, 'delivered', 'successor', ?3, ?4)
           ON CONFLICT(card_id, seq) DO UPDATE SET state='delivered', via='successor', detail=?3, at_ms=?4
           WHERE state NOT IN ('delivered','sent')",
          params![canon, a.seq as i64, detail, now],
        )
        .map_err(sql_err)?;
      }
    }
    tx.commit().map_err(sql_err)?;
    Ok((canon, a))
  }

  pub fn answer(&mut self, id: &str, a: AnswerIn) -> Result<(Event, CardIn), String> {
    let id = &self.canon(id)?;
    let (row, card) = self.live_card(id)?;
    if let Some(seen) = a.seen_ms.filter(|_| !a.dismissed && !a.deferred) {
      if seen != row.updated_ms.unwrap_or(row.created_ms) {
        return Err("the card changed since you opened it; review it and answer again".into());
      }
    }
    if card.action.is_some() {
      return self.answer_action(id, card, a);
    }
    if a.action.is_some() {
      return Err("this card has no action".into());
    }
    let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
    let done = self.write_answer(&tx, id, card, a, None)?;
    tx.commit().map_err(sql_err)?;
    Ok(done)
  }

  pub fn dismiss_cards(&mut self, ids: &[String]) -> Result<Vec<Event>, String> {
    let mut live: Vec<String> = Vec::new();
    for id in ids {
      let Ok(canon) = self.canon(id) else { continue };
      if self.raw(&canon)?.is_some_and(|r| is_live(&r.state)) && !live.contains(&canon) {
        live.push(canon);
      }
    }
    let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
    let mut events = Vec::with_capacity(live.len());
    for id in &live {
      let (_, card) = self.live_card(id)?;
      let (event, _) = self.write_answer(&tx, id, card, AnswerIn { dismissed: true, ..Default::default() }, None)?;
      events.push(event);
    }
    tx.commit().map_err(sql_err)?;
    Ok(events)
  }

  fn write_answer(
    &self,
    conn: &Connection,
    id: &str,
    card: CardIn,
    a: AnswerIn,
    via: Option<(&str, &str)>,
  ) -> Result<(Event, CardIn), String> {
    let label_of = |c: &str| -> Result<Option<String>, String> {
      if card.options.is_empty() {
        return Ok(None);
      }
      let o = card.options.iter().find(|o| o.id == c).ok_or_else(|| "unknown option".to_owned())?;
      Ok(Some(o.label.clone()))
    };
    let picks = a.choices;
    let dup = picks.iter().enumerate().any(|(i, (id, _))| picks[..i].iter().any(|(o, _)| o == id));
    let first_ok = a.choice.is_none() || picks.first().is_none_or(|(id, _)| a.choice.as_ref() == Some(id));
    if picks.len() > tmgr_phone::MAX_CHOICES || dup || !first_ok {
      return Err("invalid choices".into());
    }
    let choice = cap_opt(a.choice, 64).or_else(|| picks.first().map(|(id, _)| id.clone()));
    let choice_label = match &choice {
      Some(c) => label_of(c)?,
      None => None,
    };
    let mut choices = Vec::new();
    for (id, note) in picks {
      let label = label_of(&id)?.unwrap_or_else(|| id.clone());
      choices.push(ChoiceOut { id, label, note: cap_opt(note, TEXT_MAX) });
    }
    let note = if choices.is_empty() { a.note } else { choices_note(&choices, a.note) };
    let mut line_comments = a.line_comments;
    line_comments.truncate(MAX_LINE_COMMENTS);
    for l in &mut line_comments {
      l.file = cap(&l.file, FIELD_MAX * 4);
      l.text = cap(&l.text, TEXT_MAX);
    }
    let seq = self.next_seq(id)?;
    let event = Event {
      card_id: id.to_owned(),
      kind: "answer".into(),
      seq,
      choice,
      choice_label,
      choices,
      note: cap_opt(note, TEXT_MAX),
      free_text: cap_opt(a.free_text, TEXT_MAX),
      line_comments,
      deferred: a.deferred && !a.dismissed,
      dismissed: a.dismissed,
      via: via.map(|(v, _)| v.to_owned()),
      via_fp: via.map(|(_, fp)| fp.to_owned()),
      ..Default::default()
    };
    let state = if event.dismissed {
      "dismissed"
    } else if event.deferred {
      "deferred"
    } else {
      "answered"
    };
    let relayed = a.relayed || via.is_some_and(|(v, _)| v == "relay" || v == "agent");
    let answer_reason = a.reason.clone();
    let now = now_ms();
    let json = serde_json::to_string(&event).map_err(json_err)?;
    conn
      .execute("INSERT INTO events(card_id, seq, json, at_ms) VALUES(?1, ?2, ?3, ?4)", params![id, seq as i64, json, now])
      .map_err(sql_err)?;
    conn.execute("UPDATE cards SET state=?2, answer=?3, reopened_ms=NULL, session_gone=CASE WHEN ?2='deferred' THEN session_gone ELSE 0 END WHERE id=?1", params![id, state, json])
      .map_err(sql_err)?;
    let actor = if relayed { "agent:relay" } else { "owner" };
    let text_len = event.free_text.as_deref().map_or(0, |s| s.chars().count())
      + event.note.as_deref().map_or(0, |s| s.chars().count());
    let latency_ms = card_created_ms(conn, id).map(|c| now.saturating_sub(c));
    let ent = entity_key_of(&card);
    let ev_dedupe = format!("{state}:{id}:{seq}");
    record_decision_event(
      conn,
      &DecisionEventIn {
        ts: now,
        card_id: id,
        entity_key: ent.as_deref(),
        event: state,
        actor,
        reason: answer_reason.as_deref(),
        text_len: (text_len > 0).then_some(text_len as i64),
        latency_ms,
        from_bucket: None,
        to_bucket: Some(priority_bucket(&card.priority)),
        dedupe_key: Some(&ev_dedupe),
      },
    );
    Ok((event, card))
  }

  #[cfg(test)]
  pub fn stored_phone_ack(&self, answer_id: &str) -> Option<String> {
    self.conn.query_row("SELECT ack FROM phone_answers WHERE answer_id=?1", [answer_id], |x| x.get(0)).ok()
  }

  pub fn set_phone_ack_result(&self, answer_id: &str, result: AckResult) -> Result<(), String> {
    let ack = StoredAck { result: result.as_str().to_owned(), winner: None, label: None, routed: true };
    self
      .conn
      .execute(
        "UPDATE phone_answers SET ack=?2 WHERE answer_id=?1",
        params![answer_id, serde_json::to_string(&ack).map_err(json_err)?],
      )
      .map(drop)
      .map_err(sql_err)
  }

  pub fn phone_answer(&mut self, r: &PhoneReq, now: i64) -> Result<PhoneOutcome, String> {
    self.conn.execute_batch("BEGIN IMMEDIATE").map_err(sql_err)?;
    match self.phone_answer_in(r, now) {
      Ok(out) => {
        if let Err(e) = self.conn.execute_batch("COMMIT") {
          let _ = self.conn.execute_batch("ROLLBACK");
          return Err(sql_err(e));
        }
        Ok(out)
      }
      Err(e) => {
        let _ = self.conn.execute_batch("ROLLBACK");
        Err(e)
      }
    }
  }

  fn phone_answer_in(&mut self, r: &PhoneReq, now: i64) -> Result<PhoneOutcome, String> {
    self
      .conn
      .execute("DELETE FROM phone_answers WHERE received_ms < ?1", [now - PHONE_ANSWER_KEEP_MS])
      .map_err(sql_err)?;
    let seen: Option<String> = self
      .conn
      .query_row("SELECT ack FROM phone_answers WHERE answer_id=?1", [&r.answer_id], |x| x.get(0))
      .optional()
      .map_err(sql_err)?;
    let record = |this: &Self, out: PhoneOutcome| -> Result<PhoneOutcome, String> {
      let ack = serde_json::to_string(&StoredAck {
        result: out.result.as_str().to_owned(),
        winner: out.winner.clone(),
        label: out.label.clone(),
        routed: false,
      })
      .map_err(json_err)?;
      this
        .conn
        .execute(
          "INSERT INTO phone_answers(answer_id, phone_fp, card_id, ack, received_ms) VALUES(?1, ?2, ?3, ?4, ?5)",
          params![r.answer_id, r.phone_fp, r.card_id, ack, now],
        )
        .map_err(sql_err)?;
      Ok(out)
    };
    let reject = |this: &Self, result| record(this, PhoneOutcome::rejected(result, None, None));
    if tmgr_phone::check_issued_at(r.issued_at, now).is_err() {
      if seen.is_some() {
        return Ok(PhoneOutcome::rejected(AckResult::Expired, None, None));
      }
      return reject(self, AckResult::Expired);
    }
    if let Some(stored) = seen {
      let first: StoredAck = serde_json::from_str(&stored).map_err(json_err)?;
      let result = if first.routed && first.result == AckResult::Changed.as_str() { AckResult::Changed } else { AckResult::Duplicate };
      return Ok(PhoneOutcome::rejected(result, first.winner, first.label));
    }
    if self.resolve(&r.card_id)?.as_deref() != Some(r.card_id.as_str()) {
      return reject(self, AckResult::Closed);
    }
    let Some(row) = self.raw(&r.card_id)? else { return reject(self, AckResult::Closed) };
    if !is_live(&row.state) {
      let ended = row.answer.as_deref().and_then(|a| serde_json::from_str::<Event>(a).ok());
      let (winner, label) = match ended {
        Some(e) => (
          Some(e.via_fp.clone().filter(|_| e.via.as_deref() == Some("phone")).unwrap_or_else(|| "desktop".into())),
          Some(event_label(&e)),
        ),
        None => (None, row.closed_reason.clone()),
      };
      return record(self, PhoneOutcome::rejected(AckResult::Closed, winner, label));
    }
    let card: CardIn = serde_json::from_str(&row.card).map_err(json_err)?;
    if card.action.is_some() {
      return reject(self, AckResult::NotEligible);
    }
    let view = self.view(row, now_ms())?;
    let target = delivery_target(&self.conn, &r.card_id).unwrap_or_default();
    let chat = r.action == tmgr_phone::Action::Chat;
    match phone::project(&view, &target) {
      Some(p) if (chat || p.digest == r.card_digest) && target == r.session => {}
      _ => return reject(self, AckResult::Changed),
    }
    if chat {
      if !phone::eligible(&view) || !expects_agent(&card) {
        return reject(self, AckResult::NotEligible);
      }
      let text = r.text.clone().filter(|t| !t.trim().is_empty() && tmgr_phone::check_text(t).is_ok());
      let Some(text) = text.filter(|_| r.choice.is_none()) else { return reject(self, AckResult::Invalid) };
      let fp = r.phone_fp.get(..8).unwrap_or(&r.phone_fp);
      let event =
        self.owner_message_in(&self.conn, &r.card_id, MessageIn { text, reply_to: r.reply_to, ..Default::default() }, Some(("phone", fp)))?;
      let out = PhoneOutcome {
        result: AckResult::Applied,
        winner: None,
        label: Some("Message".into()),
        applied: Some((event, card)),
        target,
      };
      return record(self, out);
    }
    if !phone::eligible(&view) {
      return reject(self, AckResult::NotEligible);
    }
    let (multi, notes) = phone::capabilities(&view);
    let Some(a) = phone_answer_in_of(r, &card, multi, notes) else { return reject(self, AckResult::Invalid) };
    let fp = r.phone_fp.get(..8).unwrap_or(&r.phone_fp);
    let (event, card) = self.write_answer(&self.conn, &r.card_id, card, a, Some(("phone", fp)))?;
    let label = event_label(&event);
    let out =
      PhoneOutcome { result: AckResult::Applied, winner: None, label: Some(label), applied: Some((event, card)), target };
    record(self, out)
  }

  pub fn owner_message(&mut self, id: &str, m: MessageIn) -> Result<Event, String> {
    let id = &self.canon(id)?;
    self.live_card(id)?;
    let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
    let event = self.owner_message_in(&tx, id, m, None)?;
    tx.commit().map_err(sql_err)?;
    Ok(event)
  }

  fn owner_message_in(
    &self,
    conn: &Connection,
    id: &str,
    m: MessageIn,
    via: Option<(&str, &str)>,
  ) -> Result<Event, String> {
    let text = cap(&m.text, TEXT_MAX);
    if text.is_empty() {
      return Err("text is required".into());
    }
    let file = cap_opt(m.file, FIELD_MAX * 4);
    let line = file.as_ref().and(m.line);
    let side = line.and(m.side).filter(|s| s == "old" || s == "new");
    let action = pick(m.action.as_deref().unwrap_or("reply"), &["reply", "fix"], "reply");
    let seq = self.next_seq(id)?;
    let event = Event {
      card_id: id.to_owned(),
      kind: "message".into(),
      seq,
      text: Some(text.clone()),
      thread: file.clone().zip(line).map(|(file, line)| ThreadRef { file, line, side: side.clone() }),
      action: Some(action),
      via: via.map(|(v, _)| v.to_owned()),
      via_fp: via.map(|(_, fp)| fp.to_owned()),
      ..Default::default()
    };
    let mseq = self.next_message_seq(id)?;
    let quoted = match m.reply_to.and_then(|r| i64::try_from(r).ok()) {
      Some(r) => conn
        .query_row("SELECT author, text FROM messages WHERE card_id=?1 AND seq=?2", params![id, r], |q| {
          Ok((r, q.get::<_, String>(0)?, q.get::<_, String>(1)?))
        })
        .optional()
        .map_err(sql_err)?,
      None => None,
    };
    let event = Event {
      reply_to: quoted.as_ref().map(|q| q.0 as u64),
      reply_quote: quoted.as_ref().map(|q| quote_of(&q.1, &q.2)),
      ..event
    };
    let msg_now = now_ms();
    conn
      .execute(
        "INSERT INTO events(card_id, seq, json) VALUES(?1, ?2, ?3)",
        params![id, seq as i64, serde_json::to_string(&event).map_err(json_err)?],
      )
      .map_err(sql_err)?;
    conn
      .execute(
        "INSERT INTO messages(card_id, seq, author, text, file, line, side, reply_to, created_ms) VALUES(?1, ?2, 'owner', ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, mseq, text, file, line.map(i64::from), side, event.reply_to.map(|r| r as i64), msg_now],
      )
      .map_err(sql_err)?;
    let meta: Option<(i64, String)> = conn
      .query_row("SELECT created_ms, card FROM cards WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
      .optional()
      .ok()
      .flatten();
    let (latency_ms, ent, bucket) = match meta {
      Some((created_ms, raw_card)) => {
        let parsed = serde_json::from_str::<CardIn>(&raw_card).ok();
        (
          Some(msg_now.saturating_sub(created_ms)),
          parsed.as_ref().and_then(entity_key_of),
          parsed.as_ref().map(|c| priority_bucket(&c.priority)),
        )
      }
      None => (None, None, None),
    };
    let reply_dedupe = format!("owner_replied:{id}:{seq}");
    record_decision_event(
      conn,
      &DecisionEventIn {
        ts: msg_now,
        card_id: id,
        entity_key: ent.as_deref(),
        event: "owner_replied",
        actor: "owner",
        reason: None,
        text_len: Some(text.chars().count() as i64),
        latency_ms,
        from_bucket: None,
        to_bucket: bucket,
        dedupe_key: Some(&reply_dedupe),
      },
    );
    Ok(event)
  }

  pub fn agent_message(
    &mut self,
    id: &str,
    text: Option<String>,
    lines: Vec<LineComment>,
  ) -> Result<String, String> {
    self.agent_reply(id, text, lines, None).map(|(id, _)| id)
  }

  pub fn agent_reply(
    &mut self,
    id: &str,
    text: Option<String>,
    lines: Vec<LineComment>,
    patch: Option<CardPatch>,
  ) -> Result<(String, Option<String>), String> {
    let id = &self.canon(id)?;
    let rows = self.thread_rows(id)?;
    let mut items: Vec<Item> = Vec::new();
    for l in lines.into_iter().take(MAX_LINE_COMMENTS) {
      let t = cap(&l.text, TEXT_MAX);
      if !t.is_empty() {
        let file = cap(&l.file, FIELD_MAX * 4);
        let side = resolve_side(&rows, &file, l.line, l.side.filter(|s| s == "old" || s == "new"));
        items.push((t, Some(file), Some(l.line), side));
      }
    }
    if let Some(t) = cap_opt(text, TEXT_MAX) {
      let thread = self.thread_for_text(id, &rows, &items)?;
      let (file, line, side) = match thread {
        Some((f, l, s)) => (Some(f), Some(l), s),
        None => (None, None, None),
      };
      items.insert(0, (t, file, line, side));
    }
    if items.is_empty() && patch.is_none() {
      return Err("text is required".into());
    }
    let mut status = None;
    let mut update = None;
    if let Some(p) = patch {
      let raw = self.raw(id)?.ok_or_else(|| "unknown card".to_owned())?;
      let old: CardIn = serde_json::from_str(&raw.card).map_err(json_err)?;
      if old.action.is_some() {
        status = Some("refused: an action card cannot be changed".to_owned());
      } else if !is_live(&raw.state) {
        status = Some("refused: the card is already answered or closed, so it was not changed".to_owned());
      } else if old.reply_via == "hook" {
        status = Some("refused: this card comes from a terminal session and cannot be updated".to_owned());
      } else {
        let (card, changes) = apply_patch(&old, p)?;
        if changes.is_empty() {
          status = Some("unchanged".to_owned());
        } else {
          status = Some(format!("applied: {}", changes.join(", ")));
          items.push((format!("Card updated: {}", changes.join(", ")), None, None, None));
          update = Some(serde_json::to_string(&card).map_err(json_err)?);
        }
      }
    }
    let first = self.next_message_seq(id)?;
    let tx = self.conn.transaction().map_err(sql_err)?;
    if let Some(json) = update {
      tx.execute("UPDATE cards SET card=?2, updated_ms=?3 WHERE id=?1", params![id, json, now_ms()]).map_err(sql_err)?;
    }
    for (seq, (text, file, line, side)) in (first..).zip(items) {
      tx.execute(
        "INSERT INTO messages(card_id, seq, author, text, file, line, side, created_ms) VALUES(?1, ?2, 'agent', ?3, ?4, ?5, ?6, ?7)",
        params![id, seq, text, file, line.map(i64::from), side, now_ms()],
      )
      .map_err(sql_err)?;
    }
    tx.commit().map_err(sql_err)?;
    Ok((id.clone(), status))
  }

  fn thread_rows(&self, id: &str) -> Result<Vec<ThreadRow>, String> {
    let mut stmt = self
      .conn
      .prepare("SELECT author, file, line, side FROM messages WHERE card_id=?1 ORDER BY seq")
      .map_err(sql_err)?;
    let rows = stmt
      .query_map([id], |m| {
        let owner = m.get::<_, String>(0)? == "owner";
        let file = m.get::<_, Option<String>>(1)?;
        let line = m.get::<_, Option<i64>>(2)?;
        let side = m.get::<_, Option<String>>(3)?;
        Ok(ThreadRow { owner, thread: file.zip(line).map(|(f, l)| (f, l as u32, side)) })
      })
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;
    Ok(rows)
  }

  fn thread_for_text(
    &self,
    id: &str,
    rows: &[ThreadRow],
    line_replies: &[Item],
  ) -> Result<Option<Thread>, String> {
    if !is_live(&self.raw(id)?.ok_or_else(|| "unknown card".to_owned())?.state) {
      return Ok(None);
    }
    let mut chat_last_owner = false;
    let mut threads: Vec<(Thread, bool)> = Vec::new();
    let mut note = |key: Option<Thread>, owner: bool| match key {
      None => chat_last_owner = owner,
      Some(key) => match threads.iter_mut().find(|(k, _)| *k == key) {
        Some(t) => t.1 = owner,
        None => threads.push((key, owner)),
      },
    };
    for row in rows {
      note(row.thread.clone(), row.owner);
    }
    for (_, file, line, side) in line_replies {
      note(file.clone().zip(*line).map(|(f, l)| (f, l, side.clone())), false);
    }
    if chat_last_owner {
      return Ok(None);
    }
    let label = |(f, l, side): &Thread| match side.as_deref() {
      Some("old") => format!("{f}:{l} (deleted)"),
      _ => format!("{f}:{l}"),
    };
    let pending: Vec<String> = threads.iter().filter(|(_, p)| *p).map(|(k, _)| label(k)).collect();
    match pending.len() {
      0 => Ok(None),
      1 => Ok(threads.into_iter().find(|(_, p)| *p).map(|(k, _)| k)),
      n => {
        let shown = pending.iter().take(THREADS_LISTED).cloned().collect::<Vec<_>>().join(", ");
        let more = if n > THREADS_LISTED { format!(" and {} more", n - THREADS_LISTED) } else { String::new() };
        Err(format!("{n} line threads are waiting: {shown}{more}; answer them with line_replies"))
      }
    }
  }

  fn authorize_card(&self, id: &str, auth: &MutationAuth<'_>) -> Result<(String, Row, CardIn, bool), String> {
    let workspace_scope = clean_scope(auth.scope)?;
    let id = self.canon(id)?;
    let row = self.raw(&id)?.ok_or_else(|| "unknown card".to_owned())?;
    let card: CardIn = serde_json::from_str(&row.card).map_err(json_err)?;
    if !card.creator.is_empty() && is_creator(&card, auth.creator, row.session_gone) {
      return Ok((id, row, card, false));
    }
    let card_dir = card_workspace_dir(&card);
    if workspace_scope {
      if card.creator.is_empty() && card_dir.is_none() {
        return Ok((id, row, card, true));
      }
      let caller_dir = auth.caller_dir.map(str::trim).filter(|s| !s.is_empty());
      match (caller_dir, card_dir) {
        (Some(cd), Some(kd)) if same_workspace(cd, kd) => return Ok((id, row, card, true)),
        (Some(_), Some(_)) => return Err("not in the same workspace as this card".into()),
        (None, _) => return Err("caller_dir is required for workspace scope".into()),
        (Some(_), None) => return Err("this card has no workspace directory".into()),
      }
    }
    if card.creator.is_empty() {
      return Err("this card has no creator identity".into());
    }
    Err("not the creator of this card".into())
  }

  #[cfg(test)]
  pub fn withdraw(&mut self, id: &str, reason: &str, creator: &[String]) -> Result<(String, &'static str), String> {
    self.withdraw_with(id, reason, &MutationAuth { creator, ..Default::default() }, None)
  }

  pub fn withdraw_with(
    &mut self,
    id: &str,
    reason: &str,
    auth: &MutationAuth<'_>,
    superseded_by: Option<&str>,
  ) -> Result<(String, &'static str), String> {
    let reason = clean_reason(reason);
    let reason = reason.as_str();
    if reason.is_empty() {
      return Err("reason required".into());
    }
    if reason.chars().count() > MAX_WITHDRAW_REASON {
      return Err(format!("reason too long (max {MAX_WITHDRAW_REASON})"));
    }
    let superseded_by = match superseded_by.map(str::trim).filter(|s| !s.is_empty()) {
      Some(s) if valid_card_id(s) => Some(self.resolve(s)?.unwrap_or_else(|| s.to_owned())),
      Some(_) => return Err("superseded_by must be a valid card id".into()),
      None => None,
    };
    let (id, row, card, delegated) = self.authorize_card(id, auth)?;
    if superseded_by.as_deref() == Some(id.as_str()) {
      return Err("a card cannot be superseded by itself".into());
    }
    match row.state.as_str() {
      "answered" | "dismissed" => return Err("card already answered".into()),
      "closed" if row.closed_reason.as_deref() == Some(CLOSED_WITHDRAWN) => return Ok((id, OUTCOME_ALREADY_WITHDRAWN)),
      "closed" => return Err("card is closed".into()),
      state if !is_live(state) => return Err("card already answered".into()),
      _ => {}
    }
    if self.has_undelivered_owner_message(&id, &card.reply_via)? {
      return Err("the owner wrote on this card; read it first (get_answer, or tmgr ask --replaces <id> --wait)".into());
    }
    let actor = format_actor(auth, delegated);
    let withdraw_reason_slug = if superseded_by.is_some() { "superseded" } else { "withdrawn" };
    let ent = entity_key_of(&card);
    let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
    let seq = self.next_seq(&id)?;
    let event = Event {
      card_id: id.clone(),
      kind: "answer".into(),
      seq,
      dismissed: true,
      withdrawn: true,
      note: Some(reason.to_owned()),
      via: Some("agent".into()),
      actor: Some(actor.clone()),
      superseded_by,
      ..Default::default()
    };
    let now = now_ms();
    tx
      .execute(
        "INSERT INTO events(card_id, seq, json, at_ms) VALUES(?1, ?2, ?3, ?4)",
        params![id, seq as i64, serde_json::to_string(&event).map_err(json_err)?, now],
      )
      .map_err(sql_err)?;
    let closed = tx
      .execute(
        "UPDATE cards SET state='closed', closed_reason=?2, updated_ms=?3 WHERE id=?1 AND state IN ('open','deferred')",
        params![id, CLOSED_WITHDRAWN, now],
      )
      .map_err(sql_err)?;
    if closed != 1 {
      return Err("card already answered".into());
    }
    tx
      .execute(
        "INSERT OR REPLACE INTO deliveries(card_id, seq, state, via, detail, at_ms) VALUES(?1, ?2, 'delivered', 'agent', '', ?3)",
        params![id, seq as i64, now],
      )
      .map_err(sql_err)?;
    tx.execute("DELETE FROM push_targets WHERE card_id=?1", [&id]).map_err(sql_err)?;
    let cancel_dedupe = format!("cancelled:{id}:{seq}");
    record_decision_event(
      &tx,
      &DecisionEventIn {
        ts: now,
        card_id: &id,
        entity_key: ent.as_deref(),
        event: "cancelled",
        actor: &actor,
        reason: Some(withdraw_reason_slug),
        text_len: Some(reason.chars().count() as i64),
        latency_ms: None,
        from_bucket: None,
        to_bucket: Some(priority_bucket(&card.priority)),
        dedupe_key: Some(&cancel_dedupe),
      },
    );
    tx.commit().map_err(sql_err)?;
    Ok((id, OUTCOME_WITHDRAWN))
  }

  #[allow(clippy::too_many_arguments)]
  pub fn withdraw_bulk(
    &mut self,
    ids: &[String],
    key_prefix: Option<&str>,
    pr: Option<&str>,
    reason: &str,
    auth: &MutationAuth<'_>,
    superseded_by: Option<&str>,
    dry_run: bool,
  ) -> Result<BulkWithdrawResult, String> {
    let clean_r = clean_reason(reason);
    if clean_r.is_empty() {
      return Err("reason required".into());
    }
    if clean_r.chars().count() > MAX_WITHDRAW_REASON {
      return Err(format!("reason too long (max {MAX_WITHDRAW_REASON})"));
    }
    let _ = clean_scope(auth.scope)?;
    let key_prefix = key_prefix.map(str::trim).filter(|s| !s.is_empty());
    let pr_filter = pr.map(str::trim).filter(|s| !s.is_empty());
    let superseded_by = match superseded_by.map(str::trim).filter(|s| !s.is_empty()) {
      Some(s) if valid_card_id(s) => Some(self.resolve(s)?.unwrap_or_else(|| s.to_owned())),
      Some(_) => return Err("superseded_by must be a valid card id".into()),
      None => None,
    };
    if ids.is_empty() && key_prefix.is_none() && pr_filter.is_none() {
      return Err("provide at least one card id, key_prefix, or pr filter".into());
    }
    if ids.len() > MAX_BULK_WITHDRAW {
      return Err(format!("too many cards (max {MAX_BULK_WITHDRAW})"));
    }
    let matches_filters = |card: &CardIn| -> bool {
      if let Some(prefix) = key_prefix {
        if !card.key.as_deref().is_some_and(|k| k.starts_with(prefix)) {
          return false;
        }
      }
      if let Some(pr_f) = pr_filter {
        let Some(norm_f) = normalize_pr_ref(pr_f) else {
          return false;
        };
        let same_ws = auth
          .caller_dir
          .and_then(|cd| card_workspace_dir(card).map(|kd| same_workspace(cd, kd)))
          .unwrap_or(false);
        let refs = card_pr_refs(card);
        if !refs.iter().any(|r| pr_refs_match(r, &norm_f, same_ws)) {
          return false;
        }
      }
      true
    };
    let mut candidates: Vec<String> = Vec::new();
    if !ids.is_empty() {
      let mut seen = BTreeSet::new();
      for raw_id in ids {
        if !seen.insert(raw_id.clone()) {
          continue;
        }
        if key_prefix.is_some() || pr_filter.is_some() {
          if let Ok(canon) = self.canon(raw_id) {
            if let Ok(Some(r)) = self.raw(&canon) {
              if let Ok(c) = serde_json::from_str::<CardIn>(&r.card) {
                if !matches_filters(&c) {
                  continue;
                }
              }
            }
          }
        }
        candidates.push(raw_id.clone());
      }
    } else {
      let mut stmt = self
        .conn
        .prepare(&format!(
          "SELECT {CARD_COLS} FROM cards WHERE state IN ('open','deferred') ORDER BY created_ms ASC, rowid ASC"
        ))
        .map_err(sql_err)?;
      let rows = stmt.query_map([], row).map_err(sql_err)?.collect::<Result<Vec<_>, _>>().map_err(sql_err)?;
      for r in rows {
        if superseded_by.as_deref() == Some(r.id.as_str()) {
          continue;
        }
        let card: CardIn = serde_json::from_str(&r.card).map_err(json_err)?;
        if matches_filters(&card) && self.authorize_card(&r.id, auth).is_ok() {
          if candidates.len() >= MAX_BULK_WITHDRAW {
            return Err(format!("matched more than {MAX_BULK_WITHDRAW} cards; narrow the filter or pass explicit card_ids"));
          }
          candidates.push(r.id);
        }
      }
    }
    let mut result = BulkWithdrawResult { dry_run, ..Default::default() };
    for cid in candidates {
      if dry_run {
        match self.authorize_card(&cid, auth) {
          Err(e) => result.skipped.push(SkippedCard { id: cid, reason: e }),
          Ok((canon, _, _, _)) if superseded_by.as_deref() == Some(canon.as_str()) => {
            result.skipped.push(SkippedCard { id: canon, reason: "a card cannot be superseded by itself".into() });
          }
          Ok((canon, row, card, _)) => match row.state.as_str() {
            "answered" | "dismissed" => result.skipped.push(SkippedCard { id: canon, reason: "card already answered".into() }),
            "closed" if row.closed_reason.as_deref() == Some(CLOSED_WITHDRAWN) => result.already_withdrawn.push(canon),
            "closed" => result.skipped.push(SkippedCard { id: canon, reason: "card is closed".into() }),
            state if !is_live(state) => result.skipped.push(SkippedCard { id: canon, reason: "card already answered".into() }),
            _ => match self.has_undelivered_owner_message(&canon, &card.reply_via) {
              Ok(true) => result.skipped.push(SkippedCard {
                id: canon,
                reason: "the owner wrote on this card; read it first (get_answer, or tmgr ask --replaces <id> --wait)".into(),
              }),
              Ok(false) => result.matched.push(canon),
              Err(e) => result.skipped.push(SkippedCard { id: canon, reason: e }),
            },
          },
        }
      } else {
        match self.withdraw_with(&cid, &clean_r, auth, superseded_by.as_deref()) {
          Ok((canon, OUTCOME_WITHDRAWN)) => result.withdrawn.push(canon),
          Ok((canon, OUTCOME_ALREADY_WITHDRAWN)) => result.already_withdrawn.push(canon),
          Ok((canon, _)) => result.withdrawn.push(canon),
          Err(e) => result.skipped.push(SkippedCard { id: cid, reason: e }),
        }
      }
    }
    Ok(result)
  }

  #[cfg(test)]
  pub fn set_priority(&mut self, id: &str, priority: &str, creator: &[String]) -> Result<(String, &'static str), String> {
    self.set_priority_with(id, priority, &MutationAuth { creator, ..Default::default() })
  }

  pub fn set_priority_with(&mut self, id: &str, priority: &str, auth: &MutationAuth<'_>) -> Result<(String, &'static str), String> {
    let wanted = clean_priority(Some(priority.to_owned()))?;
    let (id, row, mut card, delegated) = self.authorize_card(id, auth)?;
    match row.state.as_str() {
      "answered" | "dismissed" => return Err("card already answered".into()),
      "closed" => return Err("card is closed".into()),
      state if !is_live(state) => return Err("card already answered".into()),
      _ => {}
    }
    if card.priority == wanted {
      return Ok((id, OUTCOME_SAME));
    }
    let from_bucket = priority_bucket(&card.priority);
    let to_bucket = priority_bucket(&wanted);
    let ent = entity_key_of(&card);
    let actor = format_actor(auth, delegated);
    card.priority = wanted;
    let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
    let changed = tx
      .execute(
        "UPDATE cards SET card=?2 WHERE id=?1 AND state IN ('open','deferred')",
        params![id, serde_json::to_string(&card).map_err(json_err)?],
      )
      .map_err(sql_err)?;
    if changed != 1 {
      return Err("card already answered".into());
    }
    record_decision_event(
      &tx,
      &DecisionEventIn {
        ts: now_ms(),
        card_id: &id,
        entity_key: ent.as_deref(),
        event: "bucket_changed",
        actor: &actor,
        reason: Some("priority_updated"),
        text_len: None,
        latency_ms: None,
        from_bucket: Some(from_bucket),
        to_bucket: Some(to_bucket),
        dedupe_key: None,
      },
    );
    tx.commit().map_err(sql_err)?;
    Ok((id, OUTCOME_UPDATED))
  }

  pub fn move_card(&mut self, id: &str, position: &str) -> Result<(String, &'static str), String> {
    let id = self.canon(id)?;
    let row = self.raw(&id)?.ok_or_else(|| "unknown card".to_owned())?;
    if !is_live(&row.state) {
      return Err("the card is already closed".into());
    }
    let current: Option<i64> = self
      .conn
      .query_row("SELECT manual_rank FROM cards WHERE id=?1", [&id], |r| r.get(0))
      .map_err(sql_err)?;
    let wanted = match position {
      "top" => {
        let floor = self.other_rank(&id, "MIN")?.min(0);
        if current.is_some_and(|c| c < floor) {
          return Ok((id, OUTCOME_SAME));
        }
        Some(floor - 1)
      }
      "bottom" => {
        let ceil = self.other_rank(&id, "MAX")?.max(0);
        if current.is_some_and(|c| c > ceil) {
          return Ok((id, OUTCOME_SAME));
        }
        Some(ceil + 1)
      }
      "auto" => {
        if current.is_none() {
          return Ok((id, OUTCOME_SAME));
        }
        None
      }
      other => return Err(format!("unknown position {}; use top, bottom, auto", cap(other, 40))),
    };
    self.conn.execute("UPDATE cards SET manual_rank=?2 WHERE id=?1", params![id, wanted]).map_err(sql_err)?;
    Ok((id, OUTCOME_UPDATED))
  }

  fn other_rank(&self, id: &str, agg: &str) -> Result<i64, String> {
    self
      .conn
      .query_row(&format!("SELECT COALESCE({agg}(manual_rank), 0) FROM cards WHERE id<>?1 AND state IN ('open','deferred')"), [id], |r| r.get(0))
      .map_err(sql_err)
  }

  pub fn close_session(&mut self, agent: &str, session: &str) -> Result<u64, String> {
    let clean_agent = cap(agent, 128);
    let clean_session = cap(session, FIELD_MAX);
    let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
    let closed_ids: Vec<String> = {
      let mut s = tx
        .prepare(
          "SELECT id FROM cards WHERE state='open'
             AND json_extract(card,'$.reply_via')='hook'
             AND json_extract(card,'$.source.agent')=?1 AND json_extract(card,'$.source.session')=?2",
        )
        .map_err(sql_err)?;
      let collected = s
        .query_map(params![clean_agent, clean_session], |r| r.get(0))
        .map_err(sql_err)?
        .collect::<Result<Vec<String>, _>>()
        .map_err(sql_err)?;
      collected
    };
    tx.execute(
      "DELETE FROM push_targets WHERE card_id IN (SELECT id FROM cards WHERE state='open'
         AND json_extract(card,'$.reply_via')='hook'
         AND json_extract(card,'$.source.agent')=?1 AND json_extract(card,'$.source.session')=?2)",
      params![clean_agent, clean_session],
    )
    .map_err(sql_err)?;
    let n = tx
      .execute(
        "UPDATE cards SET state='closed', closed_reason=?1 WHERE state='open'
           AND json_extract(card,'$.reply_via')='hook'
           AND json_extract(card,'$.source.agent')=?2 AND json_extract(card,'$.source.session')=?3",
        params![CLOSED_IN_SESSION, clean_agent, clean_session],
      )
      .map_err(sql_err)?;
    let now = now_ms();
    let actor = format!("agent:{clean_agent}:{clean_session}");
    for cid in closed_ids {
      record_decision_event(
        &tx,
        &DecisionEventIn {
          ts: now,
          card_id: &cid,
          entity_key: None,
          event: "auto_closed",
          actor: &actor,
          reason: Some("answered_in_session"),
          text_len: None,
          latency_ms: None,
          from_bucket: None,
          to_bucket: None,
          dedupe_key: None,
        },
      );
    }
    tx.commit().map_err(sql_err)?;
    Ok(n as u64)
  }

  pub fn events(&self, id: &str) -> Result<Vec<Event>, String> {
    let id = &self.canon(id)?;
    let mut stmt = self.conn.prepare("SELECT json FROM events WHERE card_id=?1 ORDER BY seq").map_err(sql_err)?;
    let rows = stmt
      .query_map([id], |r| r.get::<_, String>(0))
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;
    rows.iter().map(|j| serde_json::from_str(j).map_err(json_err)).collect()
  }

  pub fn message_event_seqs(&self, id: &str) -> Vec<u64> {
    let query = || -> rusqlite::Result<Vec<u64>> {
      self
        .conn
        .prepare("SELECT seq FROM events WHERE card_id=?1 AND json_extract(json,'$.type')='message' ORDER BY seq")?
        .query_map([id], |r| Ok(r.get::<_, i64>(0)? as u64))?
        .collect()
    };
    query().unwrap_or_default()
  }

  fn owner_messages(&self, id: &str) -> Result<Vec<(u64, i64, u64)>, String> {
    let mut stmt = self
      .conn
      .prepare("SELECT seq, created_ms FROM messages WHERE card_id=?1 AND author='owner' ORDER BY seq")
      .map_err(sql_err)?;
    let rows = stmt
      .query_map([id], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)?)))
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;
    let seqs = self.message_event_seqs(id);
    Ok(rows.into_iter().zip(seqs).map(|((m, at), e)| (m, at, e)).collect())
  }

  fn has_undelivered_owner_message(&self, id: &str, reply_via: &str) -> Result<bool, String> {
    let mcp = reply_via == "mcp";
    let done: &[&str] = if mcp { &["delivered"] } else { &["delivered", "sent"] };
    Ok(self.owner_messages(id)?.into_iter().any(|(_, _, e)| {
      let state = self.delivery_state(id, e).ok().flatten();
      if state.as_deref().is_some_and(|d| done.contains(&d)) {
        return false;
      }
      !(!mcp && state.as_deref() == Some("undelivered") && self.comment_saved(id, e))
    }))
  }

  fn comment_saved(&self, id: &str, seq: u64) -> bool {
    self
      .conn
      .query_row(
        "SELECT EXISTS(SELECT 1 FROM task_comments WHERE card_id=?1 AND seq=?2 AND posted_ms>0 AND skipped IS NULL)",
        params![id, seq as i64],
        |r| r.get(0),
      )
      .unwrap_or(false)
  }

  pub fn live_messages(&self, id: &str, reply_via: &str) -> Vec<tmgr_phone::LiveMessage> {
    let delivered = if reply_via == "mcp" {
      "SELECT at_ms FROM deliveries WHERE card_id=?1 AND seq=?2 AND state='delivered'"
    } else {
      "SELECT at_ms FROM deliveries WHERE card_id=?1 AND seq=?2 AND state IN ('delivered','sent')"
    };
    let at = |sql: &str, e: u64| -> Option<i64> {
      self.conn.query_row(sql, params![id, e as i64], |r| r.get(0)).optional().ok().flatten()
    };
    self
      .owner_messages(id)
      .unwrap_or_default()
      .into_iter()
      .map(|(seq, _, e)| tmgr_phone::LiveMessage {
        seq,
        delivered_ms: at(delivered, e),
        saved_ms: at("SELECT posted_ms FROM task_comments WHERE card_id=?1 AND seq=?2 AND posted_ms>0 AND skipped IS NULL", e),
      })
      .collect()
  }

  pub fn deliver_through(&self, id: &str, upto: u64) -> Result<bool, String> {
    let mut changed = false;
    for e in self.message_event_seqs(id).into_iter().filter(|e| *e <= upto) {
      if self.delivery_state(id, e)?.as_deref().is_some_and(|s| matches!(s, "delivered" | "sent")) {
        continue;
      }
      changed |= self.record_delivery(id, e, "delivered", "agent", "")? != Recorded::Same;
    }
    Ok(changed)
  }

  pub fn wait_event(&self, id: &str, since: u64, final_only: bool) -> Result<Option<Event>, String> {
    let events = self.events(id)?;
    let floor: i64 = self
      .conn
      .query_row("SELECT COALESCE(reopened_seq,0) FROM cards WHERE id=?1", [self.canon(id)?], |r| r.get(0))
      .map_err(sql_err)?;
    if let Some(e) = events.iter().rev().find(|e| e.is_final() && e.seq as i64 > floor) {
      return Ok(Some(e.clone()));
    }
    if final_only {
      return Ok(None);
    }
    let since = since.max(floor as u64);
    Ok(events.into_iter().find(|e| e.seq > since))
  }

  pub fn live_pids(&self) -> Result<Vec<(String, u32)>, String> {
    let mut stmt = self
      .conn
      .prepare(
        "SELECT id, json_extract(card,'$.source.pid') FROM cards WHERE state IN ('open','deferred') AND session_gone=0",
      )
      .map_err(sql_err)?;
    let rows = stmt
      .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)))
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;
    Ok(rows.into_iter().filter_map(|(id, pid)| pid.and_then(|p| u32::try_from(p).ok()).map(|p| (id, p))).collect())
  }

  pub fn mark_gone(&mut self, ids: &[String]) -> Result<(), String> {
    for id in ids {
      self.conn.execute("UPDATE cards SET session_gone=1 WHERE id=?1", [id]).map_err(sql_err)?;
      self.conn.execute("DELETE FROM push_targets WHERE card_id=?1", [id]).map_err(sql_err)?;
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn mem() -> Store {
    Store::open(Path::new(":memory:")).unwrap()
  }

  fn card(title: &str) -> CardIn {
    CardIn {
      title: title.into(),
      source: Source { agent: "claude".into(), session: Some("s1".into()), ..Default::default() },
      options: vec![
        Opt { id: "a".into(), label: "Ship".into(), recommended: true },
        Opt { id: "b".into(), label: "Hold".into(), recommended: false },
      ],
      ..Default::default()
    }
  }

  fn hook(title: &str, session: &str) -> CardIn {
    CardIn {
      title: title.into(),
      kind: "stopped".into(),
      reply_via: "hook".into(),
      supersede: true,
      source: Source { agent: "claude".into(), session: Some(session.into()), ..Default::default() },
      ..Default::default()
    }
  }

  fn pick_a() -> AnswerIn {
    AnswerIn { choice: Some("a".into()), ..Default::default() }
  }

  #[test]
  fn cards_and_answers_survive_a_reopen() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    let id = {
      let mut s = Store::open(&path).unwrap();
      let id = s.create(card("Ship?")).unwrap().id;
      s.answer(&id, pick_a()).unwrap();
      s.agent_message(&id, Some("thanks".into()), vec![]).unwrap();
      id
    };
    let s = Store::open(&path).unwrap();
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.state, "answered");
    assert_eq!(v.answer.unwrap().choice_label.as_deref(), Some("Ship"));
    assert_eq!(v.messages.len(), 1);
    assert_eq!(s.wait_event(&id, 0, false).unwrap().unwrap().choice.as_deref(), Some("a"));
  }

  #[test]
  fn defaults_validation_and_caps() {
    let mut s = mem();
    let mut c = card(&"t".repeat(500));
    c.options = (0..20).map(|i| Opt { id: String::new(), label: format!("o{i}"), recommended: false }).collect();
    c.facts = (0..80).map(|_| Fact { state: "weird".into(), text: "x".into(), link: None }).collect();
    c.context = Some("é".repeat(TEXT_MAX));
    let id = s.create_id(c);
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.title.len(), TITLE_MAX);
    assert_eq!(v.options.len(), 9);
    assert_eq!(v.options[0].id, "1");
    assert_eq!(v.facts.len(), 50);
    assert_eq!(v.facts[0].state, "wait");
    assert!(v.context.unwrap().len() <= TEXT_MAX);
    assert_eq!(v.kind, "decision");
    assert_eq!(v.reply_via, "mcp");
    assert!(v.can_reply);
    assert!(s.create(CardIn { title: "  ".into(), ..Default::default() }).is_err());
    assert!(s.create(CardIn { title: "x".into(), kind: "nope".into(), ..Default::default() }).is_err());
    assert!(s.create(CardIn { title: "x".into(), id: Some("c_bad".into()), ..Default::default() }).is_err());
  }

  impl Store {
    fn create_id(&mut self, c: CardIn) -> String {
      self.create(c).unwrap().id
    }
  }

  #[test]
  fn duplicate_ids_are_idempotent() {
    let mut s = mem();
    let id = new_card_id();
    let mut c = card("Once");
    c.id = Some(id.clone());
    assert!(s.create(c.clone()).unwrap().fresh);
    assert!(!s.create(c).unwrap().fresh);
    assert_eq!(s.list().unwrap().len(), 1);
  }

  #[test]
  fn final_answer_is_terminal_and_repeatable() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let (e, _) = s.answer(&id, pick_a()).unwrap();
    assert_eq!((e.seq, e.is_final()), (1, true));
    assert!(s.answer(&id, pick_a()).is_err());
    assert!(s.owner_message(&id, MessageIn { text: "hi".into(), ..Default::default() }).is_err());
    for since in [0, 1, 5] {
      assert_eq!(s.wait_event(&id, since, true).unwrap().unwrap().seq, 1);
    }
    assert!(!s.get(&id).unwrap().unwrap().can_reply);
  }

  #[test]
  fn unknown_option_is_rejected() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let a = AnswerIn { choice: Some("zzz".into()), ..Default::default() };
    assert!(s.answer(&id, a).is_err());
    assert_eq!(s.get(&id).unwrap().unwrap().state, "open");
  }

  #[test]
  fn deferred_is_an_event_but_the_card_stays_answerable() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let (d, _) = s.answer(&id, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    assert!(d.deferred && !d.is_final());
    assert_eq!(s.get(&id).unwrap().unwrap().state, "deferred");
    assert_eq!(s.open_count(), 1);
    assert_eq!(s.wait_event(&id, 0, false).unwrap().unwrap().seq, 1);
    assert!(s.wait_event(&id, 0, true).unwrap().is_none());
    assert!(s.wait_event(&id, 1, false).unwrap().is_none());
    let (f, _) = s.answer(&id, pick_a()).unwrap();
    assert_eq!(f.seq, 2);
    assert_eq!(s.wait_event(&id, 1, true).unwrap().unwrap().seq, 2);
    assert_eq!(s.open_count(), 0);
  }

  #[test]
  fn dismiss_is_a_final_answer() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let (e, _) = s.answer(&id, AnswerIn { dismissed: true, deferred: true, ..Default::default() }).unwrap();
    assert!(e.dismissed && e.is_final());
    assert_eq!(s.get(&id).unwrap().unwrap().state, "dismissed");
  }

  #[test]
  fn owner_messages_get_per_card_seqs_and_a_thread() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    let other = s.create_id(card("Other"));
    let m = MessageIn { text: "why?".into(), file: Some("a.rs".into()), line: Some(4), side: None, action: Some("fix".into()), reply_to: None };
    let e = s.owner_message(&id, m).unwrap();
    assert_eq!((e.seq, e.kind.as_str(), e.action.as_deref()), (1, "message", Some("fix")));
    assert_eq!(e.thread.unwrap().line, 4);
    let e2 = s
      .owner_message(&id, MessageIn { text: "and?".into(), action: Some("bogus".into()), ..Default::default() })
      .unwrap();
    assert_eq!((e2.seq, e2.action.as_deref()), (2, Some("reply")));
    assert_eq!(s.owner_message(&other, MessageIn { text: "x".into(), ..Default::default() }).unwrap().seq, 1);
    assert_eq!(s.wait_event(&id, 1, false).unwrap().unwrap().seq, 2);
    assert!(s.wait_event(&id, 2, false).unwrap().is_none());
    assert!(s.wait_event(&id, 0, true).unwrap().is_none());
    assert_eq!(s.get(&id).unwrap().unwrap().messages.len(), 2);
  }

  #[test]
  fn agent_replies_are_chat_not_events() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    let l = LineComment { file: "a.rs".into(), line: 3, side: None, text: "fixed".into() };
    s.agent_message(&id, Some("done".into()), vec![l]).unwrap();
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.messages.iter().map(|m| m.author.as_str()).collect::<Vec<_>>(), ["agent", "agent"]);
    assert_eq!(v.messages[1].line, Some(3));
    assert!(s.events(&id).unwrap().is_empty());
    assert!(s.agent_message(&id, None, vec![]).is_err());
    assert!(s.agent_message("c_00000000000000000000000000000000", Some("x".into()), vec![]).is_err());
  }

  fn owner_at(s: &mut Store, id: &str, text: &str, thread: Option<(&str, u32)>) {
    let m = MessageIn {
      text: text.into(),
      file: thread.map(|(f, _)| f.into()),
      line: thread.map(|(_, l)| l),
      ..Default::default()
    };
    s.owner_message(id, m).unwrap();
  }

  fn placed(s: &Store, id: &str) -> Vec<(String, String, Option<String>, Option<u32>)> {
    s.get(id).unwrap().unwrap().messages.into_iter().map(|m| (m.author, m.text, m.file, m.line)).collect()
  }

  fn opt(id: &str, label: &str, recommended: bool) -> Opt {
    Opt { id: id.into(), label: label.into(), recommended }
  }

  #[test]
  fn a_card_patch_updates_the_card_and_posts_the_message_together() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let patch = CardPatch {
      question: Some("Ship v2?".into()),
      options: Some(vec![opt("1", "Ship", false), opt("2", "Hold", false), opt("3", "Revert", true)]),
      facts: Some(vec![Fact { state: "ok".into(), text: "CI green".into(), link: None }]),
      ..Default::default()
    };
    let (_, status) = s.agent_reply(&id, Some("done".into()), vec![], Some(patch)).unwrap();
    assert!(status.unwrap().starts_with("applied: question changed, options changed, recommended"));
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.question.as_deref(), Some("Ship v2?"));
    assert_eq!(v.options.len(), 3);
    assert_eq!(v.facts.len(), 1);
    assert!(v.updated_ms.is_some());
    let texts: Vec<_> = v.messages.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(texts.len(), 2);
    assert_eq!(texts[0], "done");
    assert!(texts[1].starts_with("Card updated: question changed"));
  }

  #[test]
  fn omitted_patch_fields_stay_and_recommended_alone_moves_the_star() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let patch = CardPatch { recommended: Some(2), ..Default::default() };
    let (_, status) = s.agent_reply(&id, None, vec![], Some(patch)).unwrap();
    assert_eq!(status.as_deref(), Some("applied: recommended \u{2192} option 2"));
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.title, "Ship?");
    assert_eq!(v.options.iter().map(|o| o.recommended).collect::<Vec<_>>(), [false, true]);
    let again = CardPatch { recommended: Some(2), ..Default::default() };
    let (_, status) = s.agent_reply(&id, Some("same".into()), vec![], Some(again)).unwrap();
    assert_eq!(status.as_deref(), Some("unchanged"));
    assert_eq!(s.get(&id).unwrap().unwrap().messages.len(), 2);
  }

  #[test]
  fn a_bad_patch_stores_neither_the_card_change_nor_the_message() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let patch = CardPatch { title: Some("New".into()), recommended: Some(9), ..Default::default() };
    assert!(s.agent_reply(&id, Some("x".into()), vec![], Some(patch)).is_err());
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.title, "Ship?");
    assert!(v.messages.is_empty() && v.updated_ms.is_none());
  }

  #[test]
  fn window_answers_with_bad_choices_are_refused() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let pick = |ids: &[&str]| ids.iter().map(|i| (i.to_string(), None)).collect::<Vec<_>>();
    for (choice, choices) in [(Some("a"), pick(&["a", "b", "b"])), (Some("b"), pick(&["a", "b"])), (None, pick(&["a"; 10]))] {
      let a = AnswerIn { choice: choice.map(Into::into), choices, ..Default::default() };
      assert!(s.answer(&id, a).is_err());
    }
    let (e, _) = s.answer(&id, AnswerIn { choices: pick(&["b", "a"]), ..Default::default() }).unwrap();
    assert_eq!(e.choice.as_deref(), Some("b"));
    assert_eq!(e.choices.len(), 2);
  }

  #[test]
  fn patches_are_refused_on_closed_cards_but_the_text_is_posted() {
    let mut s = mem();
    for dismissed in [false, true] {
      let id = s.create_id(card("Ship?"));
      s.answer(&id, AnswerIn { choice: Some("a".into()), dismissed, ..Default::default() }).unwrap();
      let patch = CardPatch { title: Some("Changed".into()), ..Default::default() };
      let (_, status) = s.agent_reply(&id, Some("fyi".into()), vec![], Some(patch)).unwrap();
      assert!(status.unwrap().starts_with("refused"));
      let v = s.get(&id).unwrap().unwrap();
      assert_eq!(v.title, "Ship?");
      assert_eq!(v.messages.len(), 1);
    }
  }

  #[test]
  fn hook_cards_are_never_patched() {
    let mut s = mem();
    let id = s.create_id(CardIn { reply_via: "hook".into(), kind: "stopped".into(), ..card("Done") });
    let patch = CardPatch { title: Some("Changed".into()), ..Default::default() };
    let (_, status) = s.agent_reply(&id, Some("x".into()), vec![], Some(patch)).unwrap();
    assert!(status.unwrap().starts_with("refused"));
    assert_eq!(s.get(&id).unwrap().unwrap().title, "Done");
  }

  #[test]
  fn an_answer_to_a_card_that_changed_since_it_was_opened_is_refused() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    let seen = s.get(&id).unwrap().unwrap().created_ms;
    std::thread::sleep(std::time::Duration::from_millis(3));
    let patch = CardPatch { recommended: Some(2), ..Default::default() };
    s.agent_reply(&id, None, vec![], Some(patch)).unwrap();
    let stale = AnswerIn { choice: Some("a".into()), seen_ms: Some(seen), ..Default::default() };
    assert!(s.answer(&id, stale).unwrap_err().contains("changed"));
    let dismissed = AnswerIn { dismissed: true, seen_ms: Some(seen), ..Default::default() };
    assert!(s.answer(&id, dismissed).is_ok());
  }

  #[test]
  fn link_patches_replace_only_their_kind() {
    let mut s = mem();
    let mut c = card("Ship?");
    c.links.items = vec![
      LinkItem { kind: "pr".into(), url: "https://github.com/o/r/pull/1".into(), label: None },
      LinkItem { kind: "tag".into(), url: "https://github.com/o/r/releases/tag/v1".into(), label: None },
    ];
    c.links.pr = Some("https://github.com/o/r/pull/1".into());
    let id = s.create_id(c);
    let patch = CardPatch {
      prs: Some(vec![LinkItem { kind: "pr".into(), url: "https://github.com/o/r/pull/2".into(), label: None }]),
      ..Default::default()
    };
    s.agent_reply(&id, None, vec![], Some(patch)).unwrap();
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.links.pr.as_deref(), Some("https://github.com/o/r/pull/2"));
    assert_eq!(v.links.items.iter().map(|i| i.kind.as_str()).collect::<Vec<_>>(), ["tag", "pr"]);
  }

  fn lr(file: &str, line: u32, text: &str) -> LineComment {
    LineComment { file: file.into(), line, side: None, text: text.into() }
  }

  #[test]
  fn text_reply_with_pending_chat_goes_to_chat_even_with_a_pending_thread() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_at(&mut s, &id, "in line", Some(("a.rs", 3)));
    owner_at(&mut s, &id, "in chat", None);
    s.agent_message(&id, Some("ok".into()), vec![]).unwrap();
    let last = placed(&s, &id).pop().unwrap();
    assert_eq!((last.1.as_str(), last.2, last.3), ("ok", None, None));
  }

  #[test]
  fn text_reply_goes_to_the_only_pending_thread() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_at(&mut s, &id, "hello", None);
    s.agent_message(&id, Some("chat answer".into()), vec![]).unwrap();
    owner_at(&mut s, &id, "why?", Some(("a.rs", 3)));
    s.agent_message(&id, Some("because".into()), vec![]).unwrap();
    let last = placed(&s, &id).pop().unwrap();
    assert_eq!((last.0.as_str(), last.1.as_str(), last.2.as_deref(), last.3), ("agent", "because", Some("a.rs"), Some(3)));
  }

  #[test]
  fn text_reply_with_two_pending_threads_is_refused_and_stores_nothing() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_at(&mut s, &id, "one", Some(("a.rs", 3)));
    owner_at(&mut s, &id, "two", Some(("b.rs", 9)));
    let before = placed(&s, &id).len();
    let err = s.agent_message(&id, Some("hm".into()), vec![]).unwrap_err();
    assert_eq!(err, "2 line threads are waiting: a.rs:3, b.rs:9; answer them with line_replies");
    let err = s.agent_message(&id, Some("hm".into()), vec![lr("c.rs", 1, "x")]).unwrap_err();
    assert!(err.starts_with("2 line threads are waiting"), "{err}");
    assert_eq!(placed(&s, &id).len(), before);
  }

  #[test]
  fn refusal_lists_at_most_three_threads() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    for n in 1..=5 {
      owner_at(&mut s, &id, "q", Some(("a.rs", n)));
    }
    let err = s.agent_message(&id, Some("hm".into()), vec![]).unwrap_err();
    assert_eq!(err, "5 line threads are waiting: a.rs:1, a.rs:2, a.rs:3 and 2 more; answer them with line_replies");
  }

  #[test]
  fn text_reply_without_pending_threads_goes_to_chat() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    s.agent_message(&id, Some("hi".into()), vec![]).unwrap();
    owner_at(&mut s, &id, "q", Some(("a.rs", 3)));
    s.agent_message(&id, None, vec![lr("a.rs", 3, "a")]).unwrap();
    s.agent_message(&id, Some("again".into()), vec![]).unwrap();
    let last = placed(&s, &id).pop().unwrap();
    assert_eq!((last.1.as_str(), last.2, last.3), ("again", None, None));
  }

  #[test]
  fn text_and_line_replies_in_one_call_answer_the_only_pending_thread_then_chat() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_at(&mut s, &id, "q", Some(("a.rs", 3)));
    s.agent_message(&id, Some("summary".into()), vec![lr("a.rs", 3, "fixed")]).unwrap();
    let all = placed(&s, &id);
    assert_eq!((all[1].1.as_str(), all[1].2.as_deref()), ("summary", None));
    assert_eq!((all[2].1.as_str(), all[2].2.as_deref(), all[2].3), ("fixed", Some("a.rs"), Some(3)));
  }

  #[test]
  fn line_replies_can_resolve_two_threads_so_text_goes_to_the_third() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_at(&mut s, &id, "q", Some(("a.rs", 3)));
    owner_at(&mut s, &id, "q", Some(("b.rs", 9)));
    s.agent_message(&id, Some("rest".into()), vec![lr("a.rs", 3, "x")]).unwrap();
    let all = placed(&s, &id);
    assert_eq!((all[2].1.as_str(), all[2].2.as_deref(), all[2].3), ("rest", Some("b.rs"), Some(9)));
  }

  #[test]
  fn answered_cards_keep_routing_text_to_chat() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_at(&mut s, &id, "q", Some(("a.rs", 3)));
    s.answer(&id, pick_a()).unwrap();
    s.agent_message(&id, Some("done".into()), vec![]).unwrap();
    let last = placed(&s, &id).pop().unwrap();
    assert_eq!((last.1.as_str(), last.2, last.3), ("done", None, None));
  }

  #[test]
  fn qualified_multi_repo_paths_route_and_match() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_at(&mut s, &id, "q", Some(("web:src/a.vue", 7)));
    s.agent_message(&id, Some("because".into()), vec![]).unwrap();
    let last = placed(&s, &id).pop().unwrap();
    assert_eq!((last.2.as_deref(), last.3), (Some("web:src/a.vue"), Some(7)));
    s.agent_message(&id, Some("chat".into()), vec![]).unwrap();
    assert_eq!(placed(&s, &id).pop().unwrap().2, None);
  }

  #[test]
  fn supersede_closes_only_open_hook_cards_of_the_same_session() {
    let mut s = mem();
    let old = s.create_id(hook("old", "s1"));
    let other_session = s.create_id(hook("other", "s2"));
    let mcp = s.create_id(CardIn { supersede: true, ..card("mcp") });
    let answered = s.create_id(hook("answered", "s1"));
    assert_eq!(s.get(&old).unwrap().unwrap().state, "closed");
    s.answer(&answered, AnswerIn::default()).unwrap();
    let fresh = s.create_id(hook("new", "s1"));
    assert_eq!(s.get(&old).unwrap().unwrap().closed_reason.as_deref(), Some("superseded"));
    assert_eq!(s.get(&answered).unwrap().unwrap().state, "answered");
    assert_eq!(s.get(&other_session).unwrap().unwrap().state, "open");
    assert_eq!(s.get(&mcp).unwrap().unwrap().state, "open");
    assert_eq!(s.get(&fresh).unwrap().unwrap().state, "open");
  }

  #[test]
  fn close_session_closes_open_hook_cards_only() {
    let mut s = mem();
    let h = s.create_id(CardIn { supersede: false, ..hook("h", "s1") });
    let h2 = s.create_id(CardIn { supersede: false, ..hook("h2", "s1") });
    let other = s.create_id(hook("o", "s2"));
    let mcp = s.create_id(card("mcp"));
    assert_eq!(s.close_session("claude", "s1").unwrap(), 2);
    assert_eq!(s.close_session("claude", "s1").unwrap(), 0);
    let v = s.get(&h).unwrap().unwrap();
    assert_eq!((v.state.as_str(), v.closed_reason.as_deref()), ("closed", Some("answered in the session")));
    assert_eq!(s.get(&h2).unwrap().unwrap().state, "closed");
    assert_eq!(s.get(&other).unwrap().unwrap().state, "open");
    assert_eq!(s.get(&mcp).unwrap().unwrap().state, "open");
    assert_eq!(s.open_count(), 2);
  }

  #[test]
  fn liveness_marks_only_cards_with_a_pid() {
    let mut s = mem();
    let mut c = card("a");
    c.source.pid = Some(4242);
    let with = s.create_id(c);
    s.create_id(card("b"));
    assert_eq!(s.live_pids().unwrap(), vec![(with.clone(), 4242)]);
    s.mark_gone(std::slice::from_ref(&with)).unwrap();
    assert!(s.live_pids().unwrap().is_empty());
    assert!(s.get(&with).unwrap().unwrap().session_gone);
  }

  fn patch(label: &str, text: &str) -> PatchIn {
    PatchIn { label: label.into(), text: text.into() }
  }

  fn spec(repo: &str) -> DiffSpec {
    DiffSpec { repo: repo.into(), base: None, head: None }
  }

  fn keyed(title: &str, key: &str) -> CardIn {
    CardIn { key: Some(key.into()), ..card(title) }
  }

  fn replacing(title: &str, target: &str) -> CardIn {
    CardIn { replaces: Some(target.into()), ..card(title) }
  }

  #[test]
  fn limits_are_refused_not_truncated() {
    let mut s = mem();
    let too_many_repos = CardIn { diff: Some(spec("/a")), diffs: (0..MAX_DIFFS).map(|_| spec("/b")).collect(), ..card("x") };
    assert!(s.create(too_many_repos).is_err());
    let max_repos = CardIn { diff: Some(spec("/a")), diffs: (1..MAX_DIFFS).map(|_| spec("/b")).collect(), ..card("x") };
    assert!(s.create(max_repos).is_ok());
    let many_patches = CardIn { patches: (0..=MAX_PATCHES).map(|i| patch(&i.to_string(), "x")).collect(), ..card("x") };
    assert!(s.create(many_patches).is_err());
    let half = "a".repeat(MAX_PATCH_BYTES / 2 + 1);
    let heavy = CardIn { patches: vec![patch("a", &half), patch("b", &half)], ..card("x") };
    assert!(s.create(heavy).is_err());
    let exact = CardIn { patches: vec![patch("a", &"a".repeat(MAX_PATCH_BYTES))], ..card("x") };
    let id = s.create_id(exact);
    assert_eq!(s.get(&id).unwrap().unwrap().patches[0].bytes, MAX_PATCH_BYTES as u64);
    let link = || LinkItem { kind: "url".into(), url: "https://example.com/x".into(), label: None };
    let links = |n: usize| Links { items: (0..n).map(|_| link()).collect(), ..Default::default() };
    assert!(s.create(CardIn { links: links(MAX_LINKS + 1), ..card("x") }).is_err());
    assert!(s.create(CardIn { links: links(MAX_LINKS), ..card("x") }).is_ok());
  }

  #[test]
  fn extra_repos_are_validated_like_the_first() {
    let mut s = mem();
    let long = DiffSpec { repo: "/r".into(), base: Some("b".repeat(500)), head: None };
    let id = s.create_id(CardIn { diffs: vec![spec("  "), long, spec("/ok")], ..card("x") });
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.diffs.len(), 2);
    assert_eq!(v.diffs[0].base.as_ref().unwrap().len(), 200);
  }

  #[test]
  fn links_keep_only_web_urls_and_known_kinds() {
    let mut s = mem();
    let item = |kind: &str, url: &str| LinkItem { kind: kind.into(), url: url.into(), label: Some("l".into()) };
    let long = format!("https://example.com/{}", "a".repeat(URL_MAX));
    let links = Links {
      items: vec![
        item("pr", "https://github.com/o/r/pull/1"),
        item("commit", "javascript:alert(1)"),
        item("tag", "file:///etc/passwd"),
        item("weird", "http://example.com/x"),
        item("url", &long),
        item("url", "not a url"),
      ],
      ..Default::default()
    };
    let id = s.create_id(CardIn { links, ..card("x") });
    let items = s.get(&id).unwrap().unwrap().links.items;
    assert_eq!(items.iter().map(|i| (i.kind.as_str(), i.url.as_str())).collect::<Vec<_>>(), [
      ("pr", "https://github.com/o/r/pull/1"),
      ("url", "http://example.com/x")
    ]);
  }

  #[test]
  fn foreign_schemes_on_task_pr_and_fact_links_are_dropped_without_an_error() {
    let mut s = mem();
    let fact = |link: &str| Fact { state: "ok".into(), text: "t".into(), link: Some(link.into()) };
    let c = CardIn {
      links: Links { task: Some("java\tscript:alert(1)".into()), pr: Some("JAVASCRIPT:alert(1)".into()), ..Default::default() },
      facts: vec![fact("data:text/html,x"), fact("https://example.com/a"), fact("TM-9")],
      ..card("x")
    };
    assert!(Store::check(&c).is_ok());
    let id = s.create_id(c);
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!((v.links.task, v.links.pr), (None, None));
    assert_eq!(v.facts.iter().map(|f| f.link.as_deref()).collect::<Vec<_>>(), [None, Some("https://example.com/a"), Some("TM-9")]);
  }

  #[test]
  fn bare_references_on_task_and_pr_are_kept() {
    let mut s = mem();
    let links = Links { task: Some("TM-9".into()), pr: Some("PR-77".into()), ..Default::default() };
    let id = s.create_id(CardIn { links, ..card("x") });
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!((v.links.task.as_deref(), v.links.pr.as_deref()), (Some("TM-9"), Some("PR-77")));
  }

  #[test]
  fn patch_text_stays_out_of_the_card_json_and_the_light_views() {
    let mut s = mem();
    let id = s.create_id(CardIn { patches: vec![patch("one", "--- a\n+++ b\n"), patch("", "xy")], ..card("x") });
    let stored: String = s.conn.query_row("SELECT card FROM cards WHERE id=?1", [&id], |r| r.get(0)).unwrap();
    assert!(!stored.contains("+++"), "{stored}");
    for v in [s.get(&id).unwrap().unwrap(), s.list().unwrap().remove(0)] {
      assert_eq!(v.patches, vec![PatchInfo { label: "one".into(), bytes: 12 }, PatchInfo { label: String::new(), bytes: 2 }]);
    }
    assert_eq!(s.patches(&id).unwrap()[0].text, "--- a\n+++ b\n");
  }

  #[test]
  fn resend_by_replaces_updates_in_place_and_keeps_the_thread() {
    let mut s = mem();
    let a = s.create_id(CardIn { patches: vec![patch("p", "old")], ..card("first") });
    s.owner_message(&a, MessageIn { text: "why?".into(), ..Default::default() }).unwrap();
    s.agent_message(&a, Some("because".into()), vec![]).unwrap();
    s.answer(&a, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    s.mark_gone(std::slice::from_ref(&a)).unwrap();
    let before = s.get(&a).unwrap().unwrap();
    assert_eq!(before.updated_ms, None);
    let b = new_card_id();
    let r = s
      .create(CardIn {
        id: Some(b.clone()),
        patches: vec![patch("p2", "new1"), patch("p3", "new2")],
        ..replacing("second", &a)
      })
      .unwrap();
    assert_eq!((r.id.as_str(), r.fresh, r.changed, r.outcome), (a.as_str(), false, true, "updated"));
    let after = s.get(&a).unwrap().unwrap();
    assert_eq!((after.title.as_str(), after.state.as_str()), ("second", "deferred"));
    assert_eq!((after.id.as_str(), after.created_ms), (a.as_str(), before.created_ms));
    assert!(!after.session_gone && after.updated_ms.is_some());
    assert_eq!(after.messages.len(), 2);
    assert_eq!(s.events(&a).unwrap().len(), 2);
    assert_eq!(after.patches.len(), 2);
    assert_eq!(s.patches(&a).unwrap()[0].text, "new1");
    assert_eq!(s.list().unwrap().len(), 1);
    assert_eq!(s.get(&b).unwrap().unwrap().id, a);
    let again = s.create(CardIn { id: Some(b.clone()), ..replacing("third", &a) }).unwrap();
    assert_eq!((again.id.as_str(), again.changed, again.outcome), (a.as_str(), false, "updated"));
    assert_eq!(s.get(&a).unwrap().unwrap().title, "second");
  }

  #[test]
  fn resend_chain_resolves_every_id_to_the_first_card() {
    let mut s = mem();
    let a = s.create_id(card("a"));
    let b = new_card_id();
    let c = new_card_id();
    s.create(CardIn { id: Some(b.clone()), ..replacing("b", &a) }).unwrap();
    let r = s.create(CardIn { id: Some(c.clone()), ..replacing("c", &b) }).unwrap();
    assert_eq!(r.id, a);
    assert_eq!(s.list().unwrap().len(), 1);
    let (e, _) = s.answer(&c, pick_a()).unwrap();
    assert_eq!(e.card_id, a);
    for id in [&a, &b, &c] {
      assert_eq!(s.get(id).unwrap().unwrap().state, "answered");
      assert_eq!(s.wait_event(id, 0, true).unwrap().unwrap().seq, 1);
    }
  }

  #[test]
  fn answered_and_dismissed_targets_reopen_with_the_previous_answer_kept() {
    let mut s = mem();
    for dismissed in [false, true] {
      let a = s.create_id(card("a"));
      s.answer(&a, AnswerIn { choice: Some("a".into()), dismissed, ..Default::default() }).unwrap();
      let b = new_card_id();
      let r = s.create(CardIn { id: Some(b.clone()), patches: vec![patch("p", "x")], ..replacing("again", &a) }).unwrap();
      assert_eq!((r.id.as_str(), r.fresh, r.changed, r.outcome, r.reopened), (a.as_str(), false, true, "updated", true));
      let v = s.get(&b).unwrap().unwrap();
      assert_eq!((v.id.as_str(), v.title.as_str(), v.state.as_str()), (a.as_str(), "again", "open"));
      assert!(v.answer.is_none() && v.updated_ms.is_some());
      let re = v.reopened.unwrap();
      assert_eq!(re.previous.unwrap().dismissed, dismissed);
      assert_eq!(s.events(&a).unwrap().len(), 1);
      assert!(s.wait_event(&a, 0, true).unwrap().is_none());
      assert!(s.wait_event(&b, 0, true).unwrap().is_none());
      let (e, _) = s.answer(&a, AnswerIn { choice: Some("b".into()), ..Default::default() }).unwrap();
      assert_eq!(e.seq, 2);
      assert_eq!(s.wait_event(&a, 0, true).unwrap().unwrap().seq, 2);
      assert!(s.get(&a).unwrap().unwrap().reopened.is_none());
      assert_eq!(s.events(&a).unwrap().len(), 2);
      let redo = s.create(CardIn { id: Some(b), ..replacing("again", &a) }).unwrap();
      assert_eq!(redo.outcome, "final");
    }
    assert_eq!(s.list().unwrap().len(), 2);
  }

  #[test]
  fn resending_identical_content_to_an_answered_card_stays_final() {
    let mut s = mem();
    let a = s.create_id(keyed("a", "k"));
    s.answer(&a, pick_a()).unwrap();
    let again = s.create(keyed("a", "k")).unwrap();
    assert_eq!((again.id.as_str(), again.outcome, again.reopened, again.changed), (a.as_str(), "final", false, false));
    assert_eq!(s.get(&a).unwrap().unwrap().state, "answered");
    assert_eq!(s.wait_event(&a, 0, false).unwrap().unwrap().seq, 1);
  }

  #[test]
  fn an_any_event_wait_on_a_reopened_card_skips_the_old_answer() {
    let mut s = mem();
    let a = s.create_id(keyed("a", "k"));
    s.answer(&a, pick_a()).unwrap();
    s.create(keyed("a2", "k")).unwrap();
    assert!(s.wait_event(&a, 0, false).unwrap().is_none());
    assert_eq!(s.routing(&a).unwrap().unwrap().reopened_seq, 1);
  }

  #[test]
  fn a_reopened_card_is_listed_open_and_the_badge_survives_until_answered() {
    let mut s = mem();
    let a = s.create_id(keyed("a", "k"));
    s.answer(&a, pick_a()).unwrap();
    assert!(s.get(&a).unwrap().unwrap().reopened.is_none());
    let r = s.create(keyed("a2", "k")).unwrap();
    assert!(r.reopened && r.id == a);
    assert!(s.get(&a).unwrap().unwrap().reopened.is_some());
    let again = s.create(keyed("a3", "k")).unwrap();
    assert!(!again.reopened && again.outcome == "updated");
    assert!(s.get(&a).unwrap().unwrap().reopened.is_some());
    s.answer(&a, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    assert!(s.get(&a).unwrap().unwrap().reopened.is_none());
  }

  #[test]
  fn closed_and_unknown_targets_create_a_new_card() {
    let mut s = mem();
    let h = s.create_id(CardIn { supersede: false, reply_via: "mcp".into(), ..card("old") });
    s.conn.execute("UPDATE cards SET state='closed', closed_reason='superseded' WHERE id=?1", [&h]).unwrap();
    let r = s.create(replacing("new", &h)).unwrap();
    assert!(r.fresh && r.outcome == "created" && r.id != h);
    let unknown = s.create(replacing("fresh", "c_00000000000000000000000000000000")).unwrap();
    assert!(unknown.fresh && unknown.outcome == "created");
    assert_eq!(s.get(&h).unwrap().unwrap().title, "old");
  }

  #[test]
  fn replaces_wins_over_key_even_when_unknown() {
    let mut s = mem();
    let a = s.create_id(keyed("a", "k"));
    let r = s.create(CardIn { replaces: Some("c_00000000000000000000000000000000".into()), ..keyed("b", "k") }).unwrap();
    assert!(r.fresh);
    assert_eq!(s.get(&a).unwrap().unwrap().title, "a");
  }

  #[test]
  fn hook_cards_are_neither_source_nor_target() {
    let mut s = mem();
    let hid = s.create_id(CardIn { key: Some("k".into()), ..hook("h", "s1") });
    assert!(s.create(replacing("x", &hid)).unwrap().fresh);
    assert!(s.create(keyed("y", "k")).unwrap().fresh);
    let a = s.create_id(keyed("a", "k2"));
    let h2 = s.create(CardIn { replaces: Some(a.clone()), key: Some("k2".into()), ..hook("h2", "s1") }).unwrap();
    assert!(h2.fresh);
    assert_eq!(s.get(&a).unwrap().unwrap().title, "a");
  }

  #[test]
  fn shared_task_link_alone_never_merges() {
    let mut s = mem();
    let links = || Links { task: Some("https://tmgr.dev/ws/tasks/1".into()), ..Default::default() };
    let a = s.create_id(CardIn { links: links(), ..card("a") });
    let b = s.create_id(CardIn { links: links(), ..card("b") });
    assert_ne!(a, b);
    assert_eq!(s.list().unwrap().len(), 2);
  }

  #[test]
  fn key_scope_is_agent_and_cwd() {
    let mut s = mem();
    let with = |agent: &str, cwd: Option<&str>| {
      let mut c = keyed("t", "k");
      c.source.agent = agent.into();
      c.source.cwd = cwd.map(Into::into);
      c
    };
    let a = s.create_id(with("claude", Some("/p")));
    assert!(s.create(with("claude", Some("/q"))).unwrap().fresh);
    assert!(s.create(with("codex", Some("/p"))).unwrap().fresh);
    assert!(s.create(with("claude", None)).unwrap().fresh);
    let same = s.create(with("claude", Some("/p"))).unwrap();
    assert_eq!((same.id.as_str(), same.fresh, same.outcome), (a.as_str(), false, "updated"));
    let none = s.create_id(with("cursor", None));
    assert_eq!(s.create(with("cursor", None)).unwrap().id, none);
    assert_eq!(s.list().unwrap().len(), 5);
  }

  #[test]
  fn key_targets_the_newest_card_and_reopens_it_after_a_final_answer() {
    let mut s = mem();
    let a = s.create_id(keyed("a", "k"));
    s.answer(&a, pick_a()).unwrap();
    let again = s.create(keyed("a2", "k")).unwrap();
    assert_eq!((again.id.as_str(), again.outcome), (a.as_str(), "updated"));
    assert_eq!(s.list().unwrap().len(), 1);
  }

  #[test]
  fn supersede_runs_only_for_new_cards() {
    let mut s = mem();
    let old = s.create_id(hook("old", "s1"));
    let a = s.create_id(CardIn { supersede: true, ..keyed("a", "k") });
    assert_eq!(s.get(&old).unwrap().unwrap().state, "open");
    s.create(CardIn { supersede: true, ..keyed("a2", "k") }).unwrap();
    assert_eq!(s.get(&old).unwrap().unwrap().state, "open");
    assert_eq!(s.get(&a).unwrap().unwrap().title, "a2");
  }

  fn owner_side(s: &mut Store, id: &str, text: &str, line: u32, side: &str) -> Event {
    let m = MessageIn {
      text: text.into(),
      file: Some("a.rs".into()),
      line: Some(line),
      side: Some(side.into()),
      ..Default::default()
    };
    s.owner_message(id, m).unwrap()
  }

  fn sides(s: &Store, id: &str) -> Vec<(String, String, Option<String>)> {
    s.get(id).unwrap().unwrap().messages.into_iter().map(|m| (m.author, m.text, m.side)).collect()
  }

  #[test]
  fn owner_sides_are_stored_and_reach_the_agent_event() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    let e = owner_side(&mut s, &id, "gone?", 10, "old");
    assert_eq!(e.thread.unwrap().side.as_deref(), Some("old"));
    owner_side(&mut s, &id, "added?", 10, "new");
    let bogus = MessageIn { text: "x".into(), file: Some("a.rs".into()), line: Some(10), side: Some("up".into()), ..Default::default() };
    s.owner_message(&id, bogus).unwrap();
    let got: Vec<_> = sides(&s, &id).into_iter().map(|m| m.2).collect();
    assert_eq!(got, [Some("old".into()), Some("new".into()), None]);
  }

  #[test]
  fn sideless_reply_joins_the_existing_thread_on_that_line() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_side(&mut s, &id, "gone?", 10, "old");
    s.agent_message(&id, None, vec![lr("a.rs", 10, "yes")]).unwrap();
    assert_eq!(sides(&s, &id).pop().unwrap(), ("agent".into(), "yes".into(), Some("old".into())));
  }

  #[test]
  fn sideless_reply_prefers_the_thread_waiting_for_the_agent() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_side(&mut s, &id, "gone?", 10, "old");
    s.agent_message(&id, None, vec![lr("a.rs", 10, "yes")]).unwrap();
    owner_side(&mut s, &id, "added?", 10, "new");
    s.agent_message(&id, None, vec![lr("a.rs", 10, "also")]).unwrap();
    assert_eq!(sides(&s, &id).pop().unwrap().2.as_deref(), Some("new"));
  }

  #[test]
  fn sideless_reply_on_a_fresh_line_stays_sideless() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    s.agent_message(&id, None, vec![lr("a.rs", 4, "note")]).unwrap();
    assert_eq!(sides(&s, &id).pop().unwrap().2, None);
    let l = LineComment { side: Some("old".into()), ..lr("a.rs", 5, "was") };
    s.agent_message(&id, None, vec![l]).unwrap();
    assert_eq!(sides(&s, &id).pop().unwrap().2.as_deref(), Some("old"));
  }

  #[test]
  fn text_reply_lands_in_the_pending_sided_thread() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_side(&mut s, &id, "gone?", 10, "old");
    s.agent_message(&id, Some("yes".into()), vec![]).unwrap();
    let last = s.get(&id).unwrap().unwrap().messages.pop().unwrap();
    assert_eq!((last.line, last.side.as_deref()), (Some(10), Some("old")));
  }

  #[test]
  fn two_sides_of_one_line_count_as_two_waiting_threads() {
    let mut s = mem();
    let id = s.create_id(card("Review"));
    owner_side(&mut s, &id, "a", 10, "old");
    owner_side(&mut s, &id, "b", 10, "new");
    let err = s.agent_message(&id, Some("hm".into()), vec![]).unwrap_err();
    assert_eq!(err, "2 line threads are waiting: a.rs:10 (deleted), a.rs:10; answer them with line_replies");
  }

  #[test]
  fn legacy_rows_without_a_side_keep_their_anchor_and_replies_stay_sideless() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    let id = "c_11111111111111111111111111111111";
    {
      let c = Connection::open(&path).unwrap();
      c.execute_batch(
        "CREATE TABLE cards(id TEXT PRIMARY KEY, created_ms INTEGER NOT NULL, card TEXT NOT NULL, state TEXT NOT NULL,
           session_gone INTEGER NOT NULL DEFAULT 0, answer TEXT, closed_reason TEXT);
         CREATE TABLE messages(card_id TEXT NOT NULL, seq INTEGER NOT NULL, author TEXT NOT NULL, text TEXT NOT NULL,
           file TEXT, line INTEGER, created_ms INTEGER NOT NULL, PRIMARY KEY(card_id, seq));
         INSERT INTO cards(id, created_ms, card, state) VALUES('c_11111111111111111111111111111111', 5,
           '{\"title\":\"Legacy\"}', 'open');
         INSERT INTO messages(card_id, seq, author, text, file, line, created_ms)
           VALUES('c_11111111111111111111111111111111', 1, 'owner', 'old row', 'a.rs', 10, 6);",
      )
      .unwrap();
    }
    let mut s = Store::open(&path).unwrap();
    assert_eq!(sides(&s, id), [("owner".to_owned(), "old row".to_owned(), None)]);
    s.agent_message(id, None, vec![lr("a.rs", 10, "reply")]).unwrap();
    assert_eq!(sides(&s, id).pop().unwrap(), ("agent".into(), "reply".into(), None));
    owner_side(&mut s, id, "new thread", 10, "new");
    assert_eq!(sides(&s, id).pop().unwrap().2.as_deref(), Some("new"));
  }

  #[test]
  fn old_shape_rows_and_old_databases_still_open() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    {
      let c = Connection::open(&path).unwrap();
      c.execute_batch(
        "CREATE TABLE cards(id TEXT PRIMARY KEY, created_ms INTEGER NOT NULL, card TEXT NOT NULL, state TEXT NOT NULL,
           session_gone INTEGER NOT NULL DEFAULT 0, answer TEXT, closed_reason TEXT);
         CREATE TABLE events(card_id TEXT NOT NULL, seq INTEGER NOT NULL, json TEXT NOT NULL, PRIMARY KEY(card_id, seq));
         CREATE TABLE messages(card_id TEXT NOT NULL, seq INTEGER NOT NULL, author TEXT NOT NULL, text TEXT NOT NULL,
           file TEXT, line INTEGER, created_ms INTEGER NOT NULL, PRIMARY KEY(card_id, seq));
         INSERT INTO cards(id, created_ms, card, state) VALUES('c_11111111111111111111111111111111', 5,
           '{\"title\":\"Legacy\",\"diff\":{\"repo\":\"/r\"},\"links\":{\"pr\":\"https://x.test/1\"}}', 'open');",
      )
      .unwrap();
    }
    let mut s = Store::open(&path).unwrap();
    let id = "c_11111111111111111111111111111111";
    let v = s.get(id).unwrap().unwrap();
    assert_eq!((v.title.as_str(), v.created_ms, v.updated_ms), ("Legacy", 5, None));
    assert!(v.diffs.is_empty() && v.patches.is_empty() && v.diff.is_some());
    assert_eq!(s.list().unwrap().len(), 1);
    let r = s.create(CardIn { replaces: Some(id.into()), ..card("Fresh") }).unwrap();
    assert_eq!((r.id.as_str(), r.outcome), (id, "updated"));
    assert!(Store::open(&path).unwrap().get(id).unwrap().unwrap().updated_ms.is_some());
  }

  const TASK_211: &str = "https://tmgr.dev/ws/tasks/211";
  const TASK_212: &str = "https://tmgr.dev/ws/tasks/212";
  const SHIP_Q: &str = "Should we ship the 2.4 release to production today?";
  const DAY_MS: i64 = 86_400_000;

  fn asked(title: &str, question: &str, task: Option<&str>) -> CardIn {
    CardIn {
      question: Some(question.into()),
      links: Links { task: task.map(Into::into), ..Default::default() },
      force_new: Some(false),
      ..card(title)
    }
  }

  fn finished(s: &mut Store, c: CardIn) -> String {
    let id = s.create_id(c);
    s.answer(&id, pick_a()).unwrap();
    id
  }

  fn backdate(s: &Store, id: &str, ms: i64) {
    s.conn.execute("UPDATE cards SET created_ms=?1 WHERE id=?2", params![ms, id]).unwrap();
  }

  fn ids(found: Vec<Found>) -> Vec<String> {
    found.into_iter().map(|f| f.card_id).collect()
  }

  #[test]
  fn a_similar_answered_card_is_returned_instead_of_a_new_one() {
    let mut s = mem();
    let old = finished(&mut s, asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    let again = s.create(CardIn { key: Some("new-key".into()), ..asked("Ship 2.4 now?", SHIP_Q, Some(TASK_211)) }).unwrap();
    assert_eq!((again.id.as_str(), again.fresh, again.changed, again.outcome), (old.as_str(), false, false, OUTCOME_SIMILAR));
    assert_eq!(again.similar.len(), 1);
    assert_eq!(again.similar[0].card_id, old);
    assert_eq!(again.similar[0].choice_label.as_deref(), Some("Ship"));
    assert_eq!(s.list().unwrap().len(), 1);
  }

  #[test]
  fn a_different_version_number_or_letter_is_not_similar() {
    let mut s = mem();
    finished(&mut s, asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    let c = s.create(asked("Ship 2.5?", "Should we ship the 2.5 release to production today?", Some(TASK_211))).unwrap();
    assert!(c.fresh);
    finished(&mut s, asked("Approve X", "Do you approve the migration plan for the billing tables?", Some(TASK_212)));
    let c = s.create(asked("Approve Y", "Do you approve the migration plan for the billing tables?", Some(TASK_212))).unwrap();
    assert!(c.fresh);
  }

  #[test]
  fn a_half_overlap_is_not_similar() {
    let mut s = mem();
    finished(&mut s, asked("Flag", "Keep the feature flag for checkout?", Some(TASK_211)));
    assert!(s.create(asked("Flag", "Remove the feature flag for checkout?", Some(TASK_211))).unwrap().fresh);
  }

  #[test]
  fn the_newest_match_comes_first() {
    let mut s = mem();
    let first = finished(&mut s, asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    backdate(&s, &first, now_ms() - 2 * DAY_MS);
    let second = s.create_id(CardIn { force_new: Some(true), ..asked("Ship 2.4?", SHIP_Q, Some(TASK_211)) });
    s.answer(&second, pick_a()).unwrap();
    let again = s.create(asked("Ship 2.4?", SHIP_Q, Some(TASK_211))).unwrap();
    assert_eq!(ids(again.similar), [second, first]);
  }

  #[test]
  fn hook_cards_do_not_crowd_out_the_scan() {
    let mut s = mem();
    let old = finished(&mut s, asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    backdate(&s, &old, now_ms() - DAY_MS);
    for i in 0..60 {
      s.create_id(hook(&format!("hook {i}"), &format!("s{i}")));
    }
    assert_eq!(s.create(asked("Ship 2.4?", SHIP_Q, Some(TASK_211))).unwrap().outcome, OUTCOME_SIMILAR);
  }

  #[test]
  fn leading_non_task_prefixes_are_not_keys() {
    assert_eq!(title_key("UTF-8 handling"), None);
    assert_eq!(title_key("TM-211: x").as_deref(), Some("tm-211"));
  }

  #[test]
  fn another_task_is_never_similar() {
    let mut s = mem();
    finished(&mut s, asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    assert!(s.create(asked("Ship 2.4?", SHIP_Q, Some(TASK_212))).unwrap().fresh);
    assert_eq!(s.list().unwrap().len(), 2);
  }

  #[test]
  fn different_questions_for_the_same_task_are_not_similar() {
    let mut s = mem();
    finished(&mut s, asked("TM-211: Ship 2.4?", SHIP_Q, None));
    let other = "Which database should hold the audit log for the billing service?";
    assert!(s.create(asked("TM-211: Ship 2.4?", other, None)).unwrap().fresh);
  }

  #[test]
  fn cards_without_a_task_are_never_deduped() {
    let mut s = mem();
    finished(&mut s, asked("Ship 2.4?", SHIP_Q, None));
    assert!(s.create(asked("Ship 2.4?", SHIP_Q, None)).unwrap().fresh);
    assert_eq!(s.list().unwrap().len(), 2);
  }

  #[test]
  fn a_task_key_at_the_start_of_the_title_is_the_task_without_a_link() {
    let mut s = mem();
    let old = finished(&mut s, asked("TM-211: Ship 2.4?", SHIP_Q, None));
    let again = s.create(asked("TM-211: Ship 2.4 now?", SHIP_Q, None)).unwrap();
    assert_eq!((again.id.as_str(), again.outcome), (old.as_str(), OUTCOME_SIMILAR));
  }

  #[test]
  fn a_task_key_in_the_middle_of_the_title_is_not_a_task() {
    let mut s = mem();
    finished(&mut s, asked("Ship 2.4 for TM-211?", SHIP_Q, None));
    assert!(s.create(asked("Ship 2.4 for TM-211 now?", SHIP_Q, None)).unwrap().fresh);
  }

  #[test]
  fn force_new_true_bypasses_dedup_while_default_none_deduplicates() {
    let mut s = mem();
    let first = finished(&mut s, asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    let forced = CardIn { force_new: Some(true), ..asked("Ship 2.4?", SHIP_Q, Some(TASK_211)) };
    assert!(s.create(forced).unwrap().fresh);
    let default_client = CardIn { force_new: None, ..asked("Ship 2.4?", SHIP_Q, Some(TASK_211)) };
    let res = s.create(default_client).unwrap();
    assert!(!res.fresh);
    assert_eq!(res.outcome, OUTCOME_SIMILAR);
    assert!(!res.id.is_empty() && (res.id == first || res.similar.iter().any(|m| m.card_id == first)));
    assert_eq!(s.list().unwrap().len(), 2);
  }

  #[test]
  fn dismissed_matches_count_and_are_flagged_without_a_choice() {
    let mut s = mem();
    let old = s.create_id(asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    s.answer(&old, AnswerIn { choice: Some("a".into()), dismissed: true, ..Default::default() }).unwrap();
    let again = s.create(asked("Ship 2.4 now?", SHIP_Q, Some(TASK_211))).unwrap();
    assert_eq!(again.outcome, OUTCOME_SIMILAR);
    assert_eq!(again.similar[0].state, "dismissed");
    assert!(again.similar[0].dismissed);
    assert_eq!(again.similar[0].choice_label, None);
  }

  #[test]
  fn open_matches_count_and_report_their_state() {
    let mut s = mem();
    let old = s.create_id(asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    let again = s.create(asked("Ship 2.4 now?", SHIP_Q, Some(TASK_211))).unwrap();
    assert_eq!((again.id.as_str(), again.outcome), (old.as_str(), OUTCOME_SIMILAR));
    assert_eq!(again.similar[0].state, "open");
  }

  #[test]
  fn review_release_and_check_cards_are_never_matched() {
    let mut s = mem();
    finished(&mut s, asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    for kind in ["review", "release", "check"] {
      let c = CardIn { kind: kind.into(), ..asked("Ship 2.4?", SHIP_Q, Some(TASK_211)) };
      assert!(s.create(c).unwrap().fresh, "{kind}");
    }
  }

  #[test]
  fn cards_older_than_seven_days_are_not_matched() {
    let mut s = mem();
    let old = finished(&mut s, asked("Ship 2.4?", SHIP_Q, Some(TASK_211)));
    backdate(&s, &old, now_ms() - 6 * DAY_MS);
    assert_eq!(s.create(asked("Ship 2.4 now?", SHIP_Q, Some(TASK_211))).unwrap().outcome, OUTCOME_SIMILAR);
    backdate(&s, &old, now_ms() - 8 * DAY_MS);
    assert!(s.create(asked("Ship 2.4 now?", SHIP_Q, Some(TASK_211))).unwrap().fresh);
  }

  #[test]
  fn the_key_resend_path_runs_before_the_similarity_check() {
    let mut s = mem();
    let old = s.create_id(CardIn { key: Some("k".into()), ..asked("Ship 2.4?", SHIP_Q, Some(TASK_211)) });
    let again = s.create(CardIn { key: Some("k".into()), ..asked("Ship 2.4 now?", SHIP_Q, Some(TASK_211)) }).unwrap();
    assert_eq!((again.id.as_str(), again.outcome), (old.as_str(), OUTCOME_UPDATED));
    let forced = CardIn { force_new: Some(true), key: Some("k".into()), ..asked("Ship 2.4 later?", SHIP_Q, Some(TASK_211)) };
    assert_eq!(s.create(forced).unwrap().id, old);
    assert_eq!(s.list().unwrap().len(), 1);
  }

  #[test]
  fn find_filters_by_task_key_query_and_answer_text_newest_first() {
    let mut s = mem();
    let a = finished(&mut s, asked("TM-211: Ship 2.4?", SHIP_Q, None));
    let b = s.create_id(CardIn { key: Some("ops/2".into()), ..asked("Roll back the cache", "Which path?", Some(TASK_211)) });
    s.answer(&b, AnswerIn { free_text: Some("use the fallback path".into()), ..Default::default() }).unwrap();
    let c = s.create_id(asked("Unrelated ask", "Anything?", None));
    s.answer(&c, AnswerIn { note: Some("database migration rollback".into()), ..Default::default() }).unwrap();
    let open = s.create_id(asked("Open one", "Still open?", Some(TASK_211)));
    let hook_card = CardIn { reply_via: "hook".into(), kind: "stopped".into(), ..asked("Stopped", "Done?", Some(TASK_211)) };
    let hooked = s.create_id(hook_card);
    s.answer(&hooked, pick_a()).unwrap();
    let g = finished(&mut s, asked("TM-211: Ship again", "Which release train carries the 2.5 hotfixes?", Some(TASK_211)));

    assert_eq!(ids(s.find(Some(TASK_211), None, None, 10).unwrap()), [g.clone(), b.clone()]);
    assert_eq!(ids(s.find(Some("TM-211"), None, None, 10).unwrap()), [g.clone(), a.clone()]);
    assert_eq!(ids(s.find(None, None, Some("ship"), 10).unwrap()), [g.clone(), a.clone()]);
    assert_eq!(ids(s.find(None, None, Some("rollback MIGRATION"), 10).unwrap()), std::slice::from_ref(&c));
    assert_eq!(ids(s.find(None, None, Some("fallback"), 10).unwrap()), std::slice::from_ref(&b));
    assert_eq!(ids(s.find(None, Some("ops/"), None, 10).unwrap()), std::slice::from_ref(&b));
    assert_eq!(ids(s.find(None, None, None, 1).unwrap()), std::slice::from_ref(&g));
    let all = ids(s.find(None, None, None, 10).unwrap());
    assert!(!all.contains(&open) && !all.contains(&hooked));
    let found_b = s.find(Some(TASK_211), None, None, 10).unwrap().pop().unwrap();
    assert_eq!(found_b.question.as_deref(), Some("Which path?"));
    assert_eq!(found_b.free_text.as_deref(), Some("use the fallback path"));
    assert_eq!(found_b.key.as_deref(), Some("ops/2"));
    assert_eq!(found_b.task.as_deref(), Some(TASK_211));
  }

  #[test]
  fn find_caps_the_limit_at_fifty() {
    let mut s = mem();
    for n in 0..55 {
      finished(&mut s, asked(&format!("Ask {n}"), "Q?", None));
    }
    assert_eq!(s.find(None, None, None, 1000).unwrap().len(), 50);
    assert_eq!(s.find(None, None, None, 10).unwrap().len(), 10);
  }

  fn inbox_for(endpoint: &str) -> Inbox {
    Inbox { kind: "claude".into(), endpoint: endpoint.into(), token: Some(Secret::new("tok")), session: Some("sx".into()) }
  }

  fn targets(s: &Store, id: &str) -> Vec<String> {
    s.routing(id).unwrap().unwrap().targets.into_iter().map(|t| t.endpoint).collect()
  }

  #[test]
  fn a_create_with_an_inbox_registers_the_target_under_the_canonical_id() {
    let mut s = mem();
    let first = s.create_with(keyed("Alpha", "k1"), Some(inbox_for("/tmp/cc-socks/1.sock"))).unwrap();
    assert_eq!(first.outcome, OUTCOME_CREATED);
    let again = s.create_with(CardIn { id: Some("c_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()), ..keyed("Alpha 2", "k1") }, Some(inbox_for("/tmp/cc-socks/2.sock"))).unwrap();
    assert_eq!(again.outcome, OUTCOME_UPDATED);
    assert_eq!(again.id, first.id);
    assert_eq!(targets(&s, &first.id), ["/tmp/cc-socks/1.sock", "/tmp/cc-socks/2.sock"]);
    let alias = s.create_with(replacing("Alpha 3", &first.id), Some(inbox_for("/tmp/cc-socks/3.sock"))).unwrap();
    assert_eq!(alias.id, first.id);
    assert_eq!(targets(&s, &first.id).len(), 3);
    assert!(s.get(&first.id).unwrap().unwrap().push);
  }

  #[test]
  fn similar_outcomes_register_no_target_and_a_reopen_registers_one() {
    let mut s = mem();
    let done = finished(&mut s, asked("Ship v2 release", "Which one?", Some("TM-1")));
    let sim = s.create_with(asked("Ship v2 release", "Which one?", Some("TM-1")), Some(inbox_for("/tmp/cc-socks/9.sock"))).unwrap();
    assert_eq!(sim.outcome, OUTCOME_SIMILAR);
    assert!(targets(&s, &done).is_empty());
    let reopened = s.create_with(replacing("again", &done), Some(inbox_for("/tmp/cc-socks/9.sock"))).unwrap();
    assert_eq!(reopened.outcome, OUTCOME_UPDATED);
    assert_eq!(targets(&s, &done), ["/tmp/cc-socks/9.sock"]);
  }

  #[test]
  fn closing_marking_gone_and_superseding_delete_targets() {
    let mut s = mem();
    let a = s.create_with(hook("one", "s1"), Some(inbox_for("/tmp/cc-socks/1.sock"))).unwrap().id;
    s.close_session("claude", "s1").unwrap();
    assert!(targets(&s, &a).is_empty());
    let b = s.create_with(hook("two", "s2"), Some(inbox_for("/tmp/cc-socks/2.sock"))).unwrap().id;
    let c = s.create_with(hook("three", "s2"), Some(inbox_for("/tmp/cc-socks/3.sock"))).unwrap().id;
    assert!(targets(&s, &b).is_empty());
    assert_eq!(targets(&s, &c).len(), 1);
    s.mark_gone(std::slice::from_ref(&c)).unwrap();
    assert!(targets(&s, &c).is_empty());
    assert!(!s.get(&c).unwrap().unwrap().push);
  }

  #[test]
  fn the_latest_delivery_row_wins_and_a_later_state_overwrites() {
    let mut s = mem();
    let id = s.create(card("Q")).unwrap().id;
    assert_eq!(s.record_delivery(&id, 1, "sent", "claude", "").unwrap(), Recorded::New);
    assert_eq!(s.record_delivery(&id, 1, "sent", "claude", "").unwrap(), Recorded::Same);
    assert_eq!(s.record_delivery(&id, 1, "delivered", "agent", "").unwrap(), Recorded::Changed);
    s.record_delivery(&id, 2, "queued", "runner", "w").unwrap();
    let d = s.get(&id).unwrap().unwrap().delivery.unwrap();
    assert_eq!((d.state.as_str(), d.via.as_str()), ("queued", "runner"));
    let json = serde_json::to_value(s.get(&id).unwrap().unwrap()).unwrap();
    assert_eq!(json["delivery"]["detail"], "w");
    assert_eq!(json["push"], false);
  }

  const CLOUD_TASK: &str = "https://tmgr.dev/ws/tasks/211";

  fn linked(title: &str, task: &str) -> CardIn {
    CardIn { links: Links { task: Some(task.into()), ..Default::default() }, ..card(title) }
  }

  fn delivery_state(s: &Store, id: &str, seq: u64) -> (String, String, String) {
    s.conn
      .query_row("SELECT state, via, detail FROM deliveries WHERE card_id=?1 AND seq=?2", params![id, seq as i64], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
      })
      .unwrap()
  }

  #[test]
  fn a_delivered_or_sent_row_is_never_downgraded() {
    let mut s = mem();
    let id = s.create(card("Q")).unwrap().id;
    s.record_delivery(&id, 1, "delivered", "agent", "").unwrap();
    assert_eq!(s.record_delivery(&id, 1, "undelivered", "runner", "session closed").unwrap(), Recorded::Same);
    assert_eq!(delivery_state(&s, &id, 1), ("delivered".into(), "agent".into(), "".into()));
    s.record_delivery(&id, 2, "sent", "claude", "").unwrap();
    assert_eq!(s.record_delivery(&id, 2, "queued", "runner", "w").unwrap(), Recorded::Same);
    assert_eq!(delivery_state(&s, &id, 2).0, "sent");
    assert_eq!(s.record_delivery(&id, 2, "delivered", "agent", "").unwrap(), Recorded::Changed);
    assert_eq!(s.record_delivery(&id, 2, "sent", "claude", "").unwrap(), Recorded::Same);
    assert_eq!(delivery_state(&s, &id, 2).0, "delivered");
    s.record_delivery(&id, 3, "undelivered", "runner", "x").unwrap();
    assert_eq!(s.record_delivery(&id, 3, "queued", "runner", "w").unwrap(), Recorded::Changed);
  }

  #[test]
  fn answers_store_their_time_in_the_event_row() {
    let mut s = mem();
    let id = s.create(card("Q")).unwrap().id;
    let before = now_ms();
    s.answer(&id, pick_a()).unwrap();
    let at: Option<i64> =
      s.conn.query_row("SELECT at_ms FROM events WHERE card_id=?1 AND seq=1", [&id], |r| r.get(0)).unwrap();
    assert!(at.unwrap() >= before);
  }

  #[test]
  fn a_final_answer_on_a_cloud_task_is_pending_once() {
    let mut s = mem();
    let id = s.create(linked("Ship?", CLOUD_TASK)).unwrap().id;
    assert!(s.pending_task_comments().unwrap().is_empty());
    s.answer(&id, pick_a()).unwrap();
    let _ = s.answer(&id, pick_a());
    let pending = s.pending_task_comments().unwrap();
    assert_eq!(pending.len(), 1);
    let p = &pending[0];
    assert_eq!((p.card_id.as_str(), p.seq, p.task_id, p.origin.as_str()), (id.as_str(), 1, 211, "https://tmgr.dev"));
    assert_eq!(p.workspace, "ws");
    assert!(p.body.contains(&format!("[decision {id}#1]")));
    assert!(p.body.contains("Ship?") && p.body.contains("Ship") && p.body.contains(&id));
    s.mark_task_comment(&id, 1).unwrap();
    s.mark_task_comment(&id, 1).unwrap();
    assert!(s.pending_task_comments().unwrap().is_empty());
    let _ = s.answer(&id, pick_a());
    assert!(s.pending_task_comments().unwrap().is_empty());
  }

  #[test]
  fn body_carries_question_free_text_and_note() {
    let mut s = mem();
    let c = CardIn { question: Some("Which way?".into()), ..linked("Route", CLOUD_TASK) };
    let id = s.create(c).unwrap().id;
    s.answer(&id, AnswerIn { free_text: Some("Take the long one".into()), note: Some("trust me".into()), ..Default::default() })
      .unwrap();
    let body = s.pending_task_comments().unwrap().remove(0).body;
    for part in ["Route", "Which way?", "Take the long one", "trust me", &id] {
      assert!(body.contains(part), "{part} missing in {body}");
    }
  }

  #[test]
  fn task_links_are_found_in_items_and_unusable_ones_are_skipped() {
    let mut s = mem();
    let items = CardIn {
      links: Links {
        items: vec![LinkItem { kind: "task".into(), url: "http://localhost:8080/team/tasks/9".into(), label: None }],
        ..Default::default()
      },
      ..card("Items")
    };
    let a = s.create(items).unwrap().id;
    let bare = s.create(linked("Bare", "TM-5")).unwrap().id;
    let none = s.create(card("None")).unwrap().id;
    let deferred = s.create(linked("Later", CLOUD_TASK)).unwrap().id;
    let bare_dismissed = s.create(linked("Dismissed", CLOUD_TASK)).unwrap().id;
    let text_dismissed = s.create(linked("Dismissed with text", "https://tmgr.dev/ws/tasks/12")).unwrap().id;
    for id in [&a, &bare, &none] {
      s.answer(id, pick_a()).unwrap();
    }
    s.answer(&deferred, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    s.answer(&bare_dismissed, AnswerIn { dismissed: true, ..Default::default() }).unwrap();
    s.answer(&text_dismissed, AnswerIn { dismissed: true, free_text: Some("not needed".into()), ..Default::default() })
      .unwrap();
    let mut got: Vec<_> = s.pending_task_comments().unwrap().into_iter().map(|p| (p.card_id, p.task_id, p.origin)).collect();
    got.sort();
    let mut want = vec![
      (a, 9, "http://localhost:8080".to_owned()),
      (text_dismissed, 12, "https://tmgr.dev".to_owned()),
    ];
    want.sort();
    assert_eq!(got, want);
  }

  #[test]
  fn history_picked_up_before_the_table_existed_is_backfilled_and_the_rest_is_pending() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    let (picked, unpicked, none) = {
      let mut s = Store::open(&path).unwrap();
      let picked = s.create(linked("Picked", CLOUD_TASK)).unwrap().id;
      let unpicked = s.create(linked("Unpicked", CLOUD_TASK)).unwrap().id;
      let none = s.create(linked("Old", CLOUD_TASK)).unwrap().id;
      for id in [&picked, &unpicked, &none] {
        s.answer(id, pick_a()).unwrap();
      }
      s.record_delivery(&picked, 1, "delivered", "agent", "").unwrap();
      s.record_delivery(&unpicked, 1, "undelivered", "runner", "session closed").unwrap();
      s.conn.execute("DROP TABLE task_comments", []).unwrap();
      (picked, unpicked, none)
    };
    let s = Store::open(&path).unwrap();
    let mut got: Vec<_> = s.pending_task_comments().unwrap().into_iter().map(|p| p.card_id).collect();
    got.sort();
    let mut want = vec![unpicked, none];
    want.sort();
    assert_eq!(got, want);
    let kept: i64 = s.conn.query_row("SELECT COUNT(*) FROM task_comments WHERE card_id=?1", [&picked], |r| r.get(0)).unwrap();
    assert_eq!(kept, 1);
    drop(s);
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.pending_task_comments().unwrap().len(), 2);
  }

  #[test]
  fn a_skipped_comment_is_not_pending_survives_reopen_and_shows_in_pending_delivery() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    let id = {
      let mut s = Store::open(&path).unwrap();
      let id = s.create(linked_via("Ship?", "mcp")).unwrap().id;
      s.answer(&id, pick_a()).unwrap();
      assert_eq!(s.pending_task_comments().unwrap().len(), 1);
      assert_eq!(s.pending_delivery().unwrap()[0].comment_skipped, None);
      s.skip_task_comment(&id, 1, "workspace mismatch").unwrap();
      s.skip_task_comment(&id, 1, "workspace mismatch").unwrap();
      assert!(s.pending_task_comments().unwrap().is_empty());
      id
    };
    let s = Store::open(&path).unwrap();
    assert!(s.pending_task_comments().unwrap().is_empty());
    let got = s.pending_delivery().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].card_id.as_str(), got[0].comment_skipped.as_deref()), (id.as_str(), Some("workspace mismatch")));
  }

  #[test]
  fn the_skip_reason_is_capped() {
    let mut s = mem();
    let id = s.create(linked_via("Ship?", "mcp")).unwrap().id;
    s.answer(&id, pick_a()).unwrap();
    s.skip_task_comment(&id, 1, &"x".repeat(200)).unwrap();
    assert_eq!(s.pending_delivery().unwrap()[0].comment_skipped.as_deref().unwrap().chars().count(), 64);
  }

  #[test]
  fn a_database_without_the_skipped_column_is_migrated() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    let id = {
      let mut s = Store::open(&path).unwrap();
      let id = s.create(linked_via("Ship?", "mcp")).unwrap().id;
      s.answer(&id, pick_a()).unwrap();
      s.conn.execute_batch("DROP TABLE task_comments; CREATE TABLE task_comments(card_id TEXT NOT NULL, seq INTEGER NOT NULL, posted_ms INTEGER NOT NULL, PRIMARY KEY(card_id, seq));").unwrap();
      s.mark_task_comment(&id, 1).unwrap();
      id
    };
    let s = Store::open(&path).unwrap();
    let cols: i64 = s.conn.query_row("SELECT COUNT(*) FROM pragma_table_info('task_comments') WHERE name='skipped'", [], |r| r.get(0)).unwrap();
    assert_eq!(cols, 1);
    assert!(s.pending_task_comments().unwrap().is_empty());
    s.skip_task_comment(&id, 2, "workspace mismatch").unwrap();
  }

  fn expecting(title: &str, via: &str, kind: &str) -> CardIn {
    CardIn { reply_via: via.into(), kind: kind.into(), ..card(title) }
  }

  const HALF_HOUR: i64 = 30 * 60 * 1000;

  fn answered_at(s: &mut Store, c: CardIn, at: i64) -> String {
    let id = s.create(c).unwrap().id;
    s.answer(&id, pick_a()).unwrap();
    s.conn.execute("UPDATE events SET at_ms=?2 WHERE card_id=?1", params![id, at]).unwrap();
    id
  }

  fn unpicked_at(s: &Store, id: &str, now: i64) -> bool {
    s.get_at(id, now).unwrap().unwrap().unpicked
  }

  #[test]
  fn unpicked_flips_after_thirty_minutes_without_a_pickup() {
    let mut s = mem();
    let id = answered_at(&mut s, expecting("Q", "mcp", "decision"), 1_000);
    assert!(!unpicked_at(&s, &id, 1_000 + HALF_HOUR));
    assert!(unpicked_at(&s, &id, 1_001 + HALF_HOUR));
    s.record_delivery(&id, 1, "undelivered", "runner", "session closed").unwrap();
    assert!(unpicked_at(&s, &id, 1_001 + HALF_HOUR));
    s.record_delivery(&id, 1, "delivered", "agent", "").unwrap();
    assert!(!unpicked_at(&s, &id, 1_001 + HALF_HOUR));
    let sent = answered_at(&mut s, expecting("Q2", "cli", "decision"), 1_000);
    s.record_delivery(&sent, 1, "sent", "claude", "").unwrap();
    assert!(!unpicked_at(&s, &sent, 10 * HALF_HOUR));
  }

  #[test]
  fn unpicked_only_counts_cards_that_expect_an_agent() {
    let mut s = mem();
    let late = 10 * HALF_HOUR;
    let cli = answered_at(&mut s, expecting("A", "cli", "decision"), 1);
    let stopped = answered_at(&mut s, expecting("B", "hook", "stopped"), 1);
    let permission = answered_at(&mut s, expecting("C", "hook", "permission"), 1);
    assert!(unpicked_at(&s, &cli, late) && unpicked_at(&s, &stopped, late));
    assert!(!unpicked_at(&s, &permission, late));
    let open = s.create(expecting("D", "mcp", "decision")).unwrap().id;
    assert!(!unpicked_at(&s, &open, late));
    let dismissed = s.create(expecting("E", "mcp", "decision")).unwrap().id;
    s.answer(&dismissed, AnswerIn { dismissed: true, ..Default::default() }).unwrap();
    assert!(unpicked_at(&s, &dismissed, now_ms() + late));
    let deferred = s.create(expecting("F", "mcp", "decision")).unwrap().id;
    s.answer(&deferred, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    assert!(!unpicked_at(&s, &deferred, now_ms() + late));
  }

  #[test]
  fn answer_time_falls_back_to_the_card_update_then_the_delivery() {
    let mut s = mem();
    let id = answered_at(&mut s, expecting("Q", "mcp", "decision"), 0);
    s.conn.execute("UPDATE events SET at_ms=NULL WHERE card_id=?1", [&id]).unwrap();
    s.conn.execute("UPDATE cards SET updated_ms=5000 WHERE id=?1", [&id]).unwrap();
    assert!(!unpicked_at(&s, &id, 5_000 + HALF_HOUR));
    assert!(unpicked_at(&s, &id, 5_001 + HALF_HOUR));
    s.conn.execute("UPDATE cards SET updated_ms=NULL WHERE id=?1", [&id]).unwrap();
    s.record_delivery(&id, 1, "undelivered", "runner", "x").unwrap();
    let at: i64 = s.conn.query_row("SELECT at_ms FROM deliveries WHERE card_id=?1", [&id], |r| r.get(0)).unwrap();
    assert!(!unpicked_at(&s, &id, at + HALF_HOUR));
    assert!(unpicked_at(&s, &id, at + HALF_HOUR + 1));
  }

  #[test]
  fn pending_delivery_lists_unpicked_final_cards_oldest_answer_first() {
    let mut s = mem();
    let late = answered_at(&mut s, linked_via("Late", "mcp"), 2_000);
    let early = answered_at(&mut s, linked_via("Early", "cli"), 1_000);
    let picked = answered_at(&mut s, linked_via("Picked", "mcp"), 500);
    s.record_delivery(&picked, 1, "delivered", "agent", "").unwrap();
    let hooked = answered_at(&mut s, expecting("Hook", "hook", "permission"), 100);
    let _ = hooked;
    let got = s.pending_delivery_at(10_000).unwrap();
    assert_eq!(got.iter().map(|d| d.card_id.as_str()).collect::<Vec<_>>(), vec![early.as_str(), late.as_str()]);
    assert_eq!(got[0].answered_ms, 1_000);
    assert_eq!(got[0].delivery_state, "none");
    assert_eq!(got[0].title, "Early");
    assert_eq!(got[0].task.as_deref(), Some(CLOUD_TASK));
    s.record_delivery(&early, 1, "undelivered", "runner", "session closed").unwrap();
    assert_eq!(s.pending_delivery_at(10_000).unwrap()[0].delivery_state, "undelivered");
  }

  fn linked_via(title: &str, via: &str) -> CardIn {
    CardIn { reply_via: via.into(), ..linked(title, CLOUD_TASK) }
  }

  const DAY: i64 = 24 * 3600 * 1000;

  #[test]
  fn answers_older_than_a_week_are_neither_badged_nor_listed() {
    let mut s = mem();
    let now = 100 * DAY;
    let old = answered_at(&mut s, linked_via("Old", "mcp"), now - 7 * DAY - 1);
    let recent = answered_at(&mut s, linked_via("Recent", "mcp"), now - 7 * DAY + 1);
    assert!(!unpicked_at(&s, &old, now));
    assert!(unpicked_at(&s, &recent, now));
    let got: Vec<_> = s.pending_delivery_at(now).unwrap().into_iter().map(|d| d.card_id).collect();
    assert_eq!(got, vec![recent]);
  }

  #[test]
  fn drain_pending_acks_specific_cards_and_deduplicates_aliases() {
    let mut s = mem();
    let a = answered_at(&mut s, linked_via("A", "mcp"), 1_000);
    let b = answered_at(&mut s, linked_via("B", "cli"), 2_000);
    s.conn.execute("INSERT INTO aliases(alias, card_id) VALUES(?1, ?2)", params!["c_alias_a", &a]).unwrap();
    let drained = s
      .drain_pending_at(10_000, &["c_alias_a".into(), a.clone()], None, false, false, Some("handled"))
      .unwrap();
    assert_eq!(drained.len(), 1);
    assert_eq!((drained[0].card_id.as_str(), drained[0].via.as_str()), (a.as_str(), "drain"));
    assert_eq!(delivery_state(&s, &a, 1), ("delivered".into(), "drain".into(), "handled".into()));
    let left: Vec<_> = s.pending_delivery_at(10_000).unwrap().into_iter().map(|d| d.card_id).collect();
    assert_eq!(left, vec![b]);
  }

  #[test]
  fn drain_pending_expires_answers_older_than_cutoff_including_past_seven_day_window() {
    let mut s = mem();
    let now = 100 * DAY;
    let ancient = answered_at(&mut s, linked_via("Ancient", "mcp"), now - 10 * DAY);
    let stale = answered_at(&mut s, linked_via("Stale", "mcp"), now - 2 * DAY);
    let fresh = answered_at(&mut s, linked_via("Fresh", "mcp"), now - 3_600_000);
    let drained = s
      .drain_pending_at(now, &[], Some((24 * 3600 * 1000) as u64), false, true, None)
      .unwrap();
    assert_eq!(drained.iter().map(|d| d.card_id.as_str()).collect::<Vec<_>>(), vec![ancient.as_str(), stale.as_str()]);
    assert!(drained.iter().all(|d| d.via == "expired"));
    assert_eq!(delivery_state(&s, &ancient, 1), ("delivered".into(), "expired".into(), "expired".into()));
    assert_eq!(delivery_state(&s, &stale, 1), ("delivered".into(), "expired".into(), "expired".into()));
    let left: Vec<_> = s.pending_delivery_at(now).unwrap().into_iter().map(|d| d.card_id).collect();
    assert_eq!(left, vec![fresh]);
  }

  #[test]
  fn drain_pending_validates_selectors_and_unknown_ids() {
    let mut s = mem();
    let a = answered_at(&mut s, linked_via("A", "mcp"), 1_000);
    assert!(s.drain_pending_at(10_000, &[], None, false, false, None).is_err());
    assert!(s.drain_pending_at(10_000, &["c_missing".into()], None, false, false, None).is_err());
    let drained = s.drain_pending_at(10_000, &[], None, true, false, None).unwrap();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].card_id, a);
    assert!(s.pending_delivery_at(10_000).unwrap().is_empty());
  }

  #[test]
  fn reassign_pending_pickup_marks_delivered_and_prevents_double_claim() {
    let mut s = mem();
    let id = answered_at(&mut s, linked_via("Pick me", "mcp"), 1_000);
    let (canon, ev) = s.reassign_pending(&id, None, Some("successor-1")).unwrap();
    assert_eq!(canon, id);
    assert_eq!(ev.choice.as_deref(), Some("a"));
    assert_eq!(delivery_state(&s, &id, 1), ("delivered".into(), "successor".into(), "successor-1".into()));
    assert!(s.pending_delivery_at(10_000).unwrap().is_empty());
    assert!(s.reassign_pending(&id, None, None).is_err());
  }

  #[test]
  fn reassign_pending_to_runner_preserves_provenance_and_updates_delivery_target() {
    let mut s = mem();
    let card = CardIn {
      reply_via: "mcp".into(),
      source: Source { agent: "other".into(), runner_session: Some("old-sess".into()), ..Default::default() },
      ..linked("Hand off", CLOUD_TASK)
    };
    let id = answered_at(&mut s, card, 1_000);
    s.mark_gone(std::slice::from_ref(&id)).unwrap();
    s.record_delivery(&id, 1, "undelivered", "runner", "session closed").unwrap();
    assert_eq!(s.delivery_target(&id).unwrap().as_deref(), Some("runner:old-sess"));
    let (canon, ev) = s.reassign_pending(&id, Some("s_abcdefghij"), None).unwrap();
    assert_eq!((canon.as_str(), ev.seq), (id.as_str(), 1));
    assert_eq!(s.delivery_target(&id).unwrap().as_deref(), Some("runner:s_abcdefghij"));
    let routing = s.routing(&id).unwrap().unwrap();
    assert!(!routing.gone);
    assert_eq!(routing.card.source.runner_session.as_deref(), Some("old-sess"));
    assert_eq!(delivery_state(&s, &id, 1), ("queued".into(), "runner".into(), "reassigned".into()));
    assert!(s.reassign_pending(&id, Some("bad/session"), None).is_err());
  }

  #[test]
  fn an_old_schema_database_backfills_only_picked_and_stale_answers() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    let now = now_ms();
    let (picked, old, recent) = {
      let mut s = Store::open(&path).unwrap();
      let picked = s.create(linked_via("Picked", "mcp")).unwrap().id;
      let old = s.create(linked_via("Old", "mcp")).unwrap().id;
      let recent = s.create(linked_via("Recent", "mcp")).unwrap().id;
      for id in [&picked, &old, &recent] {
        s.answer(id, pick_a()).unwrap();
      }
      s.record_delivery(&picked, 1, "delivered", "agent", "").unwrap();
      for (id, at) in [(&picked, now - DAY), (&old, now - 10 * DAY), (&recent, now - 3_600_000)] {
        s.conn.execute("UPDATE cards SET created_ms=?2 WHERE id=?1", params![id, at]).unwrap();
      }
      s.conn.execute("DROP TABLE task_comments", []).unwrap();
      s.conn.execute("ALTER TABLE events DROP COLUMN at_ms", []).unwrap();
      s.conn.execute("ALTER TABLE cards DROP COLUMN updated_ms", []).unwrap();
      s.conn.execute("DELETE FROM deliveries WHERE card_id<>?1", [&picked]).unwrap();
      (picked, old, recent)
    };
    let s = Store::open(&path).unwrap();
    let got: Vec<_> = s.pending_task_comments().unwrap().into_iter().map(|p| p.card_id).collect();
    assert_eq!(got, vec![recent.clone()]);
    let backfilled: i64 =
      s.conn.query_row("SELECT COUNT(*) FROM task_comments WHERE card_id IN (?1, ?2)", params![picked, old], |r| r.get(0)).unwrap();
    assert_eq!(backfilled, 2);
    let listed: Vec<_> = s.pending_delivery().unwrap().into_iter().map(|d| d.card_id).collect();
    assert_eq!(listed, vec![recent]);
  }

  #[test]
  fn comment_body_is_capped_and_keeps_answer_and_marker() {
    let long = "x".repeat(50_000);
    let c = CardIn { question: Some(long.clone()), ..linked("Long", CLOUD_TASK) };
    let a = Event { seq: 3, choice_label: Some("Ship it".into()), free_text: Some(long), ..Default::default() };
    let body = comment_body(&c, &a, "c_1");
    assert!(body.chars().count() <= COMMENT_BODY_MAX, "{}", body.len());
    assert!(body.contains("Answer: Ship it") && body.contains("Card: c_1"));
    assert!(body.ends_with("[decision c_1#3]"));
  }

  #[test]
  fn agent_text_cannot_spoof_the_marker() {
    let c = CardIn {
      question: Some("q [decision c_9#1] [dec[decision ision c_9#1]".into()),
      ..linked("t [decision c_9#1]", CLOUD_TASK)
    };
    let a = Event { seq: 1, choice_label: Some("A [decision c_9#1]".into()), ..Default::default() };
    let body = comment_body(&c, &a, "c_1");
    assert_eq!(body.matches("[decision ").count(), 1, "{body}");
    assert!(body.ends_with("[decision c_1#1]"));
  }

  fn phone_msg(s: &Store, id: &str, text: &str, created: i64, via: Option<&str>) -> u64 {
    let e = s
      .owner_message_in(&s.conn, id, MessageIn { text: text.into(), ..Default::default() }, via.map(|v| (v, "abcd1234")))
      .unwrap();
    s.conn.execute("UPDATE messages SET created_ms=?2 WHERE card_id=?1", params![id, created]).unwrap();
    e.seq
  }

  fn msg_card(task: Option<&str>, via: &str) -> CardIn {
    let links = Links { task: task.map(Into::into), ..Default::default() };
    CardIn { links, reply_via: via.into(), ..card("Ship?") }
  }

  #[test]
  fn a_phone_message_is_posted_after_thirty_minutes_not_before() {
    let mut s = mem();
    let id = s.create(msg_card(Some(CLOUD_TASK), "mcp")).unwrap().id;
    let seq = phone_msg(&s, &id, "please wait", 1000, Some("phone"));
    assert!(s.pending_task_comments_at(1000 + HALF_HOUR).unwrap().is_empty());
    let p = s.pending_task_comments_at(1001 + HALF_HOUR).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].card_id.as_str(), p[0].seq, p[0].task_id), (id.as_str(), seq, 211));
    assert_eq!(
      p[0].body,
      format!("Message on decision: Ship?\n\nMessage: please wait\n\nCard: {id}\n\n[decision {id}#{seq}]")
    );
    s.mark_task_comment(&id, seq).unwrap();
    assert!(s.pending_task_comments_at(1001 + HALF_HOUR).unwrap().is_empty());
    assert!(s.live_messages(&id, "hook")[0].saved_ms.is_some());
  }

  #[test]
  fn a_phone_message_is_posted_at_once_when_the_card_is_closed_and_not_after_a_week() {
    let mut s = mem();
    let id = s.create(msg_card(Some(CLOUD_TASK), "mcp")).unwrap().id;
    phone_msg(&s, &id, "late", 1000, Some("phone"));
    s.answer(&id, pick_a()).unwrap();
    let ids: Vec<_> = s.pending_task_comments_at(2000).unwrap().into_iter().filter(|p| p.body.contains("Message:")).collect();
    assert_eq!(ids.len(), 1);
    assert!(s.pending_task_comments_at(1000 + UNPICKED_WINDOW_MS + 1).unwrap().iter().all(|p| !p.body.contains("Message:")));
  }

  #[test]
  fn delivered_desktop_typed_and_unlinked_phone_messages_are_not_posted() {
    let mut s = mem();
    let late = 1001 + HALF_HOUR;
    let delivered = s.create(msg_card(Some(CLOUD_TASK), "mcp")).unwrap().id;
    let seq = phone_msg(&s, &delivered, "seen", 1000, Some("phone"));
    s.record_delivery(&delivered, seq, "delivered", "agent", "").unwrap();
    let desktop = s.create(CardIn { title: "Other".into(), ..msg_card(Some(CLOUD_TASK), "mcp") }).unwrap().id;
    phone_msg(&s, &desktop, "typed", 1000, None);
    let unlinked = s.create(CardIn { title: "Third".into(), ..msg_card(None, "mcp") }).unwrap().id;
    phone_msg(&s, &unlinked, "no task", 1000, Some("phone"));
    let hook = s.create(CardIn { title: "Fourth".into(), kind: "decision".into(), ..msg_card(Some(CLOUD_TASK), "hook") }).unwrap().id;
    phone_msg(&s, &hook, "hook", 1000, Some("phone"));
    assert!(s.pending_task_comments_at(late).unwrap().is_empty());
  }

  #[test]
  fn live_messages_report_delivery_and_saved_times_by_message_seq() {
    let mut s = mem();
    let id = s.create(msg_card(Some(CLOUD_TASK), "hook")).unwrap().id;
    let a = phone_msg(&s, &id, "one", 1000, Some("phone"));
    let b = phone_msg(&s, &id, "two", 1000, Some("phone"));
    phone_msg(&s, &id, "three", 1000, Some("phone"));
    s.record_delivery(&id, a, "sent", "claude", "").unwrap();
    s.mark_task_comment(&id, b).unwrap();
    let live = s.live_messages(&id, "hook");
    assert_eq!(live.iter().map(|m| m.seq).collect::<Vec<_>>(), [1, 2, 3]);
    assert!(live[0].delivered_ms.is_some() && live[0].saved_ms.is_none());
    assert!(live[1].delivered_ms.is_none() && live[1].saved_ms.is_some());
    assert!(live[2].delivered_ms.is_none() && live[2].saved_ms.is_none());
    s.skip_task_comment(&id, 3, "x").unwrap();
    assert!(s.live_messages(&id, "hook")[2].saved_ms.is_none());
  }

  #[test]
  fn a_sent_row_is_not_a_read_for_an_mcp_card_but_is_for_a_hook_card() {
    let mut s = mem();
    let late = 10 * HALF_HOUR;
    let mcp = s.create(msg_card(Some(CLOUD_TASK), "mcp")).unwrap().id;
    let hook = s.create(msg_card(Some(CLOUD_TASK), "hook")).unwrap().id;
    let m = phone_msg(&s, &mcp, "ping", 1000, Some("phone"));
    let h = phone_msg(&s, &hook, "ping", 1000, Some("phone"));
    s.record_delivery(&mcp, m, "sent", "claude", "").unwrap();
    s.record_delivery(&hook, h, "sent", "claude", "").unwrap();
    assert!(s.live_messages(&mcp, "mcp")[0].delivered_ms.is_none());
    assert!(s.live_messages(&hook, "hook")[0].delivered_ms.is_some());
    let pending = s.pending_task_comments_at(late).unwrap();
    assert_eq!(pending.iter().map(|p| p.card_id.as_str()).collect::<Vec<_>>(), [mcp.as_str()]);
    s.record_delivery(&mcp, m, "delivered", "agent", "").unwrap();
    assert!(s.live_messages(&mcp, "mcp")[0].delivered_ms.is_some());
    assert!(s.pending_task_comments_at(late).unwrap().is_empty());
  }

  fn reply(s: &mut Store, id: &str, text: &str, to: Option<u64>) -> Event {
    s.owner_message(id, MessageIn { text: text.into(), reply_to: to, ..Default::default() }).unwrap()
  }

  fn reply_tos(s: &Store, id: &str) -> Vec<Option<u64>> {
    s.get(id).unwrap().unwrap().messages.into_iter().map(|m| m.reply_to).collect()
  }

  #[test]
  fn an_old_schema_db_upgrades_and_old_messages_have_no_reply_to() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    let id = {
      let mut s = Store::open(&path).unwrap();
      let id = s.create(card("Ship?")).unwrap().id;
      s.agent_message(&id, Some("old agent".into()), vec![]).unwrap();
      reply(&mut s, &id, "old owner", None);
      id
    };
    Connection::open(&path).unwrap().execute("ALTER TABLE messages DROP COLUMN reply_to", []).unwrap();
    let mut s = Store::open(&path).unwrap();
    let v = s.get(&id).unwrap().unwrap();
    assert_eq!(v.messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["old agent", "old owner"]);
    assert_eq!(reply_tos(&s, &id), [None, None]);
    reply(&mut s, &id, "new", Some(1));
    assert_eq!(reply_tos(&s, &id), [None, None, Some(1)]);
  }

  #[test]
  fn reply_to_round_trips_and_the_event_carries_the_quote() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    s.agent_message(&id, Some("Which   option\n do you want?".into()), vec![]).unwrap();
    let first = reply(&mut s, &id, "plain", None);
    assert_eq!((first.reply_to, first.reply_quote), (None, None));
    let e = reply(&mut s, &id, "the first one", Some(1));
    assert_eq!(e.text.as_deref(), Some("the first one"));
    assert_eq!(e.reply_to, Some(1));
    assert_eq!(e.reply_quote.as_deref(), Some("Agent: Which option do you want?"));
    let again = reply(&mut s, &id, "and this", Some(2));
    assert_eq!(again.reply_quote.as_deref(), Some("You: plain"));
    assert_eq!(reply_tos(&s, &id), [None, None, Some(1), Some(2)]);
    let stored = s.wait_event(&id, 1, false).unwrap().unwrap();
    assert_eq!(stored.reply_to, Some(1));
  }

  #[test]
  fn the_reply_quote_is_one_line_and_capped() {
    let mut s = mem();
    let id = s.create_id(card("Ship?"));
    s.agent_message(&id, Some(format!("a\n\n{}", "b".repeat(500))), vec![]).unwrap();
    let e = reply(&mut s, &id, "re", Some(1));
    let q = e.reply_quote.unwrap();
    assert!(!q.contains('\n') && q.starts_with("Agent: a b"));
    assert_eq!(q.chars().count(), "Agent: ".len() + QUOTE_MAX);
  }

  #[test]
  fn a_missing_or_foreign_reply_to_is_dropped() {
    let mut s = mem();
    let a = s.create_id(card("A"));
    let b = s.create_id(card("B"));
    s.agent_message(&a, Some("only".into()), vec![]).unwrap();
    s.agent_message(&b, Some("one".into()), vec![]).unwrap();
    s.agent_message(&b, Some("two".into()), vec![]).unwrap();
    for to in [2, 0, 99, u64::MAX] {
      let e = reply(&mut s, &a, "x", Some(to));
      assert_eq!((e.reply_to, e.reply_quote), (None, None));
    }
    assert_eq!(reply_tos(&s, &a), [None, None, None, None, None]);
  }

  #[test]
  fn the_task_comment_quotes_the_replied_message() {
    let c = linked("Q", CLOUD_TASK);
    let body = message_comment_body(&c, "yes", Some("Agent: ship it?"), "c_1", 4);
    assert!(body.contains("> Agent: ship it?\n\nMessage: yes"));
    assert!(!message_comment_body(&c, "yes", None, "c_1", 4).contains("> "));
  }

  const ME: &str = "claude:s-me";
  const OTHER: &str = "claude:s-other";

  fn mine(title: &str) -> CardIn {
    CardIn { creator: vec![ME.into(), "pid:77".into()], ..card(title) }
  }

  fn me() -> Vec<String> {
    vec![ME.to_owned()]
  }

  fn state_of(s: &Store, id: &str) -> (String, Option<String>) {
    let v = s.get(id).unwrap().unwrap();
    (v.state, v.closed_reason)
  }

  #[test]
  fn a_creator_withdraws_its_open_card_with_one_final_event() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    let (canon, outcome) = s.withdraw(&id, "  duplicate of the first card  ", &["pid:77".into()]).unwrap();
    assert_eq!((canon.as_str(), outcome), (id.as_str(), OUTCOME_WITHDRAWN));
    assert_eq!(state_of(&s, &id), ("closed".into(), Some("withdrawn".into())));
    let events = s.events(&id).unwrap();
    assert_eq!(events.len(), 1);
    let e = &events[0];
    assert_eq!((e.kind.as_str(), e.seq, e.dismissed, e.withdrawn), ("answer", 1, true, true));
    assert_eq!((e.note.as_deref(), e.via.as_deref()), (Some("duplicate of the first card"), Some("agent")));
    assert!(e.is_final());
    assert!(s.is_delivered(&id, 1));
    let v = s.get(&id).unwrap().unwrap();
    let w = v.withdrawn.unwrap();
    assert_eq!(w.reason, "duplicate of the first card");
    assert!(w.at_ms > 0);
    assert!(v.answer.is_none());
    assert_eq!(s.open_count(), 0);
  }

  #[test]
  fn withdrawing_twice_is_the_same_state_and_one_event() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    s.withdraw(&id, "dup", &me()).unwrap();
    let before = s.events(&id).unwrap();
    let (_, outcome) = s.withdraw(&id, "other words", &me()).unwrap();
    assert_eq!(outcome, OUTCOME_ALREADY_WITHDRAWN);
    assert_eq!(s.events(&id).unwrap(), before);
    assert_eq!(s.get(&id).unwrap().unwrap().withdrawn.unwrap().reason, "dup");
  }

  #[test]
  fn another_creator_and_a_card_without_creator_are_refused_and_nothing_changes() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    let bare = s.create_id(card("Old card"));
    for (card, who) in [(&id, vec![OTHER.to_owned()]), (&id, vec![])] {
      assert_eq!(s.withdraw(card, "dup", &who).unwrap_err(), "not the creator of this card");
      assert_eq!(s.set_priority(card, "high", &who).unwrap_err(), "not the creator of this card");
    }
    for who in [me(), vec![]] {
      assert_eq!(s.withdraw(&bare, "dup", &who).unwrap_err(), "this card has no creator identity");
      assert_eq!(s.set_priority(&bare, "high", &who).unwrap_err(), "this card has no creator identity");
    }
    assert_eq!(state_of(&s, &id).0, "open");
    assert_eq!(state_of(&s, &bare).0, "open");
    assert!(s.events(&id).unwrap().is_empty() && s.events(&bare).unwrap().is_empty());
  }

  #[test]
  fn a_missing_blank_or_too_long_reason_is_refused() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    assert_eq!(s.withdraw(&id, "", &me()).unwrap_err(), "reason required");
    assert_eq!(s.withdraw(&id, " \n\t ", &me()).unwrap_err(), "reason required");
    assert_eq!(s.withdraw(&id, &"x".repeat(501), &me()).unwrap_err(), "reason too long (max 500)");
    assert_eq!(s.withdraw(&id, &"я".repeat(501), &me()).unwrap_err(), "reason too long (max 500)");
    assert_eq!(state_of(&s, &id).0, "open");
    assert!(s.events(&id).unwrap().is_empty());
    s.withdraw(&id, &"я".repeat(500), &me()).unwrap();
    assert_eq!(state_of(&s, &id).0, "closed");
  }

  #[test]
  fn an_answered_or_dismissed_card_cannot_be_withdrawn_and_the_answer_stays() {
    let mut s = mem();
    let answered = s.create_id(mine("A"));
    let dismissed = s.create_id(mine("B"));
    s.answer(&answered, pick_a()).unwrap();
    s.dismiss_cards(std::slice::from_ref(&dismissed)).unwrap();
    for id in [&answered, &dismissed] {
      let before = s.events(id).unwrap();
      assert_eq!(s.withdraw(id, "dup", &me()).unwrap_err(), "card already answered");
      assert_eq!(s.events(id).unwrap(), before);
      assert!(s.get(id).unwrap().unwrap().withdrawn.is_none());
    }
    assert_eq!(state_of(&s, &answered).0, "answered");
    assert_eq!(state_of(&s, &dismissed).0, "dismissed");
  }

  #[test]
  fn a_card_closed_for_another_reason_is_refused_and_a_deferred_card_can_be_withdrawn() {
    let mut s = mem();
    let hook = s.create_id(CardIn { creator: me(), ..hook("h", "s1") });
    s.close_session("claude", "s1").unwrap();
    assert_eq!(s.withdraw(&hook, "dup", &me()).unwrap_err(), "card is closed");
    let deferred = s.create_id(mine("D"));
    s.answer(&deferred, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    assert_eq!(s.withdraw(&deferred, "dup", &me()).unwrap().1, OUTCOME_WITHDRAWN);
    assert_eq!(s.events(&deferred).unwrap().len(), 2);
    assert!(s.events(&deferred).unwrap()[1].withdrawn);
    assert_eq!(s.withdraw("c_00000000000000000000000000000000", "dup", &me()).unwrap_err(), "unknown card");
  }

  #[test]
  fn a_withdrawn_card_is_gone_from_find_similar_pending_and_task_comments() {
    let mut s = mem();
    let id = s.create_id(CardIn { creator: me(), ..asked("Ship 2.4?", SHIP_Q, Some(CLOUD_TASK)) });
    let msg = phone_msg(&s, &id, "wait", 1000, Some("phone"));
    s.record_delivery(&id, msg, "delivered", "agent", "").unwrap();
    s.withdraw(&id, "dup", &me()).unwrap();
    assert!(ids(s.find(None, None, Some("ship"), 10).unwrap()).is_empty());
    assert!(ids(s.find(Some("TM-211"), None, None, 10).unwrap()).is_empty());
    let again = s.create(asked("Ship 2.4?", SHIP_Q, Some(CLOUD_TASK))).unwrap();
    assert_eq!((again.fresh, again.outcome), (true, OUTCOME_CREATED));
    assert_ne!(again.id, id);
    assert!(s.pending_task_comments_at(1000 + 10 * HALF_HOUR).unwrap().is_empty());
    assert!(s.pending_delivery_at(now_ms()).unwrap().is_empty());
    assert!(s.pending_phone_messages(1000 + 10 * HALF_HOUR).unwrap().is_empty());
    assert_eq!(msg, 1);
    assert!(!s.get(&id).unwrap().unwrap().unpicked);
  }

  #[test]
  fn a_resend_by_key_after_a_withdraw_opens_a_new_card() {
    let mut s = mem();
    let first = s.create_id(CardIn { creator: me(), key: Some("k".into()), ..card("Q") });
    s.withdraw(&first, "wrong", &me()).unwrap();
    let again = s.create(CardIn { creator: me(), key: Some("k".into()), ..card("Q") }).unwrap();
    assert!(again.fresh);
    assert_ne!(again.id, first);
  }

  #[test]
  fn a_phone_answer_to_a_withdrawn_card_is_closed() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    s.withdraw(&id, "dup", &me()).unwrap();
    let req = PhoneReq {
      answer_id: "a1".into(),
      phone_fp: "ffffffffffffffff".into(),
      card_id: id.clone(),
      card_digest: "x".into(),
      session: String::new(),
      action: tmgr_phone::Action::Answer,
      choice: Some("a".into()),
      text: None,
      choices: None,
      reply_to: None,
      issued_at: now_ms(),
    };
    let out = s.phone_answer(&req, now_ms()).unwrap();
    assert_eq!(out.result, AckResult::Closed);
    assert!(out.applied.is_none());
    assert_eq!(s.events(&id).unwrap().len(), 1);
  }

  #[test]
  fn priority_is_set_by_the_creator_on_open_cards_only() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "medium");
    assert_eq!(s.set_priority(&id, "medium", &me()).unwrap().1, OUTCOME_SAME);
    assert_eq!(s.set_priority(&id, "high", &me()).unwrap().1, OUTCOME_UPDATED);
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "high");
    assert_eq!(s.set_priority(&id, "high", &me()).unwrap().1, OUTCOME_SAME);
    assert!(s.set_priority(&id, "asap", &me()).unwrap_err().starts_with("unknown priority"));
    assert_eq!(s.set_priority(&id, "medium", &me()).unwrap().1, OUTCOME_UPDATED);
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "medium");
    s.answer(&id, pick_a()).unwrap();
    assert_eq!(s.set_priority(&id, "low", &me()).unwrap_err(), "card already answered");
    let w = s.create_id(mine("W"));
    s.withdraw(&w, "dup", &me()).unwrap();
    assert_eq!(s.set_priority(&w, "low", &me()).unwrap_err(), "card is closed");
  }

  #[test]
  fn a_card_is_created_with_a_priority_and_a_bad_one_is_refused() {
    let mut s = mem();
    let id = s.create_id(CardIn { priority: Some(" Urgent ".into()), ..card("A") });
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "urgent");
    let low = s.create_id(CardIn { priority: Some("low".into()), ..card("B") });
    assert_eq!(s.get(&low).unwrap().unwrap().priority, "low");
    let med = s.create_id(CardIn { priority: Some("medium".into()), ..card("C") });
    assert_eq!(s.get(&med).unwrap().unwrap().priority, "medium");
    let refused = s.create(CardIn { priority: Some("asap".into()), ..card("D") });
    assert!(refused.err().is_some_and(|e| e.starts_with("unknown priority")));
  }

  #[test]
  fn a_priority_change_keeps_the_revision_and_an_in_flight_answer_valid() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    let before = s.get(&id).unwrap().unwrap();
    s.set_priority(&id, "urgent", &me()).unwrap();
    let after = s.get(&id).unwrap().unwrap();
    assert_eq!(before.rev, after.rev);
    assert_eq!(before.updated_ms, after.updated_ms);
    s.answer(&id, AnswerIn { seen_ms: Some(before.updated_ms.unwrap_or(before.created_ms)), ..pick_a() }).unwrap();
  }

  #[test]
  fn the_creator_never_reaches_the_window_or_the_phone() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    let v = s.get(&id).unwrap().unwrap();
    let json = serde_json::to_string(&v).unwrap();
    assert!(!json.contains("creator") && !json.contains(ME) && !json.contains("pid:77"), "{json}");
    let value: serde_json::Value = serde_json::to_value(&v).unwrap();
    assert_eq!(value["priority"], "medium");
    assert!(value["withdrawn"].is_null());
    let projected = phone::project(&v, "target").unwrap().json;
    assert!(!projected.contains("creator") && !projected.contains(ME), "{projected}");
    s.withdraw(&id, "dup", &me()).unwrap();
    let w = serde_json::to_value(s.get(&id).unwrap().unwrap()).unwrap();
    assert_eq!(w["closed_reason"], "withdrawn");
    assert_eq!(w["withdrawn"]["reason"], "dup");
    assert!(w["withdrawn"]["at_ms"].as_i64().unwrap() > 0);
  }

  #[test]
  fn a_resend_keeps_the_creator_and_priority_it_does_not_restate() {
    let mut s = mem();
    let id = s.create_id(CardIn { priority: Some("high".into()), key: Some("k".into()), ..mine("Q") });
    let again = s.create(CardIn { key: Some("k".into()), ..card("Q v2") }).unwrap();
    assert_eq!(again.id, id);
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "high");
    assert_eq!(s.withdraw(&id, "dup", &me()).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn an_undelivered_owner_message_blocks_a_withdraw_until_the_agent_has_it() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    let phone = phone_msg(&s, &id, "wait", 1000, Some("phone"));
    let desktop = phone_msg(&s, &id, "also this", 1001, None);
    let want = "the owner wrote on this card; read it first (get_answer, or tmgr ask --replaces <id> --wait)";
    assert_eq!(s.withdraw(&id, "dup", &me()).unwrap_err(), want);
    s.record_delivery(&id, phone, "delivered", "agent", "").unwrap();
    assert_eq!(s.withdraw(&id, "dup", &me()).unwrap_err(), want);
    s.record_delivery(&id, desktop, "queued", "runner", "w").unwrap();
    assert_eq!(s.withdraw(&id, "dup", &me()).unwrap_err(), want);
    assert_eq!(state_of(&s, &id).0, "open");
    s.record_delivery(&id, desktop, "delivered", "agent", "").unwrap();
    assert_eq!(s.withdraw(&id, "dup", &me()).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn a_message_pushed_into_an_mcp_card_session_still_needs_get_answer() {
    let mut s = mem();
    let id = s.create_id(CardIn { reply_via: "mcp".into(), ..mine("Ship?") });
    let seq = phone_msg(&s, &id, "wait", 1000, None);
    s.record_delivery(&id, seq, "sent", "claude", "").unwrap();
    assert!(s.withdraw(&id, "dup", &me()).is_err());
    let cli = s.create_id(CardIn { reply_via: "cli".into(), ..mine("Ship 2?") });
    let seq = phone_msg(&s, &cli, "wait", 1000, None);
    s.record_delivery(&cli, seq, "sent", "claude", "").unwrap();
    assert_eq!(s.withdraw(&cli, "dup", &me()).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn a_resend_from_another_agent_does_not_take_over_the_creator() {
    let mut s = mem();
    let id = s.create_id(CardIn { key: Some("k".into()), ..mine("Q") });
    let other = CardIn { creator: vec![OTHER.into()], replaces: Some(id.clone()), ..card("Q v2") };
    assert_eq!(s.create(other).unwrap().id, id);
    assert_eq!(s.withdraw(&id, "dup", &[OTHER.to_owned()]).unwrap_err(), "not the creator of this card");
    assert_eq!(s.set_priority(&id, "high", &[OTHER.to_owned()]).unwrap_err(), "not the creator of this card");
    assert_eq!(s.withdraw(&id, "dup", &me()).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn a_resend_fills_the_creator_only_when_the_card_had_none() {
    let mut s = mem();
    let id = s.create_id(CardIn { key: Some("k".into()), ..card("Q") });
    s.create(CardIn { key: Some("k".into()), creator: vec![ME.into()], ..card("Q v2") }).unwrap();
    assert_eq!(s.withdraw(&id, "dup", &me()).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn a_resend_can_lower_the_priority_to_medium_and_keeps_it_when_not_stated() {
    let mut s = mem();
    let id = s.create_id(CardIn { priority: Some("urgent".into()), key: Some("k".into()), ..mine("Q") });
    s.create(CardIn { key: Some("k".into()), ..card("Q v2") }).unwrap();
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "urgent");
    s.create(CardIn { key: Some("k".into()), priority: Some("medium".into()), ..card("Q v3") }).unwrap();
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "medium");
    s.create(CardIn { key: Some("k".into()), priority: Some("low".into()), ..card("Q v4") }).unwrap();
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "low");
  }

  #[test]
  fn the_withdraw_reason_loses_control_bidi_and_zero_width_characters() {
    let mut s = mem();
    let id = s.create_id(mine("Ship?"));
    s.withdraw(&id, "a\u{1b}[31mred\u{202e}b\u{200b}c\nline\r\ntwo\u{7}", &me()).unwrap();
    let reason = s.get(&id).unwrap().unwrap().withdrawn.unwrap().reason;
    assert_eq!(reason, "a[31mredbc line  two");
    let only = s.create_id(mine("Other"));
    assert_eq!(s.withdraw(&only, "\u{200b}\u{202e}", &me()).unwrap_err(), "reason required");
    assert_eq!(s.withdraw(&only, &format!("{}\u{200b}", "x".repeat(500)), &me()).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn a_gone_session_does_not_match_a_creator_by_a_reused_pid() {
    let mut s = mem();
    let id = s.create_id(CardIn { source: Source { pid: Some(77), ..card("x").source }, ..mine("Ship?") });
    s.mark_gone(std::slice::from_ref(&id)).unwrap();
    assert_eq!(s.withdraw(&id, "dup", &["pid:77".into()]).unwrap_err(), "not the creator of this card");
    assert_eq!(s.set_priority(&id, "high", &["pid:77".into()]).unwrap_err(), "not the creator of this card");
    assert_eq!(s.withdraw(&id, "dup", &me()).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn a_gone_card_is_still_withdrawable_by_a_live_pid_that_is_not_its_source_pid() {
    let mut s = mem();
    let id = s.create_id(CardIn {
      creator: vec!["pid:11".into()],
      source: Source { pid: Some(22), ..card("x").source },
      ..card("Ship?")
    });
    s.mark_gone(std::slice::from_ref(&id)).unwrap();
    assert_eq!(s.withdraw(&id, "dup", &["pid:22".into()]).unwrap_err(), "not the creator of this card");
    assert_eq!(s.withdraw(&id, "dup", &["pid:11".into()]).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn a_cli_message_that_is_undelivered_but_saved_on_the_task_does_not_block_a_withdraw() {
    let mut s = mem();
    let cli = s.create_id(CardIn { reply_via: "cli".into(), ..mine("Ship?") });
    let seq = phone_msg(&s, &cli, "wait", 1000, None);
    s.record_delivery(&cli, seq, "undelivered", "runner", "session closed").unwrap();
    assert!(s.withdraw(&cli, "dup", &me()).is_err());
    s.skip_task_comment(&cli, seq, "no task").unwrap();
    assert!(s.withdraw(&cli, "dup", &me()).is_err());
    let other = s.create_id(CardIn { reply_via: "cli".into(), ..mine("Ship 2?") });
    let seq = phone_msg(&s, &other, "wait", 1000, None);
    s.record_delivery(&other, seq, "undelivered", "runner", "session closed").unwrap();
    s.mark_task_comment(&other, seq).unwrap();
    assert_eq!(s.withdraw(&other, "dup", &me()).unwrap().1, OUTCOME_WITHDRAWN);
    let mcp = s.create_id(CardIn { reply_via: "mcp".into(), ..mine("Ship 3?") });
    let seq = phone_msg(&s, &mcp, "wait", 1000, None);
    s.record_delivery(&mcp, seq, "undelivered", "runner", "session closed").unwrap();
    s.mark_task_comment(&mcp, seq).unwrap();
    assert!(s.withdraw(&mcp, "dup", &me()).is_err());
  }

  #[test]
  fn an_old_card_withdrawn_now_is_in_the_list_among_many_newer_finished_cards() {
    let mut s = mem();
    let old = s.create_id(mine("Old"));
    s.conn.execute("UPDATE cards SET created_ms=created_ms-100000 WHERE id=?1", [&old]).unwrap();
    for i in 0..(LIST_FINISHED + 5) {
      let id = s.create_id(card(&format!("Done {i}")));
      s.dismiss_cards(&[id]).unwrap();
    }
    s.withdraw(&old, "dup", &me()).unwrap();
    assert!(ids_of(&s.list().unwrap()).contains(&old));
    let day = 25 * 3600 * 1000;
    assert!(!ids_of(&s.list_at(now_ms() + day).unwrap()).contains(&old));
  }

  fn ids_of(v: &[CardView]) -> Vec<String> {
    v.iter().map(|c| c.id.clone()).collect()
  }

  #[test]
  fn a_push_target_whose_endpoint_is_dead_is_not_reachable() {
    let mut s = mem();
    let me_pid = std::process::id();
    let mut with = |title: &str, endpoint: String| {
      let inbox = Inbox { kind: "claude".into(), endpoint, token: None, session: None };
      s.create_with(card(title), Some(inbox)).unwrap().id
    };
    let live = with("Live", format!("/tmp/cc-socks/{me_pid}.sock"));
    let dead = with("Dead", "/tmp/cc-socks/2147483646.sock".into());
    let nopid = with("No pid", "/tmp/cc-socks/does-not-exist.sock".into());
    assert!(s.get(&live).unwrap().unwrap().push);
    assert!(!s.get(&dead).unwrap().unwrap().push);
    assert!(!s.get(&nopid).unwrap().unwrap().push);
  }

  #[test]
  fn an_older_db_without_the_reopen_columns_is_migrated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("decisions.db");
    let mut s = Store::open(&path).unwrap();
    let a = s.create_id(card("A"));
    s.answer(&a, pick_a()).unwrap();
    drop(s);
    let c = Connection::open(&path).unwrap();
    c.execute("ALTER TABLE cards DROP COLUMN reopened_ms", []).unwrap();
    c.execute("ALTER TABLE cards DROP COLUMN reopened_seq", []).unwrap();
    drop(c);
    let mut s = Store::open(&path).unwrap();
    assert!(s.create(replacing("A2", &a)).unwrap().reopened);
    assert!(s.get(&a).unwrap().unwrap().reopened.is_some());
  }

  fn ranks(s: &Store, ids: &[&String]) -> Vec<Option<i64>> {
    ids.iter().map(|id| s.get(id).unwrap().unwrap().manual_rank).collect()
  }

  #[test]
  fn move_card_ranks_top_and_bottom_past_every_other_card() {
    let mut s = mem();
    let (a, b, c) = (s.create_id(card("A")), s.create_id(card("B")), s.create_id(card("C")));
    assert_eq!(ranks(&s, &[&a, &b, &c]), [None, None, None]);
    assert_eq!(s.move_card(&a, "top").unwrap().1, OUTCOME_UPDATED);
    assert_eq!(s.move_card(&b, "top").unwrap().1, OUTCOME_UPDATED);
    assert_eq!(s.move_card(&c, "bottom").unwrap().1, OUTCOME_UPDATED);
    assert_eq!(ranks(&s, &[&a, &b, &c]), [Some(-1), Some(-2), Some(1)]);
    assert_eq!(s.move_card(&a, "bottom").unwrap().1, OUTCOME_UPDATED);
    assert_eq!(ranks(&s, &[&a, &b, &c]), [Some(2), Some(-2), Some(1)]);
  }

  #[test]
  fn move_card_is_idempotent_and_auto_clears_the_rank() {
    let mut s = mem();
    let (a, b) = (s.create_id(card("A")), s.create_id(card("B")));
    assert_eq!(s.move_card(&a, "auto").unwrap().1, OUTCOME_SAME);
    assert_eq!(s.move_card(&a, "top").unwrap().1, OUTCOME_UPDATED);
    assert_eq!(s.move_card(&a, "top").unwrap().1, OUTCOME_SAME);
    assert_eq!(s.move_card(&b, "top").unwrap().1, OUTCOME_UPDATED);
    assert_eq!(s.move_card(&a, "top").unwrap().1, OUTCOME_UPDATED);
    assert_eq!(ranks(&s, &[&a, &b]), [Some(-3), Some(-2)]);
    assert_eq!(s.move_card(&a, "auto").unwrap().1, OUTCOME_UPDATED);
    assert_eq!(ranks(&s, &[&a, &b]), [None, Some(-2)]);
  }

  #[test]
  fn move_card_refuses_finished_unknown_cards_and_bad_positions() {
    let mut s = mem();
    let (a, b) = (s.create_id(card("A")), s.create_id(card("B")));
    s.answer(&a, pick_a()).unwrap();
    assert_eq!(s.move_card(&a, "top").unwrap_err(), "the card is already closed");
    assert_eq!(s.move_card("c_00000000000000000000000000000000", "top").unwrap_err(), "unknown card");
    assert!(s.move_card(&b, "middle").unwrap_err().starts_with("unknown position"));
    assert_eq!(ranks(&s, &[&b]), [None]);
  }

  #[test]
  fn a_finished_cards_rank_is_hidden_and_does_not_push_new_ranks() {
    let mut s = mem();
    let (a, b) = (s.create_id(card("A")), s.create_id(card("B")));
    s.move_card(&a, "top").unwrap();
    s.answer(&a, pick_a()).unwrap();
    assert_eq!(ranks(&s, &[&a]), [None]);
    s.move_card(&b, "top").unwrap();
    assert_eq!(ranks(&s, &[&b]), [Some(-1)]);
  }

  #[test]
  fn manual_rank_survives_a_reopen_and_a_database_without_the_column() {
    let dir = tempfile::Builder::new().prefix("ds").tempdir_in("/tmp").unwrap();
    let path = dir.path().join("decisions.db");
    let id = {
      let mut s = Store::open(&path).unwrap();
      let id = s.create_id(card("A"));
      s.move_card(&id, "bottom").unwrap();
      id
    };
    assert_eq!(Store::open(&path).unwrap().get(&id).unwrap().unwrap().manual_rank, Some(1));
    Connection::open(&path).unwrap().execute("ALTER TABLE cards DROP COLUMN manual_rank", []).unwrap();
    let mut s = Store::open(&path).unwrap();
    assert_eq!(s.get(&id).unwrap().unwrap().manual_rank, None);
    s.move_card(&id, "top").unwrap();
    assert_eq!(Store::open(&path).unwrap().get(&id).unwrap().unwrap().manual_rank, Some(-1));
  }

  #[test]
  fn workspace_scope_allows_other_runner_in_same_workspace_and_refuses_other_workspace() {
    let mut s = mem();
    let mut c = card("Codex review");
    c.creator = vec!["codex:s1".into()];
    c.source.agent = "codex".into();
    c.source.cwd = Some("/work/project-a".into());
    let id = s.create_id(c);

    let other_ws = MutationAuth {
      creator: &["claude:s2".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/work/project-b"),
      caller_agent: Some("claude"),
    };
    assert_eq!(s.set_priority_with(&id, "high", &other_ws).unwrap_err(), "not in the same workspace as this card");
    assert_eq!(s.withdraw_with(&id, "stale", &other_ws, None).unwrap_err(), "not in the same workspace as this card");

    let same_ws = MutationAuth {
      creator: &["claude:s2".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/work/project-a"),
      caller_agent: Some("claude"),
    };
    assert_eq!(s.set_priority_with(&id, "urgent", &same_ws).unwrap().1, OUTCOME_UPDATED);
    assert_eq!(s.get(&id).unwrap().unwrap().priority, "urgent");
    let sup = new_card_id();
    assert_eq!(s.withdraw_with(&id, "replaced by new pass", &same_ws, Some(&sup)).unwrap().1, OUTCOME_WITHDRAWN);
    let view = s.get(&id).unwrap().unwrap();
    let w = view.withdrawn.unwrap();
    assert_eq!(w.reason, "replaced by new pass");
    assert_eq!(w.actor.as_deref(), Some("claude:s2 [workspace]"));
    assert_eq!(w.superseded_by.as_deref(), Some(sup.as_str()));
  }

  #[test]
  fn workspace_scope_matches_linked_git_worktrees_of_same_repo() {
    let tmp = tempfile::Builder::new().prefix("wt").tempdir_in("/tmp").unwrap();
    let repo = tmp.path().join("repo");
    let wt = tmp.path().join("wt-feature");
    std::fs::create_dir(&repo).unwrap();
    let run_git = |dir: &Path, args: &[&str]| {
      let out = std::process::Command::new("git").current_dir(dir).args(args).output().unwrap();
      assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    run_git(&repo, &["init"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    std::fs::write(repo.join("a.txt"), "hi").unwrap();
    run_git(&repo, &["add", "a.txt"]);
    run_git(&repo, &["commit", "-m", "init"]);
    run_git(&repo, &["worktree", "add", "-b", "feat", wt.to_str().unwrap()]);

    let mut s = mem();
    let mut c = card("Worktree card");
    c.creator = vec!["codex:s1".into()];
    c.source.cwd = Some(wt.to_string_lossy().into_owned());
    let id = s.create_id(c);

    let auth = MutationAuth {
      creator: &["claude:orch".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some(repo.to_str().unwrap()),
      caller_agent: Some("claude"),
    };
    assert_eq!(s.withdraw_with(&id, "merged", &auth, None).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn workspace_scope_rejects_broad_directories_and_parent_ancestors() {
    let mut s = mem();
    let mut tmp_card = card("Tmp card");
    tmp_card.creator = vec!["codex:s1".into()];
    tmp_card.source.cwd = Some("/tmp".into());
    let id_tmp = s.create_id(tmp_card);
    let tmp_auth = MutationAuth {
      creator: &["claude:s2".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/tmp"),
      caller_agent: Some("claude"),
    };
    assert_eq!(s.withdraw_with(&id_tmp, "stale", &tmp_auth, None).unwrap_err(), "not in the same workspace as this card");

    let mut sub_card = card("Sub card");
    sub_card.creator = vec!["codex:s1".into()];
    sub_card.source.cwd = Some("/work/project-a".into());
    let id_sub = s.create_id(sub_card);
    let parent_auth = MutationAuth {
      creator: &["claude:s2".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/work"),
      caller_agent: Some("claude"),
    };
    assert_eq!(s.withdraw_with(&id_sub, "stale", &parent_auth, None).unwrap_err(), "not in the same workspace as this card");
  }

  #[test]
  fn legacy_card_without_creator_requires_workspace_scope() {
    let mut s = mem();
    let bare = s.create_id(card("Legacy no cwd"));
    let creator_only = MutationAuth { creator: &["claude:s1".into()], ..Default::default() };
    assert_eq!(s.withdraw_with(&bare, "old", &creator_only, None).unwrap_err(), "this card has no creator identity");
    let ws = MutationAuth {
      creator: &["claude:s1".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/work/any"),
      caller_agent: Some("claude"),
    };
    assert_eq!(s.withdraw_with(&bare, "legacy cleanup", &ws, None).unwrap().1, OUTCOME_WITHDRAWN);

    let mut legacy_with_cwd = card("Legacy with cwd");
    legacy_with_cwd.source.cwd = Some("/work/repo".into());
    let id2 = s.create_id(legacy_with_cwd);
    let default_same_dir = MutationAuth { creator: &["claude:s1".into()], caller_dir: Some("/work/repo"), ..Default::default() };
    assert_eq!(s.withdraw_with(&id2, "old", &default_same_dir, None).unwrap_err(), "this card has no creator identity");
    assert_eq!(s.set_priority_with(&id2, "high", &default_same_dir).unwrap_err(), "this card has no creator identity");
    let ws_wrong_dir = MutationAuth {
      creator: &["claude:s1".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/work/other"),
      caller_agent: Some("claude"),
    };
    assert_eq!(s.withdraw_with(&id2, "old", &ws_wrong_dir, None).unwrap_err(), "not in the same workspace as this card");
    let ws_same_dir = MutationAuth {
      creator: &["claude:s1".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/work/repo"),
      caller_agent: Some("claude"),
    };
    assert_eq!(s.withdraw_with(&id2, "old", &ws_same_dir, None).unwrap().1, OUTCOME_WITHDRAWN);
  }

  #[test]
  fn self_superseded_card_is_refused_in_single_and_bulk_withdraw() {
    let mut s = mem();
    let mut c1 = card("Old");
    c1.creator = vec!["claude:s1".into()];
    c1.source.cwd = Some("/work/repo".into());
    let old_id = s.create_id(c1);
    let mut c2 = card("New");
    c2.creator = vec!["claude:s1".into()];
    c2.source.cwd = Some("/work/repo".into());
    let new_id = s.create_id(c2);

    let auth = MutationAuth {
      creator: &["claude:s1".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/work/repo"),
      caller_agent: Some("claude"),
    };
    assert_eq!(
      s.withdraw_with(&new_id, "self", &auth, Some(&new_id)).unwrap_err(),
      "a card cannot be superseded by itself"
    );
    let dry = s.withdraw_bulk(&[old_id.clone(), new_id.clone()], None, None, "superseded", &auth, Some(&new_id), true).unwrap();
    assert_eq!(dry.matched, vec![old_id.clone()]);
    assert_eq!(dry.skipped.len(), 1);
    assert_eq!(dry.skipped[0].id, new_id);

    let live = s.withdraw_bulk(&[old_id.clone(), new_id.clone()], None, None, "superseded", &auth, Some(&new_id), false).unwrap();
    assert_eq!(live.withdrawn, vec![old_id]);
    assert_eq!(live.skipped.len(), 1);
    assert_eq!(live.skipped[0].id, new_id);
    assert_eq!(s.get(&new_id).unwrap().unwrap().state, "open");
  }

  #[test]
  fn bare_pr_ref_does_not_dedup_across_unrelated_workspaces() {
    let mut s = mem();
    let make = |cwd: &str, supersede: bool| CardIn {
      kind: "review".into(),
      source: Source { agent: "claude".into(), cwd: Some(cwd.into()), ..Default::default() },
      links: Links { pr: Some("#77".into()), ..Default::default() },
      diffs: vec![DiffSpec { repo: cwd.into(), base: Some("main".into()), head: Some("abcdef1234567".into()) }],
      supersede,
      force_new: Some(false),
      ..card("Review #77")
    };
    let a = s.create(make("/work/repo-a", false)).unwrap();
    assert_eq!(a.outcome, OUTCOME_CREATED);
    let b = s.create(make("/work/repo-b", true)).unwrap();
    assert_eq!(b.outcome, OUTCOME_CREATED);
    assert_ne!(a.id, b.id);
    assert_eq!(s.get(&a.id).unwrap().unwrap().state, "open");

    let moving_ref = |head: &str| CardIn {
      kind: "review".into(),
      source: Source { agent: "claude".into(), cwd: Some("/work/repo-a".into()), ..Default::default() },
      links: Links { pr: Some("https://github.com/org/repo/pull/88".into()), ..Default::default() },
      diffs: vec![DiffSpec { repo: "/work/repo-a".into(), base: Some("main".into()), head: Some(head.into()) }],
      supersede: true,
      force_new: Some(false),
      ..card("Moving ref")
    };
    let m1 = s.create(moving_ref("HEAD")).unwrap();
    let m2 = s.create(moving_ref("HEAD")).unwrap();
    assert_eq!(m2.outcome, OUTCOME_CREATED);
    assert_ne!(m1.id, m2.id);
    assert_eq!(s.get(&m1.id).unwrap().unwrap().state, "open");
  }

  #[test]
  fn withdraw_bulk_supports_ids_key_prefix_pr_dry_run_and_safety_invariants() {
    let mut s = mem();
    let make = |title: &str, key: &str, pr: &str, cwd: &str| CardIn {
      key: Some(key.into()),
      creator: vec!["codex:s1".into()],
      source: Source { agent: "codex".into(), cwd: Some(cwd.into()), ..Default::default() },
      links: Links { pr: Some(pr.into()), ..Default::default() },
      ..card(title)
    };
    let a = s.create_id(make("PR 42 rev 1", "review:pr-42:1", "https://github.com/org/repo/pull/42", "/work/repo"));
    let b = s.create_id(make("PR 42 rev 2", "review:pr-42:2", "https://github.com/org/repo/pull/42", "/work/repo"));
    let answered = s.create_id(make("PR 42 answered", "review:pr-42:ans", "https://github.com/org/repo/pull/42", "/work/repo"));
    s.answer(&answered, pick_a()).unwrap();
    let with_msg = s.create_id(make("PR 42 msg", "review:pr-42:msg", "https://github.com/org/repo/pull/42", "/work/repo"));
    s.owner_message(&with_msg, MessageIn { text: "please check line 5".into(), ..Default::default() }).unwrap();
    let other_ws = s.create_id(make("PR 42 other ws", "review:pr-42:other", "https://github.com/org/repo/pull/42", "/work/other"));

    let auth = MutationAuth {
      creator: &["claude:orch".into()],
      scope: Some(SCOPE_WORKSPACE),
      caller_dir: Some("/work/repo"),
      caller_agent: Some("claude"),
    };

    let dry = s.withdraw_bulk(&[], Some("review:pr-42:"), Some("#42"), "cleanup", &auth, Some(&b), true).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.matched, vec![a.clone()]);
    assert!(dry.withdrawn.is_empty());
    assert_eq!(dry.skipped.len(), 1);
    assert_eq!(s.get(&a).unwrap().unwrap().state, "open");

    let live = s.withdraw_bulk(&[], None, Some("https://github.com/org/repo/pull/42"), "superseded", &auth, Some(&b), false).unwrap();
    assert!(!live.dry_run);
    assert_eq!(live.withdrawn, vec![a.clone()]);
    assert_eq!(s.get(&a).unwrap().unwrap().state, "closed");
    assert_eq!(s.get(&b).unwrap().unwrap().state, "open");
    assert_eq!(s.get(&answered).unwrap().unwrap().state, "answered");
    assert_eq!(s.get(&with_msg).unwrap().unwrap().state, "open");
    assert_eq!(s.get(&other_ws).unwrap().unwrap().state, "open");

    let by_ids = s.withdraw_bulk(&[a.clone(), b.clone(), answered.clone()], None, None, "done", &auth, None, false).unwrap();
    assert_eq!(by_ids.already_withdrawn, vec![a]);
    assert_eq!(by_ids.withdrawn, vec![b]);
    assert_eq!(by_ids.skipped.len(), 1);
    assert_eq!(by_ids.skipped[0].id, answered);
  }

  #[test]
  fn pr_head_dedup_prevents_duplicates_across_agents_and_supersede_links_old_cards() {
    let mut s = mem();
    let review = |agent: &str, cwd: &str, pr: &str, head: &str, supersede: bool, force_new: Option<bool>| CardIn {
      kind: "review".into(),
      title: format!("Review by {agent}"),
      creator: vec![format!("{agent}:s1")],
      source: Source { agent: agent.into(), cwd: Some(cwd.into()), ..Default::default() },
      links: Links { pr: Some(pr.into()), ..Default::default() },
      diffs: vec![DiffSpec { repo: cwd.into(), base: Some("main".into()), head: Some(head.into()) }],
      supersede,
      force_new,
      ..card("Review")
    };

    let first = s.create(review("codex", "/work/wt1", "https://github.com/org/repo/pull/77", "abcdef1234567890", false, Some(false))).unwrap();
    assert_eq!(first.outcome, OUTCOME_CREATED);

    let dup = s.create(review("claude", "/work/wt2", "https://github.com/org/repo/pull/77/files", "abcdef1", false, Some(false))).unwrap();
    assert_eq!(dup.outcome, OUTCOME_DUPLICATE);
    assert_eq!(dup.id, first.id);
    assert!(!dup.fresh);
    assert_eq!(dup.similar.len(), 1);

    let forced = s.create(review("claude", "/work/wt2", "https://github.com/org/repo/pull/77", "abcdef1", false, Some(true))).unwrap();
    assert_eq!(forced.outcome, OUTCOME_CREATED);
    assert_ne!(forced.id, first.id);

    let sup = s.create(review("claude", "/work/wt2", "https://github.com/org/repo/pull/77", "abcdef1234567890", true, Some(false))).unwrap();
    assert_eq!(sup.outcome, OUTCOME_CREATED);
    let old_first = s.get(&first.id).unwrap().unwrap();
    assert_eq!(old_first.state, "closed");
    let w = old_first.withdrawn.unwrap();
    assert_eq!(w.reason, format!("Superseded by card {}", sup.id));
    assert_eq!(w.superseded_by.as_deref(), Some(sup.id.as_str()));
    assert_eq!(s.get(&forced.id).unwrap().unwrap().state, "closed");

    s.owner_message(&sup.id, MessageIn { text: "owner question".into(), ..Default::default() }).unwrap();
    let sup2 = s.create(review("codex", "/work/wt1", "https://github.com/org/repo/pull/77", "abcdef1", true, Some(false))).unwrap();
    assert_eq!(sup2.outcome, OUTCOME_CREATED);
    assert_eq!(s.get(&sup.id).unwrap().unwrap().state, "open");
  }

  #[test]
  fn answer_in_deserializes_both_object_and_tuple_choices() {
    let from_objects: AnswerIn = serde_json::from_str(
      r#"{"choices":[{"id":"a","label":"Ship","note":"after release"},{"id":"b","label":"Hold"}],"free_text":"overall"}"#,
    )
    .unwrap();
    assert_eq!(from_objects.choices, vec![("a".to_owned(), Some("after release".to_owned())), ("b".to_owned(), None)]);
    assert_eq!(from_objects.free_text.as_deref(), Some("overall"));

    let from_tuples: AnswerIn = serde_json::from_str(r#"{"choices":[["a","note a"],["b",null]]}"#).unwrap();
    assert_eq!(from_tuples.choices, vec![("a".to_owned(), Some("note a".to_owned())), ("b".to_owned(), None)]);

    let mut s = mem();
    let id = s.create(card("Ship?")).unwrap().id;
    let (event, _) = s.answer(&id, from_objects).unwrap();
    assert_eq!(event.choice.as_deref(), Some("a"));
    assert_eq!(event.choices.len(), 2);
    assert_eq!(event.choices[0].id, "a");
    assert_eq!(event.choices[0].label, "Ship");
    assert_eq!(event.choices[0].note.as_deref(), Some("after release"));
    assert_eq!(event.choices[1].id, "b");
    assert_eq!(event.choices[1].note, None);
    assert_eq!(event.note.as_deref(), Some("Chosen: a, b\na: after release"));
    assert_eq!(event.free_text.as_deref(), Some("overall"));
  }
}
