use std::collections::HashMap;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant};

use base64::Engine as _;
use sha2::{Digest, Sha256};
use tmgr_chat_relay::engine::blob::{parts_for, MAX_LOCAL_BYTES, PART_BYTES};
use tmgr_ipc::chat::{method, BlobGetParams, BlobGetResult, BlobPutParams, BlobPutResult, PollAnswer, PollPick};

use super::backend::{ChatMessage, HistoryParams, LifecycleOp, LifecycleOpts, RoomInfo, RoomKind, RoomRef, SearchParams, SendParams, StopOutcome, MAX_HISTORY};

pub trait LocalPort: Send + Sync {
  fn machine(&self) -> Result<String, String>;
  fn rooms(&self) -> Result<Vec<RoomInfo>, String>;
  fn history(&self, params: &HistoryParams) -> Result<Vec<ChatMessage>, String>;
  fn search(&self, params: &SearchParams) -> Result<Vec<ChatMessage>, String>;
  fn send(&self, params: SendParams) -> Result<ChatMessage, String>;
  fn queued(&self, room: &RoomRef) -> Result<Vec<String>, String>;
  fn queued_why(&self, _room: &RoomRef) -> Result<HashMap<String, String>, String> {
    Ok(HashMap::new())
  }
  fn cancel(&self, room: &RoomRef, id: &str) -> Result<bool, String>;
  fn stop(&self, room: &RoomRef, force: bool) -> Result<StopOutcome, String>;
  fn remove(&self, room: &RoomRef) -> Result<(), String>;
  fn rename(&self, room: &RoomRef, name: &str) -> Result<(), String>;
  fn interrupt(&self, _room: &RoomRef) -> Result<(), String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn lifecycle(&self, _room: &RoomRef, _op: LifecycleOp, _opts: LifecycleOpts) -> Result<RoomRef, String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn mention_inject(&self, room: &RoomRef, mention_id: &str, confirmed_risky: bool) -> Result<(), String>;
  fn blob_put(&self, sha256: &str, bytes: &[u8]) -> Result<(), String>;
  fn blob_get(&self, _sha256: &str) -> Result<Vec<u8>, String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn poll_answer(&self, _card_id: &str, _picks: &[PollPick]) -> Result<(), String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn submit_draft(&self, _room: &RoomRef, _expected_fingerprint: &str) -> Result<(), String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn clear_draft(&self, _room: &RoomRef, _expected_fingerprint: &str) -> Result<(), String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn dismiss_question(&self, _room: &RoomRef, _question_id: &str) -> Result<(), String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn dismiss_all_questions(&self, _room: &RoomRef) -> Result<usize, String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn resolve_dialog(&self, _room: &RoomRef, _dialog_id: &str, _option_index: Option<u8>, _cancel: Option<bool>, _presence: Option<tmgr_ipc::chat::DialogPresenceProof>) -> Result<(), String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn relay_self(&self) -> Result<tmgr_ipc::chat::RelaySelf, String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn artifact_list(&self, _room: &RoomRef) -> Result<Vec<tmgr_ipc::artifacts::ArtifactSummary>, String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn artifact_read(&self, _room: &RoomRef, _name: &str, _version: Option<u32>) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    Err(NOT_RUNNING.to_owned())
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
    Err(NOT_RUNNING.to_owned())
  }
  fn artifact_versions(&self, _room: &RoomRef, _name: &str) -> Result<tmgr_ipc::artifacts::ArtifactVersionsResult, String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn artifact_rollback(&self, _room: &RoomRef, _name: &str, _target_version: u32, _expected_version: Option<u32>, _summary: Option<&str>) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    Err(NOT_RUNNING.to_owned())
  }
  fn folder_op(&self, _method: &str, _args: Value) -> Result<Value, String> {
    Err(NOT_RUNNING.to_owned())
  }
}

pub trait ChatCall: Send + Sync {
  fn call(&self, method: &str, params: Value) -> Result<Value, String>;
  fn call_within(&self, method: &str, params: Value, _deadline: Duration) -> Result<Value, String> {
    self.call(method, params)
  }
}

const LIFECYCLE_DEADLINE: Duration = Duration::from_secs(30);

const NOT_RUNNING: &str = "This chat is not running.";

struct StopTiming {
  poll: Duration,
  int_wait: Duration,
  term_wait: Duration,
}

const STOP_TIMING: StopTiming = StopTiming { poll: Duration::from_millis(200), int_wait: Duration::from_secs(10), term_wait: Duration::from_secs(5) };

#[derive(Deserialize)]
struct SessState {
  kind: String,
}

#[derive(Deserialize)]
struct Sess {
  id: String,
  state: SessState,
  #[serde(default)]
  manager: bool,
  #[serde(default)]
  cwd: String,
}

impl Sess {
  fn exited(&self) -> bool {
    self.state.kind == "exited"
  }
}

fn listing_error(e: String) -> String {
  if e.starts_with("busy") {
    "The runner is busy. Try again in a moment.".to_owned()
  } else {
    e
  }
}

fn poll_error(e: String) -> String {
  if e.starts_with("busy") {
    "The runner is busy, try again".to_owned()
  } else if e.starts_with("not_found") {
    "Unknown or closed question".to_owned()
  } else {
    e
  }
}

fn is_missing_session(msg: &str) -> bool {
  let lower = msg.to_ascii_lowercase();
  lower.is_empty()
    || lower == "no such session"
    || lower.starts_with("no such session ")
    || lower == "session not found"
    || lower == "the session no longer exists"
    || lower == "session is no longer active"
}

fn control_error(e: String) -> String {
  if e.starts_with("busy") {
    "The runner is busy with this chat. Try again in a moment.".to_owned()
  } else if let Some(detail) = e.strip_prefix("not_found") {
    let msg = detail.trim_start_matches(':').trim();
    if is_missing_session(msg) {
      "This chat no longer exists in the runner.".to_owned()
    } else {
      msg.to_owned()
    }
  } else if e.starts_with("not_running") {
    NOT_RUNNING.to_owned()
  } else {
    e
  }
}

fn interrupt_error(e: String) -> String {
  if e.contains("unknown method") {
    "Restart the tmgr runner to interrupt from here.".to_owned()
  } else if e.contains("not working") {
    "The agent is not working right now.".to_owned()
  } else if e.contains("no interrupt key") {
    "This agent cannot be interrupted from here. Use Stop.".to_owned()
  } else {
    control_error(e)
  }
}

fn lifecycle_error(e: String) -> String {
  if e.contains("unknown method") {
    "Restart the tmgr runner to use this from here.".to_owned()
  } else {
    control_error(e)
  }
}

pub(super) fn rename_error(e: String) -> String {
  if e.contains("already named") {
    "Another chat already has this name.".to_owned()
  } else if e.contains("1 to 64") {
    "The name must be 1 to 64 characters.".to_owned()
  } else {
    control_error(e)
  }
}

pub struct RunnerLocal {
  runner: Arc<dyn ChatCall>,
  timing: StopTiming,
}

impl RunnerLocal {
  pub fn new(runner: Arc<dyn ChatCall>) -> Self {
    Self { runner, timing: STOP_TIMING }
  }

  fn sessions(&self) -> Result<Vec<Sess>, String> {
    self.request("sessions.list", &Value::Null).map_err(listing_error)
  }

  fn target(&self, room: &RoomRef) -> Result<Sess, String> {
    let id = match (room.kind, room.session.as_deref()) {
      (RoomKind::Session, Some(id)) => id,
      _ => return Err("only a session chat can be controlled".to_owned()),
    };
    crate::runner::check_session_id(id)?;
    if self.machine()? != room.machine {
      return Err("only this machine's chats can be controlled here".to_owned());
    }
    let sess = self.sessions()?.into_iter().find(|s| s.id == id).ok_or_else(|| "This chat no longer exists in the runner.".to_owned())?;
    if sess.manager {
      return Err("The manager session cannot be stopped or deleted from here.".to_owned());
    }
    Ok(sess)
  }

  fn running(&self, room: &RoomRef) -> Result<Sess, String> {
    let sess = self.target(room)?;
    if sess.exited() {
      return Err(NOT_RUNNING.to_owned());
    }
    Ok(sess)
  }

  fn stopped(&self, room: &RoomRef) -> Result<Sess, String> {
    let sess = self.target(room)?;
    if !sess.exited() {
      return Err("Stop the chat first. Only a stopped chat can be deleted.".to_owned());
    }
    Ok(sess)
  }

  fn guarded_signal(&self, room: &RoomRef, signal: &str) -> Result<bool, String> {
    let sess = self.running(room)?;
    self.signal(&sess.id, signal)
  }

  fn signal(&self, id: &str, signal: &str) -> Result<bool, String> {
    match self.runner.call("sessions.kill", serde_json::json!({ "id": id, "signal": signal })) {
      Ok(_) => Ok(false),
      Err(e) if e.starts_with("not_running") => Ok(true),
      Err(e) => Err(control_error(e)),
    }
  }

  fn wait_exit(&self, id: &str, limit: Duration) -> Result<bool, String> {
    let end = Instant::now() + limit;
    loop {
      if Instant::now() >= end {
        return Ok(false);
      }
      if self.sessions()?.iter().find(|s| s.id == id).is_none_or(Sess::exited) {
        return Ok(true);
      }
      std::thread::sleep(self.timing.poll.min(end.saturating_duration_since(Instant::now())));
    }
  }

  fn request<P: Serialize, T: DeserializeOwned>(&self, method: &str, params: &P) -> Result<T, String> {
    let value = serde_json::to_value(params).map_err(|e| e.to_string())?;
    let reply = self.runner.call(method, value)?;
    serde_json::from_value(reply).map_err(|e| format!("bad reply from the runner: {e}"))
  }
}

fn is_conflict(e: &str) -> bool {
  e.starts_with("conflict")
}

impl LocalPort for RunnerLocal {
  fn machine(&self) -> Result<String, String> {
    let rooms: Vec<RoomInfo> = self.request("chat.rooms", &Value::Null)?;
    rooms
      .into_iter()
      .find(|r| r.room.kind == RoomKind::Manager)
      .map(|r| r.room.machine)
      .ok_or_else(|| "the runner has no manager room".to_owned())
  }

  fn rooms(&self) -> Result<Vec<RoomInfo>, String> {
    let mut rooms: Vec<RoomInfo> = self.request("chat.rooms", &Value::Null)?;
    let needs_cwd = rooms.iter().any(|r| r.cwd.is_none());
    let mut session_cwds: HashMap<String, String> = HashMap::new();
    let mut manager_cwd: Option<String> = None;
    if needs_cwd {
      if let Ok(sessions) = self.sessions() {
        for s in sessions {
          if s.cwd.trim().is_empty() {
            continue;
          }
          if s.manager && manager_cwd.is_none() {
            manager_cwd = Some(s.cwd.clone());
          }
          session_cwds.insert(s.id, s.cwd);
        }
      }
    }
    for r in &mut rooms {
      r.last = r.last.take().map(ChatMessage::sanitize_user_turn);
      if r.cwd.is_none() {
        r.cwd = match r.room.kind {
          RoomKind::Session => r.room.session.as_deref().and_then(|id| session_cwds.get(id).cloned()),
          RoomKind::Manager => manager_cwd.clone(),
        };
      }
    }
    Ok(rooms)
  }

  fn history(&self, params: &HistoryParams) -> Result<Vec<ChatMessage>, String> {
    Ok(self.request::<_, Vec<ChatMessage>>("chat.history", params)?.into_iter().map(ChatMessage::sanitize_user_turn).collect())
  }

  fn search(&self, params: &SearchParams) -> Result<Vec<ChatMessage>, String> {
    Ok(self.request::<_, Vec<ChatMessage>>("chat.search", params)?.into_iter().map(ChatMessage::sanitize_user_turn).collect())
  }

  fn queued(&self, room: &RoomRef) -> Result<Vec<String>, String> {
    self.request("chat.queued", &serde_json::json!({ "room": room }))
  }

  fn queued_why(&self, room: &RoomRef) -> Result<HashMap<String, String>, String> {
    Ok(self.request("chat.queued_why", &serde_json::json!({ "room": room })).unwrap_or_default())
  }

  fn cancel(&self, room: &RoomRef, id: &str) -> Result<bool, String> {
    self.request("chat.cancel", &serde_json::json!({ "room": room, "id": id }))
  }

  fn stop(&self, room: &RoomRef, force: bool) -> Result<StopOutcome, String> {
    let id = self.running(room)?.id;
    let first = if force { "kill" } else { "int" };
    if self.guarded_signal(room, first)? || self.wait_exit(&id, self.timing.int_wait)? {
      return Ok(StopOutcome { exited: true });
    }
    if force {
      return Ok(StopOutcome { exited: false });
    }
    if self.running(room).is_err_and(|e| e == NOT_RUNNING) {
      return Ok(StopOutcome { exited: true });
    }
    if self.guarded_signal(room, "term")? {
      return Ok(StopOutcome { exited: true });
    }
    Ok(StopOutcome { exited: self.wait_exit(&id, self.timing.term_wait)? })
  }

  fn remove(&self, room: &RoomRef) -> Result<(), String> {
    self.stopped(room)?;
    let id = self.stopped(room)?.id;
    self.runner.call("sessions.remove", serde_json::json!({ "id": id })).map(drop).map_err(control_error)
  }

  fn rename(&self, room: &RoomRef, name: &str) -> Result<(), String> {
    let id = self.target(room)?.id;
    self.runner.call("sessions.rename", serde_json::json!({ "id": id, "name": name })).map(drop).map_err(rename_error)
  }

  fn interrupt(&self, room: &RoomRef) -> Result<(), String> {
    self.running(room)?;
    self.runner.call(method::INTERRUPT, serde_json::json!({ "room": room })).map(drop).map_err(interrupt_error)
  }

  fn lifecycle(&self, room: &RoomRef, op: LifecycleOp, opts: LifecycleOpts) -> Result<RoomRef, String> {
    let mut params = serde_json::json!({ "room": room, "op": op });
    if opts.no_sandbox {
      params["no_sandbox"] = serde_json::json!(true);
    }
    if opts.bypass {
      params["bypass"] = serde_json::json!(true);
    }
    let reply = self.runner.call_within(method::LIFECYCLE, params, LIFECYCLE_DEADLINE).map_err(lifecycle_error)?;
    let session = reply.get("session").and_then(Value::as_str).ok_or_else(|| "malformed response from the runner".to_owned())?;
    Ok(RoomRef { kind: RoomKind::Session, machine: room.machine.clone(), session: Some(session.to_owned()) })
  }

  fn poll_answer(&self, card_id: &str, picks: &[PollPick]) -> Result<(), String> {
    let answer = PollAnswer { v: 1, card_id: card_id.to_owned(), answers: picks.to_vec() };
    answer.validate()?;
    let params = serde_json::to_value(&answer).map_err(|e| e.to_string())?;
    self.runner.call(method::POLL_ANSWER, params).map(drop).map_err(poll_error)
  }

  fn mention_inject(&self, room: &RoomRef, mention_id: &str, confirmed_risky: bool) -> Result<(), String> {
    let params = serde_json::json!({ "room": room, "mention_id": mention_id, "confirmed_risky": confirmed_risky });
    self.runner.call("chat.mention_inject", params).map(drop)
  }

  fn submit_draft(&self, room: &RoomRef, expected_fingerprint: &str) -> Result<(), String> {
    let params = serde_json::json!({ "room": room, "expected_fingerprint": expected_fingerprint });
    self.runner.call(method::SUBMIT_DRAFT, params).map(drop)
  }

  fn clear_draft(&self, room: &RoomRef, expected_fingerprint: &str) -> Result<(), String> {
    let params = serde_json::json!({ "room": room, "expected_fingerprint": expected_fingerprint });
    self.runner.call(method::CLEAR_DRAFT, params).map(drop)
  }

  fn dismiss_question(&self, room: &RoomRef, question_id: &str) -> Result<(), String> {
    let params = serde_json::json!({ "room": room, "question_id": question_id });
    self.runner.call(method::DISMISS_QUESTION, params).map(drop)
  }

  fn dismiss_all_questions(&self, room: &RoomRef) -> Result<usize, String> {
    let params = serde_json::json!({ "room": room });
    let val = self.runner.call(method::DISMISS_ALL_QUESTIONS, params)?;
    Ok(val.get("dismissed").and_then(Value::as_u64).unwrap_or(0) as usize)
  }

  fn relay_self(&self) -> Result<tmgr_ipc::chat::RelaySelf, String> {
    let reply = self.runner.call(method::RELAY_SELF, Value::Null)?;
    serde_json::from_value(reply).map_err(|e| format!("bad reply from the runner: {e}"))
  }

  fn resolve_dialog(&self, room: &RoomRef, dialog_id: &str, option_index: Option<u8>, cancel: Option<bool>, presence: Option<tmgr_ipc::chat::DialogPresenceProof>) -> Result<(), String> {
    let mut params = serde_json::json!({ "room": room, "dialog_id": dialog_id });
    if let Some(idx) = option_index {
      params["option_index"] = serde_json::json!(idx);
    }
    if let Some(c) = cancel {
      params["cancel"] = serde_json::json!(c);
    }
    if let Some(p) = presence {
      params["presence"] = serde_json::json!(p);
    }
    self.runner.call(method::RESOLVE_DIALOG, params).map(drop)
  }

  fn artifact_list(&self, room: &RoomRef) -> Result<Vec<tmgr_ipc::artifacts::ArtifactSummary>, String> {
    let res: tmgr_ipc::artifacts::ArtifactListResult = self.request(method::ARTIFACT_LIST, &serde_json::json!({ "room": room }))?;
    Ok(res.artifacts)
  }

  fn artifact_read(&self, room: &RoomRef, name: &str, version: Option<u32>) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    self.request(method::ARTIFACT_READ, &serde_json::json!({ "room": room, "name": name, "version": version }))
  }

  fn artifact_write(
    &self,
    room: &RoomRef,
    name: &str,
    content: &str,
    mime: Option<&str>,
    summary: Option<&str>,
    expected_version: Option<u32>,
  ) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    self.request(
      method::ARTIFACT_WRITE,
      &serde_json::json!({
        "room": room,
        "name": name,
        "content": content,
        "mime": mime,
        "summary": summary,
        "expected_version": expected_version,
      }),
    )
  }

  fn artifact_versions(&self, room: &RoomRef, name: &str) -> Result<tmgr_ipc::artifacts::ArtifactVersionsResult, String> {
    self.request(method::ARTIFACT_VERSIONS, &serde_json::json!({ "room": room, "name": name }))
  }

  fn artifact_rollback(&self, room: &RoomRef, name: &str, target_version: u32, expected_version: Option<u32>, summary: Option<&str>) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    self.request(
      method::ARTIFACT_ROLLBACK,
      &serde_json::json!({
        "room": room,
        "name": name,
        "target_version": target_version,
        "expected_version": expected_version,
        "summary": summary,
      }),
    )
  }

  fn folder_op(&self, method_name: &str, args: Value) -> Result<Value, String> {
    self.request(method_name, &args)
  }

  fn send(&self, mut params: SendParams) -> Result<ChatMessage, String> {
    if params.id.is_some() && params.ts_ms.is_none() {
      params.ts_ms = Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64));
    }
    match self.request("chat.send", &params) {
      Err(e) if is_conflict(&e) => {
        let id = params.id.clone().ok_or(e)?;
        let page = self.history(&HistoryParams { room: params.room, before: None, limit: Some(MAX_HISTORY) })?;
        page.into_iter().find(|m| m.id == id).ok_or_else(|| "message id is already used by different content".to_owned())
      }
      other => other,
    }
  }

  fn blob_put(&self, sha256: &str, bytes: &[u8]) -> Result<(), String> {
    let size = bytes.len() as u64;
    if size == 0 {
      return Err("The file is empty".to_owned());
    }
    if size > MAX_LOCAL_BYTES {
      return Err("The file is larger than 25 MiB".to_owned());
    }
    let digest: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if digest != sha256 {
      return Err("The file changed while it was being sent".to_owned());
    }
    let parts = parts_for(size) as u32;
    for (index, chunk) in bytes.chunks(PART_BYTES).enumerate() {
      let part = BlobPutParams { v: 1, sha256: sha256.to_owned(), size, part: index as u32, parts, data: base64::engine::general_purpose::STANDARD.encode(chunk) };
      let result: BlobPutResult = self.request("chat.blob.put", &part)?;
      if index as u32 + 1 == parts && result.complete != Some(true) {
        return Err("The runner did not store the file".to_owned());
      }
    }
    Ok(())
  }

  fn blob_get(&self, sha256: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut part = 0u32;
    loop {
      let reply: BlobGetResult = self.request(method::BLOB_GET, &BlobGetParams { v: 1, sha256: sha256.to_owned(), part })?;
      if reply.size > MAX_LOCAL_BYTES || reply.part != part {
        return Err("bad reply from the runner".to_owned());
      }
      bytes.extend(base64::engine::general_purpose::STANDARD.decode(reply.data).map_err(|e| format!("bad reply from the runner: {e}"))?);
      part += 1;
      if part >= reply.parts {
        break;
      }
    }
    let digest: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if digest != sha256 {
      return Err("The stored file does not match".to_owned());
    }
    Ok(bytes)
  }
}

impl ChatCall for crate::runner::Runner {
  fn call(&self, method: &str, params: Value) -> Result<Value, String> {
    self.chat_call(method, params)
  }

  fn call_within(&self, method: &str, params: Value, deadline: Duration) -> Result<Value, String> {
    self.chat_call_within(method, params, deadline)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::manager::backend::{Author, RoomRef};
  use serde_json::json;
  use std::sync::Mutex;

  type Reply = Box<dyn Fn(&str, &Value) -> Result<Value, String> + Send + Sync>;

  struct Fake {
    reply: Reply,
    log: Mutex<Vec<(String, Value)>>,
  }

  impl ChatCall for Fake {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
      self.log.lock().unwrap().push((method.into(), params.clone()));
      (self.reply)(method, &params)
    }
  }

  fn local(reply: impl Fn(&str, &Value) -> Result<Value, String> + Send + Sync + 'static) -> (RunnerLocal, Arc<Fake>) {
    let fake = Arc::new(Fake { reply: Box::new(reply), log: Mutex::new(vec![]) });
    (RunnerLocal::new(fake.clone()), fake)
  }

  fn room() -> RoomRef {
    RoomRef { kind: RoomKind::Manager, machine: "mx_a".into(), session: None }
  }

  fn msg(id: &str) -> ChatMessage {
    ChatMessage {
      v: 1,
      id: id.into(),
      room: room(),
      author: Author { kind: "owner".into(), id: "owner".into(), machine: None, agent: None },
      ts_ms: 1,
      kind: "text".into(),
      body_md: "hi".into(),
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

  fn send_params(id: Option<&str>) -> SendParams {
    SendParams { room: room(), body_md: "hi".into(), reply_to: None, attachments: vec![], id: id.map(Into::into), ts_ms: None, mention: None }
  }

  #[test]
  fn machine_comes_from_the_manager_room() {
    let rooms = json!([{"room": {"kind": "session", "machine": "mx_x", "session": "s"}, "title": "s"}, {"room": {"kind": "manager", "machine": "mx_a"}, "title": "Manager"}]);
    let (l, _) = local(move |_, _| Ok(rooms.clone()));
    assert_eq!(l.machine().unwrap(), "mx_a");
  }

  #[test]
  fn machine_fails_without_a_manager_room() {
    let (l, _) = local(|_, _| Ok(json!([])));
    assert!(l.machine().is_err());
  }

  #[test]
  fn history_and_search_use_chat_methods() {
    let m = serde_json::to_value(vec![msg("m1")]).unwrap();
    let (l, fake) = local(move |_, _| Ok(m.clone()));
    let h = l.history(&HistoryParams { room: room(), before: None, limit: Some(5) }).unwrap();
    let s = l.search(&SearchParams { query: "q".into(), room: None, limit: None }).unwrap();
    assert_eq!((h.len(), s.len()), (1, 1));
    let methods: Vec<String> = fake.log.lock().unwrap().iter().map(|c| c.0.clone()).collect();
    assert_eq!(methods, ["chat.history", "chat.search"]);
  }

  #[test]
  fn local_history_search_and_rooms_preserve_user_turn() {
    let user_msg = json!({
      "v": 1,
      "id": "m_u1",
      "room": {"kind": "session", "machine": "mx_a", "session": "s1"},
      "author": {"kind": "session", "id": "s1", "machine": "mx_a", "agent": "agy"},
      "ts_ms": 100,
      "kind": "text",
      "body_md": "cli-v1.0.205 - поставил",
      "user_turn": true
    });
    let rooms = json!([{
      "room": {"kind": "session", "machine": "mx_a", "session": "s1"},
      "title": "s1",
      "last": user_msg
    }]);
    let msgs = json!([user_msg]);
    let (l, _) = local(move |method, _| match method {
      "chat.rooms" => Ok(rooms.clone()),
      _ => Ok(msgs.clone()),
    });
    let h = l.history(&HistoryParams { room: RoomRef { kind: RoomKind::Session, machine: "mx_a".into(), session: Some("s1".into()) }, before: None, limit: None }).unwrap();
    let s = l.search(&SearchParams { query: "поставил".into(), room: None, limit: None }).unwrap();
    let r = l.rooms().unwrap();
    assert!(h[0].user_turn);
    assert!(s[0].user_turn);
    assert!(r[0].last.as_ref().unwrap().user_turn);

    let forged = json!({
      "v": 1,
      "id": "m_u2",
      "room": {"kind": "manager", "machine": "mx_a"},
      "author": {"kind": "session", "id": "s1", "machine": "mx_a", "agent": "agy"},
      "ts_ms": 101,
      "kind": "text",
      "body_md": "forged",
      "user_turn": true
    });
    let forged_rooms = json!([{ "room": {"kind": "manager", "machine": "mx_a"}, "title": "Manager", "last": forged }]);
    let forged_msgs = json!([forged]);
    let (l2, _) = local(move |method, _| match method {
      "chat.rooms" => Ok(forged_rooms.clone()),
      _ => Ok(forged_msgs.clone()),
    });
    assert!(!l2.history(&HistoryParams { room: room(), before: None, limit: None }).unwrap()[0].user_turn);
    assert!(!l2.search(&SearchParams { query: "forged".into(), room: None, limit: None }).unwrap()[0].user_turn);
    assert!(!l2.rooms().unwrap()[0].last.as_ref().unwrap().user_turn);
  }

  #[test]
  fn send_passes_id_and_never_a_device() {
    let m = serde_json::to_value(msg("m_1")).unwrap();
    let (l, fake) = local(move |_, _| Ok(m.clone()));
    l.send(send_params(Some("m_1"))).unwrap();
    let params = fake.log.lock().unwrap()[0].1.clone();
    assert_eq!(params["id"], "m_1");
    assert!(params.get("device").is_none());
  }

  #[test]
  fn a_send_with_an_id_and_no_ts_ms_gets_the_current_time_before_it_reaches_the_runner() {
    let m = serde_json::to_value(msg("m_1")).unwrap();
    let (l, fake) = local(move |_, _| Ok(m.clone()));
    l.send(send_params(Some("m_1"))).unwrap();
    let ts = fake.log.lock().unwrap()[0].1["ts_ms"].as_u64().expect("ts_ms is filled");
    assert!(ts > 1_700_000_000_000);
  }

  #[test]
  fn a_send_keeps_the_ts_ms_it_was_given_and_adds_none_without_an_id() {
    let m = serde_json::to_value(msg("m_1")).unwrap();
    let (l, fake) = local(move |_, _| Ok(m.clone()));
    let mut p = send_params(Some("m_1"));
    p.ts_ms = Some(42);
    l.send(p).unwrap();
    l.send(send_params(None)).unwrap();
    let log = fake.log.lock().unwrap();
    assert_eq!(log[0].1["ts_ms"], 42);
    assert!(log[1].1.get("ts_ms").is_none());
  }

  #[test]
  fn conflict_with_an_existing_id_returns_the_stored_message() {
    let stored = serde_json::to_value(vec![msg("m_1")]).unwrap();
    let (l, _) = local(move |method, _| if method == "chat.send" { Err("conflict: id reused".into()) } else { Ok(stored.clone()) });
    assert_eq!(l.send(send_params(Some("m_1"))).unwrap().id, "m_1");
  }

  #[test]
  fn conflict_without_a_stored_message_is_an_error() {
    let (l, _) = local(|method, _| if method == "chat.send" { Err("conflict: id reused".into()) } else { Ok(json!([])) });
    assert!(l.send(send_params(Some("m_1"))).is_err());
    assert_eq!(l.send(send_params(None)).unwrap_err(), "conflict: id reused");
  }

  #[test]
  fn runner_unavailable_is_a_clear_error() {
    let (l, _) = local(|_, _| Err("Agent runner is not running".into()));
    assert_eq!(l.rooms().unwrap_err(), "Agent runner is not running");
    assert!(l.send(send_params(None)).is_err());
  }

  #[test]
  fn queue_calls_carry_the_room_and_message_id() {
    let (l, fake) = local(|method, _| Ok(if method == "chat.queued" { json!(["m_1"]) } else { json!(true) }));
    assert_eq!(l.queued(&room()).unwrap(), ["m_1"]);
    assert!(l.cancel(&room(), "m_1").unwrap());
    let log = fake.log.lock().unwrap();
    assert_eq!(log[0].0, "chat.queued");
    assert_eq!(log[0].1["room"]["kind"], "manager");
    assert_eq!(log[1].0, "chat.cancel");
    assert_eq!(log[1].1["id"], "m_1");
  }

  #[test]
  fn queued_why_maps_ids_to_reasons_and_is_empty_for_an_older_runner() {
    let (l, fake) = local(|method, _| if method == "chat.queued_why" { Ok(json!({ "m_1": "turn" })) } else { Err("unknown method".into()) });
    assert_eq!(l.queued_why(&room()).unwrap()["m_1"], "turn");
    assert_eq!(fake.log.lock().unwrap()[0].0, "chat.queued_why");
    let (old, _) = local(|_, _| Err("unknown method chat.queued_why".into()));
    assert!(old.queued_why(&room()).unwrap().is_empty());
  }

  #[test]
  fn mention_inject_calls_the_runner_with_the_risk_flag() {
    let (l, fake) = local(|_, _| Ok(Value::Null));
    l.mention_inject(&room(), "m_1", true).unwrap();
    let log = fake.log.lock().unwrap();
    assert_eq!(log[0].0, "chat.mention_inject");
    assert_eq!((log[0].1["mention_id"].as_str(), log[0].1["confirmed_risky"].as_bool()), (Some("m_1"), Some(true)));
  }

  #[test]
  fn poll_answer_calls_the_runner_with_a_plain_answer() {
    let (l, fake) = local(|_, _| Ok(json!({"accepted": true})));
    let picks = [PollPick { question_idx: 0, choices: vec![1], other: None }, PollPick { question_idx: 1, choices: vec![], other: Some("x".into()) }];
    l.poll_answer("poll_abc", &picks).unwrap();
    let log = fake.log.lock().unwrap();
    assert_eq!(log[0].0, "chat.poll_answer");
    assert_eq!(log[0].1, json!({"v": 1, "card_id": "poll_abc", "answers": [{"question_idx": 0, "choices": [1]}, {"question_idx": 1, "choices": [], "other": "x"}]}));
  }

  #[test]
  fn poll_answer_maps_runner_errors_and_refuses_bad_shapes_without_calling() {
    let pick = [PollPick { question_idx: 0, choices: vec![0], other: None }];
    for (raw, shown) in [("not_found unknown or closed question", "Unknown or closed question"), ("busy busy", "The runner is busy, try again"), ("forbidden nope", "forbidden nope")] {
      let raw = raw.to_owned();
      let (l, _) = local(move |_, _| Err(raw.clone()));
      assert_eq!(l.poll_answer("poll_abc", &pick).unwrap_err(), shown);
    }
    let (l, fake) = local(|_, _| Ok(Value::Null));
    assert!(l.poll_answer("poll_abc", &[]).is_err());
    assert!(l.poll_answer("poll_abc", &[PollPick { question_idx: 0, choices: vec![], other: None }]).is_err());
    assert!(fake.log.lock().unwrap().is_empty());
  }

  #[test]
  fn mention_rides_on_chat_send_untouched() {
    let m = serde_json::to_value(msg("m_1")).unwrap();
    let (l, fake) = local(move |_, _| Ok(m.clone()));
    let mut p = send_params(None);
    p.mention = Some(crate::manager::backend::MentionReq { target: room(), confirmed_risky: true });
    l.send(p).unwrap();
    let sent = fake.log.lock().unwrap()[0].1.clone();
    assert_eq!(sent["mention"]["confirmed_risky"], true);
    assert_eq!(sent["mention"]["target"]["kind"], "manager");
  }

  #[test]
  fn malformed_reply_is_an_error() {
    let (l, _) = local(|_, _| Ok(json!({"x": 1})));
    assert!(l.rooms().unwrap_err().contains("bad reply"));
  }

  mod control {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    const SID: &str = "s_abcdefghij";

    fn sess_room() -> RoomRef {
      RoomRef { kind: RoomKind::Session, machine: "mx_a".into(), session: Some(SID.into()) }
    }

    fn sess_json(kind: &str, manager: bool) -> Value {
      if manager {
        json!([{ "id": SID, "state": { "kind": kind }, "manager": true }])
      } else {
        json!([{ "id": SID, "state": { "kind": kind } }])
      }
    }

    fn fast(mut l: RunnerLocal) -> RunnerLocal {
      l.timing = StopTiming { poll: Duration::from_millis(1), int_wait: Duration::from_millis(40), term_wait: Duration::from_millis(40) };
      l
    }

    fn rooms_reply() -> Value {
      json!([{"room": {"kind": "manager", "machine": "mx_a"}, "title": "Manager"}])
    }

    fn signals(fake: &Fake) -> Vec<String> {
      fake.log.lock().unwrap().iter().filter(|c| c.0 == "sessions.kill").map(|c| c.1["signal"].as_str().unwrap().to_owned()).collect()
    }

    fn methods(fake: &Fake) -> Vec<String> {
      fake.log.lock().unwrap().iter().map(|c| c.0.clone()).collect()
    }

    fn stateful(exit_on: &'static str, manager: bool) -> (RunnerLocal, Arc<Fake>) {
      let dead = Arc::new(AtomicBool::new(false));
      let (l, f) = local(move |method, params| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json(if dead.load(Ordering::SeqCst) { "exited" } else { "working" }, manager)),
        "sessions.kill" => {
          if params["signal"] == exit_on {
            dead.store(true, Ordering::SeqCst);
          }
          Ok(Value::Null)
        }
        _ => Ok(Value::Null),
      });
      (fast(l), f)
    }

    #[test]
    fn stop_sends_int_and_waits_for_exit() {
      let (l, f) = stateful("int", false);
      assert!(l.stop(&sess_room(), false).unwrap().exited);
      assert_eq!(signals(&f), ["int"]);
    }

    #[test]
    fn stop_escalates_to_term_when_int_is_ignored() {
      let (l, f) = stateful("term", false);
      assert!(l.stop(&sess_room(), false).unwrap().exited);
      assert_eq!(signals(&f), ["int", "term"]);
    }

    #[test]
    fn stop_reports_still_running_when_nothing_works() {
      let (l, f) = stateful("never", false);
      assert!(!l.stop(&sess_room(), false).unwrap().exited);
      assert_eq!(signals(&f), ["int", "term"]);
    }

    #[test]
    fn force_stop_sends_only_kill() {
      let (l, f) = stateful("kill", false);
      assert!(l.stop(&sess_room(), true).unwrap().exited);
      assert_eq!(signals(&f), ["kill"]);
    }

    #[test]
    fn force_stop_that_does_not_exit_does_not_escalate() {
      let (l, f) = stateful("never", false);
      assert!(!l.stop(&sess_room(), true).unwrap().exited);
      assert_eq!(signals(&f), ["kill"]);
    }

    #[test]
    fn not_running_during_kill_counts_as_exited() {
      let (l, _) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("working", false)),
        _ => Err("not_running: gone".into()),
      });
      assert!(fast(l).stop(&sess_room(), false).unwrap().exited);
    }

    #[test]
    fn guards_reject_non_session_remote_and_malformed_rooms() {
      let (l, f) = stateful("int", false);
      let bad = [
        RoomRef { kind: RoomKind::Manager, machine: "mx_a".into(), session: None },
        RoomRef { kind: RoomKind::Session, machine: "mx_a".into(), session: None },
        RoomRef { kind: RoomKind::Session, machine: "mx_other".into(), session: Some(SID.into()) },
        RoomRef { kind: RoomKind::Session, machine: "mx_a".into(), session: Some("../x".into()) },
      ];
      for room in &bad {
        assert!(l.stop(room, false).is_err());
        assert!(l.stop(room, true).is_err());
        assert!(l.remove(room).is_err());
      }
      assert!(signals(&f).is_empty());
      assert!(!methods(&f).contains(&"sessions.remove".to_owned()));
    }

    #[test]
    fn unknown_session_is_not_found() {
      let (l, f) = local(|method, _| if method == "chat.rooms" { Ok(rooms_reply()) } else { Ok(json!([])) });
      assert!(l.stop(&sess_room(), false).unwrap_err().contains("no longer exists"));
      assert!(l.remove(&sess_room()).unwrap_err().contains("no longer exists"));
      assert!(signals(&f).is_empty());
    }

    #[test]
    fn live_manager_session_is_never_stopped_or_removed() {
      let (l, f) = stateful("int", true);
      assert!(l.stop(&sess_room(), false).is_err());
      assert!(l.stop(&sess_room(), true).is_err());
      assert!(l.remove(&sess_room()).is_err());
      assert!(signals(&f).is_empty());
      assert!(!methods(&f).contains(&"sessions.remove".to_owned()));
    }

    #[test]
    fn exited_manager_session_is_not_removed() {
      let (l, f) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("exited", true)),
        _ => Ok(Value::Null),
      });
      assert!(l.remove(&sess_room()).is_err());
      assert!(l.stop(&sess_room(), true).is_err());
      assert!(!methods(&f).contains(&"sessions.remove".to_owned()));
      assert!(signals(&f).is_empty());
    }

    #[test]
    fn runner_json_without_the_manager_field_is_an_ordinary_session() {
      assert!(sess_json("working", false)[0].get("manager").is_none());
      let (l, f) = stateful("int", false);
      assert!(l.stop(&sess_room(), false).unwrap().exited);
      assert_eq!(signals(&f), ["int"]);
      let (l, f) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("exited", false)),
        _ => Ok(Value::Null),
      });
      l.remove(&sess_room()).unwrap();
      assert!(methods(&f).contains(&"sessions.remove".to_owned()));
    }

    #[test]
    fn session_that_exits_before_term_counts_as_exited() {
      let lists = Arc::new(std::sync::atomic::AtomicUsize::new(0));
      let (l, f) = local(move |method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => {
          let n = lists.fetch_add(1, Ordering::SeqCst);
          Ok(sess_json(if n >= 2 { "exited" } else { "working" }, false))
        }
        _ => Ok(Value::Null),
      });
      let mut l = fast(l);
      l.timing.int_wait = Duration::ZERO;
      assert!(l.stop(&sess_room(), false).unwrap().exited);
      assert_eq!(signals(&f), ["int"]);
    }

    #[test]
    fn busy_listing_errors_are_not_blamed_on_the_chat() {
      let (l, _) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        _ => Err("busy: too many connections".into()),
      });
      let e = l.stop(&sess_room(), false).unwrap_err();
      assert!(e.contains("runner is busy") && !e.contains("this chat"));
    }

    fn flipping(first: Value, then: Value) -> (RunnerLocal, Arc<Fake>) {
      let lists = Arc::new(std::sync::atomic::AtomicUsize::new(0));
      let (l, f) = local(move |method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(if lists.fetch_add(1, Ordering::SeqCst) == 0 { first.clone() } else { then.clone() }),
        _ => Ok(Value::Null),
      });
      (fast(l), f)
    }

    #[test]
    fn session_that_becomes_manager_before_kill_is_refused() {
      let (l, f) = flipping(sess_json("working", false), sess_json("working", true));
      assert!(l.stop(&sess_room(), false).is_err());
      assert!(signals(&f).is_empty());
    }

    #[test]
    fn session_that_exits_before_kill_is_not_signalled() {
      let (l, f) = flipping(sess_json("working", false), sess_json("exited", false));
      assert!(l.stop(&sess_room(), false).is_err());
      assert!(signals(&f).is_empty());
    }

    #[test]
    fn session_that_becomes_manager_or_running_before_remove_is_refused() {
      for second in [sess_json("exited", true), sess_json("working", false)] {
        let (l, f) = flipping(sess_json("exited", false), second);
        assert!(l.remove(&sess_room()).is_err());
        assert!(!methods(&f).contains(&"sessions.remove".to_owned()));
      }
    }

    #[test]
    fn wait_never_exceeds_the_deadline_by_more_than_one_list_call() {
      let (l, _) = local(|method, _| {
        if method == "sessions.list" {
          std::thread::sleep(Duration::from_millis(30));
          return Ok(sess_json("working", false));
        }
        Ok(rooms_reply())
      });
      let start = Instant::now();
      assert!(!l.wait_exit(SID, Duration::from_millis(50)).unwrap());
      assert!(start.elapsed() < Duration::from_millis(50 + 30 + 40));
    }

    #[test]
    fn stop_of_an_exited_session_is_refused() {
      let (l, f) = local(|method, _| if method == "chat.rooms" { Ok(rooms_reply()) } else { Ok(sess_json("exited", false)) });
      assert!(l.stop(&sess_room(), false).unwrap_err().contains("not running"));
      assert!(signals(&f).is_empty());
    }

    #[test]
    fn remove_only_works_after_exit() {
      let (l, f) = local(|method, _| if method == "chat.rooms" { Ok(rooms_reply()) } else { Ok(sess_json("working", false)) });
      assert!(l.remove(&sess_room()).unwrap_err().contains("Stop the chat first"));
      assert!(!methods(&f).contains(&"sessions.remove".to_owned()));
    }

    #[test]
    fn remove_of_an_exited_session_calls_sessions_remove() {
      let (l, f) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("exited", false)),
        _ => Ok(Value::Null),
      });
      l.remove(&sess_room()).unwrap();
      let log = f.log.lock().unwrap();
      let last = log.last().unwrap();
      assert_eq!((last.0.as_str(), last.1["id"].as_str()), ("sessions.remove", Some(SID)));
    }

    #[test]
    fn rename_calls_sessions_rename_for_running_and_exited() {
      for state in ["working", "exited"] {
        let (l, f) = local(move |method, _| match method {
          "chat.rooms" => Ok(rooms_reply()),
          "sessions.list" => Ok(sess_json(state, false)),
          _ => Ok(Value::Null),
        });
        l.rename(&sess_room(), "new name").unwrap();
        let log = f.log.lock().unwrap();
        let last = log.last().unwrap();
        assert_eq!((last.0.as_str(), last.1["id"].as_str(), last.1["name"].as_str()), ("sessions.rename", Some(SID), Some("new name")));
      }
    }

    #[test]
    fn interrupt_calls_chat_interrupt_for_a_running_session_only() {
      let (l, f) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("working", false)),
        _ => Ok(Value::Null),
      });
      l.interrupt(&sess_room()).unwrap();
      let log = f.log.lock().unwrap();
      let last = log.last().unwrap();
      assert_eq!((last.0.as_str(), last.1["room"]["session"].as_str()), ("chat.interrupt", Some(SID)));
      drop(log);

      let (l, f) = local(|method, _| if method == "chat.rooms" { Ok(rooms_reply()) } else { Ok(sess_json("exited", false)) });
      assert!(l.interrupt(&sess_room()).is_err());
      assert!(!methods(&f).contains(&"chat.interrupt".to_owned()));

      let (l, f) = local(|method, _| if method == "chat.rooms" { Ok(rooms_reply()) } else { Ok(sess_json("working", true)) });
      assert!(l.interrupt(&sess_room()).is_err());
      assert!(!methods(&f).contains(&"chat.interrupt".to_owned()));
    }

    #[test]
    fn lifecycle_calls_chat_lifecycle_and_returns_the_new_room() {
      let (l, f) = local(|method, _| if method == "chat.lifecycle" { Ok(json!({ "ok": true, "session": "s_newsession1" })) } else { Ok(Value::Null) });
      let got = l.lifecycle(&sess_room(), LifecycleOp::Fork, LifecycleOpts::default()).unwrap();
      assert_eq!(got, RoomRef { kind: RoomKind::Session, machine: "mx_a".into(), session: Some("s_newsession1".into()) });
      let log = f.log.lock().unwrap();
      let last = log.last().unwrap();
      assert_eq!(last.0, "chat.lifecycle");
      assert_eq!((last.1["op"].as_str(), last.1["room"]["session"].as_str()), (Some("fork"), Some(SID)));
      assert!(last.1.get("no_sandbox").is_none());
      assert!(last.1.get("bypass").is_none());
      drop(log);
      l.lifecycle(&sess_room(), LifecycleOp::Resume, LifecycleOpts { no_sandbox: true, bypass: true }).unwrap();
      let log = f.log.lock().unwrap();
      let last = log.last().unwrap();
      assert_eq!((last.1["op"].as_str(), last.1["no_sandbox"].as_bool(), last.1["bypass"].as_bool()), (Some("resume"), Some(true), Some(true)));
    }

    #[test]
    fn lifecycle_errors_become_clear_messages() {
      let reply = |raw: &'static str| {
        let (l, _) = local(move |_, _| Err(raw.into()));
        l.lifecycle(&sess_room(), LifecycleOp::Restart, LifecycleOpts::default()).unwrap_err()
      };
      assert_eq!(reply("unknown_method: unknown method chat.lifecycle"), "Restart the tmgr runner to use this from here.");
      assert_eq!(reply("forbidden: a bypass session cannot be restarted from chat"), "forbidden: a bypass session cannot be restarted from chat");
      let (l, _) = local(|_, _| Ok(json!({ "ok": true })));
      assert_eq!(l.lifecycle(&sess_room(), LifecycleOp::Resume, LifecycleOpts::default()).unwrap_err(), "malformed response from the runner");
    }

    #[test]
    fn interrupt_errors_become_clear_messages() {
      for (raw, want) in [
        ("unknown_method: unknown method chat.interrupt", "Restart the tmgr runner to interrupt from here."),
        ("conflict: the agent is not working", "The agent is not working right now."),
        ("invalid_params: this agent has no interrupt key; use stop", "This agent cannot be interrupted from here. Use Stop."),
      ] {
        let (l, _) = local(move |method, _| match method {
          "chat.rooms" => Ok(rooms_reply()),
          "sessions.list" => Ok(sess_json("working", false)),
          _ => Err(raw.into()),
        });
        assert_eq!(l.interrupt(&sess_room()).unwrap_err(), want);
      }
    }

    #[test]
    fn rename_refuses_the_manager_session() {
      let (l, f) = local(|method, _| if method == "chat.rooms" { Ok(rooms_reply()) } else { Ok(sess_json("working", true)) });
      assert!(l.rename(&sess_room(), "x").is_err());
      assert!(!methods(&f).contains(&"sessions.rename".to_owned()));
    }

    #[test]
    fn rename_errors_become_clear_messages() {
      let (l, _) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("working", false)),
        _ => Err("busy: a session is already named \"x\"".into()),
      });
      assert_eq!(l.rename(&sess_room(), "x").unwrap_err(), "Another chat already has this name.");
      let (l, _) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("working", false)),
        _ => Err("invalid_params: name must be 1 to 64 characters".into()),
      });
      assert_eq!(l.rename(&sess_room(), "").unwrap_err(), "The name must be 1 to 64 characters.");
    }

    #[test]
    fn runner_errors_become_clear_messages() {
      let (l, _) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("exited", false)),
        _ => Err("busy: processes are alive".into()),
      });
      assert!(l.remove(&sess_room()).unwrap_err().contains("busy with this chat"));
      let (l, _) = local(|method, _| match method {
        "chat.rooms" => Ok(rooms_reply()),
        "sessions.list" => Ok(sess_json("working", false)),
        _ => Err("not_found: no such session".into()),
      });
      assert!(fast(l).stop(&sess_room(), false).unwrap_err().contains("no longer exists"));
    }

    #[test]
    fn control_error_distinguishes_missing_session_from_other_not_found_errors() {
      for raw in [
        "not_found",
        "not_found: no such session",
        "not_found: no such session s_aaaaaaaaaa",
        "not_found: session not found",
        "not_found: the session no longer exists",
        "not_found: session is no longer active",
      ] {
        assert_eq!(control_error(raw.into()), "This chat no longer exists in the runner.", "{raw}");
      }
      for (raw, want) in [
        ("not_found: the conversation file was not found", "the conversation file was not found"),
        ("not_found: the conversation id of this session is unknown", "the conversation id of this session is unknown"),
        ("not_found: no saved launch record", "no saved launch record"),
      ] {
        assert_eq!(control_error(raw.into()), want, "{raw}");
        let (l, _) = local(move |_, _| Err(raw.into()));
        assert_eq!(l.lifecycle(&sess_room(), LifecycleOp::Fork, LifecycleOpts::default()).unwrap_err(), want, "{raw}");
      }
    }

    #[test]
    fn disabled_runner_gives_the_existing_error() {
      let (l, _) = local(|_, _| Err("Agent runner is not running".into()));
      assert_eq!(l.stop(&sess_room(), false).unwrap_err(), "Agent runner is not running");
      assert_eq!(l.remove(&sess_room()).unwrap_err(), "Agent runner is not running");
    }
  }

  fn blob_reply() -> impl Fn(&str, &Value) -> Result<Value, String> + Send + Sync {
    |_, p| {
      let last = p["part"].as_u64() == Some(p["parts"].as_u64().unwrap() - 1);
      Ok(if last { json!({"complete": true}) } else { json!({"have": p["part"], "parts": p["parts"]}) })
    }
  }

  fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
  }

  #[test]
  fn blob_get_joins_parts_and_checks_the_digest() {
    use base64::Engine as _;
    let bytes: Vec<u8> = (0..PART_BYTES + 5).map(|i| i as u8).collect();
    let sha = digest(&bytes);
    let served = bytes.clone();
    let (l, fake) = local(move |_, p| {
      let part = p["part"].as_u64().unwrap() as usize;
      let chunk = served.chunks(PART_BYTES).nth(part).unwrap();
      Ok(json!({"size": served.len(), "part": part, "parts": 2, "data": base64::engine::general_purpose::STANDARD.encode(chunk)}))
    });
    assert_eq!(l.blob_get(&sha).unwrap(), bytes);
    let log = fake.log.lock().unwrap();
    assert_eq!(log.len(), 2);
    assert!(log.iter().all(|c| c.0 == "chat.blob.get" && c.1["sha256"] == sha.as_str()));
    drop(log);
    assert!(l.blob_get(&digest(b"other")).unwrap_err().contains("does not match"));
  }

  #[test]
  fn blob_put_sends_each_part_with_the_wire_shape_in_order() {
    let bytes = vec![7u8; PART_BYTES + 1];
    let sha = digest(&bytes);
    let (l, fake) = local(blob_reply());
    l.blob_put(&sha, &bytes).unwrap();
    let log = fake.log.lock().unwrap();
    assert_eq!(log.len(), 2);
    assert!(log.iter().all(|c| c.0 == "chat.blob.put"));
    assert_eq!(log[0].1["v"], 1);
    assert_eq!(log[0].1["sha256"], sha);
    assert_eq!(log[0].1["size"], bytes.len());
    assert_eq!((log[0].1["part"].clone(), log[0].1["parts"].clone()), (json!(0), json!(2)));
    assert_eq!(log[1].1["part"], 1);
    let first = base64::engine::general_purpose::STANDARD.decode(log[0].1["data"].as_str().unwrap()).unwrap();
    let second = base64::engine::general_purpose::STANDARD.decode(log[1].1["data"].as_str().unwrap()).unwrap();
    assert_eq!((first.len(), second.len()), (PART_BYTES, 1));
    assert!(serde_json::to_vec(&log[0].1).unwrap().len() < 1024 * 1024);
  }

  #[test]
  fn blob_put_of_exactly_one_part_is_a_single_call() {
    let bytes = vec![1u8; PART_BYTES];
    let (l, fake) = local(blob_reply());
    l.blob_put(&digest(&bytes), &bytes).unwrap();
    assert_eq!(fake.log.lock().unwrap().len(), 1);
  }

  #[test]
  fn blob_put_accepts_the_largest_file_in_36_parts() {
    let bytes = vec![3u8; MAX_LOCAL_BYTES as usize];
    let (l, fake) = local(blob_reply());
    l.blob_put(&digest(&bytes), &bytes).unwrap();
    assert_eq!(fake.log.lock().unwrap().len(), 36);
  }

  #[test]
  fn blob_put_refuses_empty_oversized_and_mismatched_files_without_calling_the_runner() {
    let (l, fake) = local(blob_reply());
    assert!(l.blob_put(&digest(&[]), &[]).is_err());
    let big = vec![0u8; MAX_LOCAL_BYTES as usize + 1];
    assert!(l.blob_put(&digest(&big), &big).is_err());
    assert!(l.blob_put(&digest(b"other"), b"data").unwrap_err().contains("changed"));
    assert!(fake.log.lock().unwrap().is_empty());
  }

  #[test]
  fn blob_put_stops_at_the_first_error() {
    let bytes = vec![5u8; PART_BYTES * 3];
    let (l, fake) = local(|_, p| if p["part"] == 1 { Err("disk full".into()) } else { Ok(json!({"have": 1, "parts": 3})) });
    assert_eq!(l.blob_put(&digest(&bytes), &bytes).unwrap_err(), "disk full");
    assert_eq!(fake.log.lock().unwrap().len(), 2);
  }

  #[test]
  fn blob_put_fails_when_the_last_part_does_not_report_complete() {
    let bytes = vec![5u8; 10];
    let (l, _) = local(|_, _| Ok(json!({"have": 0, "parts": 1})));
    assert!(l.blob_put(&digest(&bytes), &bytes).is_err());
  }
}
