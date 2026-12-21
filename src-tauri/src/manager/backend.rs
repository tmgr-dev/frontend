//! The seam between the Manager window and its data source.
//! STUB: `StubBackend` is the only implementation until the runner IPC client (track A, chat.v1) is wired in.
//! The wire types mirror crates/tmgr-ipc/src/chat.rs on branch feat/tm-1018-manager.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
  Manager,
  Session,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomRef {
  pub kind: RoomKind,
  pub machine: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub session: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Author {
  pub kind: String,
  pub id: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub machine: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub agent: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Attachment {
  pub name: String,
  pub mime: String,
  pub size: u64,
  pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpawnCardWire {
  pub summary: String,
  pub request: String,
  pub nonce: String,
  pub exp_ms: u64,
  pub target_id: String,
  pub target_fp: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub proposed_by: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub prompt: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DecisionRef {
  pub card_id: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub spawn: Option<SpawnCardWire>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub permit: Option<tmgr_ipc::chat::PermitCardMsg>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub closed: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub poster: Option<String>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub live: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MentionRef {
  pub id: String,
  pub target: RoomRef,
  pub target_title: String,
  pub state: String,
  pub hop: u8,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MentionReq {
  pub target: RoomRef,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub confirmed_risky: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MentionTarget {
  pub ok: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub risky: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessage {
  pub v: u32,
  pub id: String,
  pub room: RoomRef,
  pub author: Author,
  pub ts_ms: u64,
  pub kind: String,
  pub body_md: String,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub attachments: Vec<Attachment>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reply_to: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub decision: Option<DecisionRef>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub user_turn: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub mention: Option<MentionRef>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub poll: Option<tmgr_ipc::chat::PollMsg>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub secret_drop: Option<SecretDropWire>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub artifact: Option<tmgr_ipc::artifacts::ArtifactCard>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub dialog_ref: Option<tmgr_ipc::chat::DialogRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SecretDropWire {
  pub v: u32,
  pub content_kind: String,
  pub expires_at_ms: u64,
  pub cap_sha256: String,
}

impl ChatMessage {
  pub fn sanitize_user_turn(mut self) -> Self {
    if self.user_turn && (self.author.kind != "session" || self.room.kind != RoomKind::Session) {
      self.user_turn = false;
    }
    self
  }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomInfo {
  pub room: RoomRef,
  pub title: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub agent: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub state: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub context_pct: Option<u8>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub context_tokens: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub model: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub effort: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub effort_options: Option<Vec<String>>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub last: Option<ChatMessage>,
  #[serde(default = "yes")]
  pub local: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub unrestricted: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub mention: Option<MentionTarget>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub terminal_draft: Option<tmgr_ipc::chat::TerminalDraft>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub questions: Vec<tmgr_ipc::chat::OpenQuestion>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub artifact_count: Option<u32>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub active_dialog: Option<tmgr_ipc::chat::InteractiveDialog>,
  #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_capture_blocked")]
  pub capture_blocked: Option<tmgr_ipc::chat::CaptureBlocked>,
  #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_limit_hit")]
  pub limit_hit: Option<tmgr_ipc::api::LimitHit>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub switch_bypass: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub no_sandbox: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub bypass: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub manager_running: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_handoff_from")]
  pub handoff_from: Option<String>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub switch_available: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_stop: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_dismiss_questions: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_resolve_dialog: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_rename: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_interrupt: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_resume: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_restart: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_fork: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_close: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_pty: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub cwd: Option<String>,
}

impl RoomInfo {
  pub fn set_lifecycle_flags(&mut self, allowed: bool) {
    let session = allowed && self.room.kind == RoomKind::Session;
    let exited = self.state.as_deref() == Some("exited");
    self.can_resume = session && exited;
    self.can_close = session && exited;
    self.can_restart = session && !exited;
    self.can_fork = session && self.agent.as_deref().is_some_and(|a| matches!(a, "claude-code" | "codex"));
  }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleOp {
  Resume,
  Restart,
  Fork,
}

fn yes() -> bool {
  true
}

pub(crate) fn lenient_capture_blocked<'de, D>(d: D) -> Result<Option<tmgr_ipc::chat::CaptureBlocked>, D::Error>
where
  D: serde::Deserializer<'de>,
{
  Ok(Option::<serde_json::Value>::deserialize(d)?.and_then(|v| serde_json::from_value(v).ok()))
}

pub(crate) fn lenient_limit_hit<'de, D>(d: D) -> Result<Option<tmgr_ipc::api::LimitHit>, D::Error>
where
  D: serde::Deserializer<'de>,
{
  Ok(Option::<serde_json::Value>::deserialize(d)?.and_then(|v| serde_json::from_value::<tmgr_ipc::api::LimitHit>(v).ok()).filter(tmgr_chat_relay::rooms::valid_limit_hit))
}

pub(crate) fn lenient_handoff_from<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
  D: serde::Deserializer<'de>,
{
  Ok(Option::<serde_json::Value>::deserialize(d)?.and_then(|v| v.as_str().map(str::to_owned)).filter(|s| tmgr_ipc::chat::valid_token(s)))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryParams {
  pub room: RoomRef,
  pub before: Option<String>,
  pub limit: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendParams {
  pub room: RoomRef,
  pub body_md: String,
  pub reply_to: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub attachments: Vec<Attachment>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub ts_ms: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub mention: Option<MentionReq>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchParams {
  pub query: String,
  pub room: Option<RoomRef>,
  pub limit: Option<u32>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct SlashCommand {
  pub name: String,
  pub description: String,
  pub args: Option<String>,
  pub group: String,
  pub dangerous: bool,
}

pub const MAX_BODY: usize = 64 << 10;
pub const MAX_ATTACHMENTS: usize = 16;
pub const MAX_HISTORY: u32 = 500;
pub const MAX_QUERY: usize = 256;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LifecycleOpts {
  #[serde(default)]
  pub no_sandbox: bool,
  #[serde(default)]
  pub bypass: bool,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct StopOutcome {
  pub exited: bool,
}

pub trait ManagerBackend: Send + Sync {
  fn rooms(&self) -> Result<Vec<RoomInfo>, String>;
  fn history(&self, params: HistoryParams) -> Result<Vec<ChatMessage>, String>;
  fn send(&self, params: SendParams) -> Result<ChatMessage, String>;
  fn search(&self, params: SearchParams) -> Result<Vec<ChatMessage>, String>;
  fn commands(&self, room: &RoomRef) -> Result<Vec<SlashCommand>, String>;
  fn queued(&self, room: &RoomRef) -> Result<Vec<String>, String>;
  fn queued_why(&self, _room: &RoomRef) -> Result<HashMap<String, String>, String> {
    Ok(HashMap::new())
  }
  fn cancel(&self, room: &RoomRef, id: &str) -> Result<bool, String>;
  fn stop(&self, room: &RoomRef, force: bool) -> Result<StopOutcome, String>;
  fn remove(&self, room: &RoomRef) -> Result<(), String>;
  fn rename(&self, room: &RoomRef, name: &str) -> Result<(), String>;
  fn interrupt(&self, _room: &RoomRef) -> Result<(), String> {
    Err("controlling chats needs the local runner".into())
  }
  fn lifecycle(&self, _room: &RoomRef, _op: LifecycleOp, _opts: LifecycleOpts) -> Result<RoomRef, String> {
    Err("controlling chats needs the local runner".into())
  }
  fn mention_inject(&self, room: &RoomRef, mention_id: &str, confirmed_risky: bool) -> Result<(), String>;
  fn blob_put(&self, room: &RoomRef, sha256: &str, bytes: &[u8]) -> Result<(), String>;
  fn blob_get(&self, _room: &RoomRef, _sha256: &str) -> Result<Vec<u8>, String> {
    Err("files need the local runner".into())
  }
  fn poll_answer(&self, _room: &RoomRef, _card_id: &str, _picks: &[tmgr_ipc::chat::PollPick]) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn submit_draft(&self, _room: &RoomRef, _expected_fingerprint: &str) -> Result<(), String> {
    Err("Draft actions are not available".into())
  }
  fn clear_draft(&self, _room: &RoomRef, _expected_fingerprint: &str) -> Result<(), String> {
    Err("Draft actions are not available".into())
  }
  fn dismiss_question(&self, _room: &RoomRef, _question_id: &str) -> Result<(), String> {
    Err("Question actions are not available".into())
  }
  fn dismiss_all_questions(&self, _room: &RoomRef) -> Result<usize, String> {
    Err("Question actions are not available".into())
  }
  fn resolve_dialog(&self, _room: &RoomRef, _dialog_id: &str, _option_index: Option<u8>, _cancel: Option<bool>) -> Result<(), String> {
    Err("Interactive dialog actions are not available".into())
  }
  fn artifact_list(&self, _room: &RoomRef) -> Result<Vec<tmgr_ipc::artifacts::ArtifactSummary>, String> {
    Err("Artifacts are not available".into())
  }
  fn artifact_read(&self, _room: &RoomRef, _name: &str, _version: Option<u32>) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    Err("Artifacts are not available".into())
  }
  fn artifact_write(
    &self,
    _room: &RoomRef,
    _name: &str,
    _content: &str,
    _mime: Option<&str>,
    _summary: Option<&str>,
    _expected_version: Option<u32>,
  ) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    Err("Artifacts are not available".into())
  }
  fn artifact_versions(&self, _room: &RoomRef, _name: &str) -> Result<tmgr_ipc::artifacts::ArtifactVersionsResult, String> {
    Err("Artifacts are not available".into())
  }
  fn artifact_rollback(&self, _room: &RoomRef, _name: &str, _target_version: u32, _expected_version: Option<u32>, _summary: Option<&str>) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    Err("Artifacts are not available".into())
  }
  fn folder_projects(&self, _machine: &str) -> Result<tmgr_ipc::folders::FolderProjectsResult, String> {
    Err("Folders are not available".into())
  }
  fn folder_browse(&self, _machine: &str, _dir: &str) -> Result<tmgr_ipc::folders::FolderBrowseResult, String> {
    Err("Folders are not available".into())
  }
  fn folder_worktrees(&self, _machine: &str, _repo: Option<&str>) -> Result<tmgr_ipc::folders::FolderWorktreesResult, String> {
    Err("Folders are not available".into())
  }
  fn folder_pin(&self, _machine: &str, _path: &str) -> Result<tmgr_ipc::folders::FolderPinResult, String> {
    Err("Folders are not available".into())
  }
  fn folder_unpin(&self, _machine: &str, _path: &str) -> Result<tmgr_ipc::folders::FolderPinResult, String> {
    Err("Folders are not available".into())
  }
  fn folder_mkdir(&self, _machine: &str, _parent: &str, _name: &str) -> Result<tmgr_ipc::folders::FolderMkdirResult, String> {
    Err("Folders are not available".into())
  }
  fn folder_create_worktree(&self, _machine: &str, _repo: &str, _branch: &str) -> Result<tmgr_ipc::folders::FolderCreateWorktreeResult, String> {
    Err("Folders are not available".into())
  }
}

pub(crate) fn valid_attachment(a: &Attachment) -> Result<(), String> {
  let name_ok = !a.name.is_empty() && a.name.len() <= 255 && !a.name.contains(['/', '\\', '\0']);
  let sha_ok = a.sha256.len() == 64 && a.sha256.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
  if !name_ok || a.mime.is_empty() || a.mime.len() > 255 || !sha_ok {
    return Err("invalid attachment".into());
  }
  Ok(())
}

const MACHINE: &str = "mx_stub";

fn manager_room() -> RoomRef {
  RoomRef { kind: RoomKind::Manager, machine: MACHINE.into(), session: None }
}

fn session_room(id: &str) -> RoomRef {
  RoomRef { kind: RoomKind::Session, machine: MACHINE.into(), session: Some(id.into()) }
}

fn author(kind: &str, id: &str, agent: Option<&str>) -> Author {
  Author { kind: kind.into(), id: id.into(), machine: Some(MACHINE.into()), agent: agent.map(Into::into) }
}

fn message(n: u64, room: RoomRef, who: Author, body: &str) -> ChatMessage {
  ChatMessage {
    v: 1,
    id: format!("m_{n:032x}"),
    room,
    author: who,
    ts_ms: n * 1000,
    kind: "text".into(),
    body_md: body.into(),
    attachments: vec![],
    reply_to: None,
    decision: None,
    user_turn: false,
    mention: None,
    poll: None,
    secret_drop: None,
    artifact: None,
    dialog_ref: None,
  }
}

pub struct StubBackend {
  state: Mutex<State>,
}

struct State {
  sessions: Vec<(String, String, String, u8)>,
  messages: Vec<ChatMessage>,
  next: u64,
}

impl Default for StubBackend {
  fn default() -> Self {
    let sessions = vec![("claude-backend".into(), "Cursor pagination for /tasks".into(), "claude".into(), 71), ("codex-studio".into(), "Offline queue conflict rules".into(), "codex".into(), 32)];
    let mgr = author("manager", "manager", Some("claude"));
    let messages = vec![
      message(1, manager_room(), mgr.clone(), "Morning. Backend work on **TM-1021** is `working`, tests green."),
      message(2, manager_room(), mgr, "Frontend is waiting for the next-page token name."),
      message(3, session_room("claude-backend"), author("session", "claude-backend", Some("claude")), "Editing `TaskPage.java`."),
    ];
    Self { state: Mutex::new(State { sessions, messages, next: 100 }) }
  }
}

impl StubBackend {
  fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
  }
}

fn known(state: &State, room: &RoomRef) -> bool {
  match (room.kind, room.session.as_deref()) {
    (RoomKind::Manager, None) => room.machine == MACHINE,
    (RoomKind::Session, Some(id)) => room.machine == MACHINE && state.sessions.iter().any(|s| s.0 == id),
    _ => false,
  }
}

impl ManagerBackend for StubBackend {
  fn rooms(&self) -> Result<Vec<RoomInfo>, String> {
    Ok(self.with(|s| {
      let last = |room: &RoomRef| s.messages.iter().filter(|m| &m.room == room).max_by_key(|m| m.ts_ms).cloned();
      let mut rooms = vec![RoomInfo {
        room: manager_room(),
        title: "Manager".into(),
        agent: Some("claude".into()),
        state: None,
        context_pct: None,
        context_tokens: None,
        model: None,
        effort: None,
        effort_options: None,
        last: last(&manager_room()),
        local: true,
        unrestricted: false,
        mention: None,
        terminal_draft: None,
        questions: Vec::new(),
        artifact_count: None,
        active_dialog: None,
        capture_blocked: None,
        limit_hit: None,
        switch_bypass: false,
        no_sandbox: false,
        bypass: false,
        manager_running: Some(true),
        handoff_from: None,
        switch_available: false,
        can_stop: false,
        can_dismiss_questions: true,
        can_resolve_dialog: false,
        can_rename: false,
        can_interrupt: false,
        can_resume: false,
        can_restart: false,
        can_fork: false,
        can_close: false,
        can_pty: false,
        cwd: None,
      }];
      let mut sessions: Vec<RoomInfo> = s
        .sessions
        .iter()
        .map(|(id, title, agent, pct)| RoomInfo {
          room: session_room(id),
          title: title.clone(),
          agent: Some(agent.clone()),
          state: Some("working".into()),
          context_pct: Some(*pct),
          context_tokens: Some(u64::from(*pct) * 2000),
          model: None,
          effort: None,
          effort_options: None,
          last: last(&session_room(id)),
          local: true,
          unrestricted: false,
          mention: None,
          terminal_draft: None,
          questions: Vec::new(),
          artifact_count: None,
          active_dialog: None,
          capture_blocked: None,
          limit_hit: None,
          switch_bypass: false,
          no_sandbox: false,
          bypass: false,
          manager_running: None,
          handoff_from: None,
          switch_available: true,
          can_stop: true,
          can_dismiss_questions: true,
          can_resolve_dialog: true,
          can_rename: false,
          can_interrupt: false,
          can_resume: false,
          can_restart: false,
          can_fork: false,
          can_close: false,
          can_pty: true,
          cwd: None,
        })
        .collect();
      sessions.sort_by(|a, b| b.last.as_ref().map(|m| m.ts_ms).cmp(&a.last.as_ref().map(|m| m.ts_ms)).then(a.title.cmp(&b.title)));
      rooms.extend(sessions);
      rooms
    }))
  }

  fn history(&self, params: HistoryParams) -> Result<Vec<ChatMessage>, String> {
    let limit = params.limit.unwrap_or(50).min(MAX_HISTORY) as usize;
    self.with(|s| {
      if !known(s, &params.room) {
        return Err("unknown room".into());
      }
      let mut all: Vec<ChatMessage> = s.messages.iter().filter(|m| m.room == params.room).cloned().collect();
      all.sort_by(|a, b| a.id.cmp(&b.id));
      if let Some(before) = params.before.as_deref() {
        let cut = all.iter().position(|m| m.id == before).unwrap_or(all.len());
        all.truncate(cut);
      }
      let skip = all.len().saturating_sub(limit);
      Ok(all.split_off(skip))
    })
  }

  fn send(&self, params: SendParams) -> Result<ChatMessage, String> {
    if params.body_md.trim().is_empty() && params.attachments.is_empty() {
      return Err("empty message".into());
    }
    if params.body_md.len() > MAX_BODY {
      return Err("body_md is too large".into());
    }
    if params.attachments.len() > MAX_ATTACHMENTS {
      return Err("too many attachments".into());
    }
    params.attachments.iter().try_for_each(valid_attachment)?;
    self.with(|s| {
      if !known(s, &params.room) {
        return Err("unknown room".into());
      }
      s.next += 1;
      let mut sent = message(s.next, params.room, author("owner", "owner", None), &params.body_md);
      sent.attachments = params.attachments;
      sent.reply_to = params.reply_to;
      s.messages.push(sent.clone());
      Ok(sent)
    })
  }

  fn search(&self, params: SearchParams) -> Result<Vec<ChatMessage>, String> {
    let needle = params.query.trim().to_lowercase();
    if needle.is_empty() || params.query.len() > MAX_QUERY {
      return Ok(vec![]);
    }
    let limit = params.limit.unwrap_or(50).min(MAX_HISTORY) as usize;
    Ok(self.with(|s| {
      let mut hits: Vec<ChatMessage> = s
        .messages
        .iter()
        .filter(|m| params.room.as_ref().is_none_or(|r| r == &m.room))
        .filter(|m| m.body_md.to_lowercase().contains(&needle) || m.attachments.iter().any(|a| a.name.to_lowercase().contains(&needle)))
        .cloned()
        .collect();
      hits.sort_by_key(|m| std::cmp::Reverse(m.ts_ms));
      hits.truncate(limit);
      hits
    }))
  }

  fn commands(&self, room: &RoomRef) -> Result<Vec<SlashCommand>, String> {
    let cmd = |name: &str, description: &str, args: Option<&str>, group: &str, dangerous| SlashCommand {
      name: name.into(),
      description: description.into(),
      args: args.map(Into::into),
      group: group.into(),
      dangerous,
    };
    self.with(|s| {
      if !known(s, room) {
        return Err("unknown room".into());
      }
      Ok(match room.kind {
        RoomKind::Manager => vec![
          cmd("/summary", "Morning summary of all sessions", None, "TMGR", false),
          cmd("/ask", "Ask a session a question", Some("@session <question>"), "TMGR", false),
          cmd("/stop", "Stop a session", Some("@session"), "TMGR", true),
        ],
        RoomKind::Session => vec![
          cmd("/compact", "Compact the conversation", Some("[instructions]"), "Agent built-ins", false),
          cmd("/clear", "Clear conversation history", None, "Agent built-ins", true),
          cmd("/model", "Switch model", Some("<name>"), "Agent built-ins", false),
        ],
      })
    })
  }

  fn queued(&self, room: &RoomRef) -> Result<Vec<String>, String> {
    self.with(|s| if known(s, room) { Ok(vec![]) } else { Err("unknown room".into()) })
  }

  fn cancel(&self, room: &RoomRef, _id: &str) -> Result<bool, String> {
    self.with(|s| if known(s, room) { Ok(false) } else { Err("unknown room".into()) })
  }

  fn stop(&self, _room: &RoomRef, _force: bool) -> Result<StopOutcome, String> {
    Err("controlling chats needs the local runner".into())
  }

  fn remove(&self, _room: &RoomRef) -> Result<(), String> {
    Err("controlling chats needs the local runner".into())
  }

  fn rename(&self, _room: &RoomRef, _name: &str) -> Result<(), String> {
    Err("controlling chats needs the local runner".into())
  }

  fn mention_inject(&self, _room: &RoomRef, _mention_id: &str, _confirmed_risky: bool) -> Result<(), String> {
    Err("mentions need the local runner".into())
  }

  fn blob_put(&self, _room: &RoomRef, _sha256: &str, _bytes: &[u8]) -> Result<(), String> {
    Err("files need the local runner".into())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn send(room: RoomRef, body: &str) -> SendParams {
    SendParams { room, body_md: body.into(), reply_to: None, attachments: vec![], id: None, ts_ms: None, mention: None }
  }

  fn hist(room: RoomRef, before: Option<String>, limit: u32) -> HistoryParams {
    HistoryParams { room, before, limit: Some(limit) }
  }

  #[test]
  fn decision_ref_keeps_spawn_through_a_round_trip() {
    let json = r#"{"card_id":"card_0123456789abcdef0123456789abcdef","spawn":{"summary":"s","request":"{}","nonce":"n","exp_ms":5,"target_id":"mx_a","target_fp":"fp"}}"#;
    let parsed: DecisionRef = serde_json::from_str(json).unwrap();
    assert_eq!(parsed.spawn.as_ref().unwrap().exp_ms, 5);
    assert_eq!(serde_json::to_string(&parsed).unwrap(), json);
    let plain: DecisionRef = serde_json::from_str(r#"{"card_id":"c"}"#).unwrap();
    assert_eq!(serde_json::to_string(&plain).unwrap(), r#"{"card_id":"c"}"#);
  }

  #[test]
  fn manager_room_comes_first() {
    let rooms = StubBackend::default().rooms().unwrap();
    assert_eq!(rooms[0].room.kind, RoomKind::Manager);
    assert_eq!(rooms[1].room.session.as_deref(), Some("claude-backend"));
    assert!(rooms[1].context_tokens.is_some());
  }

  #[test]
  fn send_stores_an_owner_message_with_reply() {
    let backend = StubBackend::default();
    let mut p = send(manager_room(), "hello");
    p.reply_to = Some(format!("m_{:032x}", 1));
    let sent = backend.send(p).unwrap();
    assert_eq!(sent.author.kind, "owner");
    assert!(sent.reply_to.is_some());
    let all = backend.history(hist(manager_room(), None, 50)).unwrap();
    assert_eq!(all.last().unwrap().id, sent.id);
  }

  #[test]
  fn send_rejects_empty_oversized_and_unknown_room() {
    let backend = StubBackend::default();
    assert!(backend.send(send(manager_room(), "  ")).is_err());
    assert!(backend.send(send(manager_room(), &"x".repeat(MAX_BODY + 1))).is_err());
    assert!(backend.send(send(session_room("nope"), "x")).is_err());
    let mut many = send(manager_room(), "x");
    many.attachments = vec![Attachment { name: "a".into(), mime: "text/plain".into(), size: 1, sha256: "0".repeat(64) }; 17];
    assert!(backend.send(many).is_err());
    let mut bad = send(manager_room(), "x");
    bad.attachments = vec![Attachment { name: "../a".into(), mime: "text/plain".into(), size: 1, sha256: "0".repeat(64) }];
    assert!(backend.send(bad).is_err());
  }

  #[test]
  fn history_pages_backwards_from_a_cursor() {
    let backend = StubBackend::default();
    backend.send(send(manager_room(), "third")).unwrap();
    let page = backend.history(hist(manager_room(), None, 2)).unwrap();
    assert_eq!(page.len(), 2);
    let older = backend.history(hist(manager_room(), Some(page[0].id.clone()), 10)).unwrap();
    assert_eq!(older.len(), 1);
  }

  #[test]
  fn commands_depend_on_the_room() {
    let backend = StubBackend::default();
    assert!(backend.commands(&manager_room()).unwrap().iter().any(|c| c.name == "/summary"));
    assert!(backend.commands(&session_room("claude-backend")).unwrap().iter().any(|c| c.name == "/compact"));
    assert!(backend.commands(&session_room("nope")).is_err());
  }

  #[test]
  fn queue_is_empty_and_cancel_finds_nothing_in_the_stub() {
    let backend = StubBackend::default();
    assert!(backend.queued(&manager_room()).unwrap().is_empty());
    assert!(!backend.cancel(&manager_room(), "m_1").unwrap());
    assert!(backend.queued(&session_room("nope")).is_err());
    assert!(backend.cancel(&session_room("nope"), "m_1").is_err());
  }

  #[test]
  fn search_is_case_insensitive_and_scoped() {
    let backend = StubBackend::default();
    let q = |text: &str, room| SearchParams { query: text.into(), room, limit: None };
    assert_eq!(backend.search(q("TM-1021", None)).unwrap().len(), 1);
    assert!(backend.search(q("editing", Some(manager_room()))).unwrap().is_empty());
    assert!(backend.search(q(" ", None)).unwrap().is_empty());
  }

  #[test]
  fn user_turn_round_trips_from_runner_wire_format_and_omits_false() {
    let wire = tmgr_ipc::chat::ChatMessage {
      v: tmgr_ipc::chat::CHAT_V,
      id: format!("m_{}", "a".repeat(32)),
      room: tmgr_ipc::chat::RoomRef { kind: tmgr_ipc::chat::RoomKind::Session, machine: MACHINE.into(), session: Some("s1".into()) },
      author: tmgr_ipc::chat::Author { kind: tmgr_ipc::chat::AuthorKind::Session, id: "s1".into(), machine: Some(MACHINE.into()), device: None, agent: Some("agy".into()) },
      ts_ms: 1_700_000_000_000,
      kind: tmgr_ipc::chat::MessageKind::Text,
      body_md: "cli-v1.0.205 - поставил".into(),
      attachments: vec![],
      reply_to: None,
      decision: None,
      session_meta: None,
      user_turn: true,
      mention: None,
      poll: None,
      secret_drop: None,
      artifact: None,
      dialog_ref: Some(tmgr_ipc::chat::DialogRef { session: "s1".into(), dialog_id: "0123456789abcdef".into() }),
    };
    let json = serde_json::to_value(&wire).unwrap();
    let decoded: ChatMessage = serde_json::from_value(json).unwrap();
    assert!(decoded.user_turn);
    assert_eq!(decoded.dialog_ref.as_ref().map(|d| d.dialog_id.as_str()), Some("0123456789abcdef"));
    assert_eq!(serde_json::to_value(&decoded).unwrap()["dialog_ref"]["session"], "s1");
    let reencoded = serde_json::to_value(&decoded).unwrap();
    assert_eq!(reencoded.get("user_turn"), Some(&serde_json::Value::Bool(true)));

    let plain = message(1, manager_room(), author("manager", "m", None), "hi");
    let plain_json = serde_json::to_value(&plain).unwrap();
    assert!(plain_json.get("user_turn").is_none());
    let decoded_plain: ChatMessage = serde_json::from_value(plain_json).unwrap();
    assert!(!decoded_plain.user_turn);
  }

  #[test]
  fn room_info_drops_unknown_capture_value_instead_of_failing() {
    let info: RoomInfo = serde_json::from_value(serde_json::json!({
      "room": {"kind": "session", "machine": "mx_local", "session": "s1"},
      "title": "t",
      "capture_blocked": {"agent": "gemini", "state": "unset"}
    }))
    .unwrap();
    assert_eq!(info.capture_blocked, None);
  }
}
