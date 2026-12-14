//! Sealed `rooms` index sent by a runner to owner devices: display data only, no trust decision reads it.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::manager::backend::{RoomKind, RoomRef};

const MAX_ROOMS: usize = 200;
const MAX_FOLLOWERS: usize = 200;
const MAX_LABEL: usize = 64;
const MAX_TITLE: usize = 256;
const MAX_AGENT: usize = 64;

fn null_as_empty<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
  Ok(Option::<Vec<String>>::deserialize(d)?.unwrap_or_default())
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
  if s.len() <= max_bytes {
    return s.to_owned();
  }
  let mut end = max_bytes;
  while end > 0 && !s.is_char_boundary(end) {
    end -= 1;
  }
  s[..end].to_owned()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexRoom {
  pub room: RoomRef,
  pub title: String,
  #[serde(default)]
  pub state: Option<String>,
  #[serde(default)]
  pub context_pct: Option<u8>,
  #[serde(default)]
  pub last_ts: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub agent: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub context_tokens: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub model: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub effort: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub effort_options: Option<Vec<String>>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub switch_available: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub terminal_draft: Option<tmgr_ipc::chat::TerminalDraft>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub questions: Vec<tmgr_ipc::chat::OpenQuestion>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub artifact_count: Option<u32>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub active_dialog: Option<tmgr_ipc::chat::InteractiveDialog>,
  #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::manager::backend::lenient_capture_blocked")]
  pub capture_blocked: Option<tmgr_ipc::chat::CaptureBlocked>,
  #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::manager::backend::lenient_limit_hit")]
  pub limit_hit: Option<tmgr_ipc::api::LimitHit>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub switch_bypass: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub no_sandbox: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub bypass: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub manager_running: Option<bool>,
  #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::manager::backend::lenient_handoff_from")]
  pub handoff_from: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomsIndex {
  pub v: u32,
  pub machine: String,
  pub machine_label: String,
  pub role: String,
  #[serde(default, deserialize_with = "null_as_empty")]
  pub followers: Vec<String>,
  pub rooms: Vec<IndexRoom>,
  #[serde(default)]
  pub activity: bool,
  #[serde(default)]
  pub blob: bool,
  #[serde(default)]
  pub artifacts: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub session_ctrl: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub session_rename: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub session_interrupt: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub session_lifecycle: bool,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub switch_models: BTreeMap<String, Vec<String>>,
  #[serde(default)]
  pub folders: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub can_pty: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub manager_pty: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredRooms {
  pub from: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub from_fp: Option<String>,
  pub index: RoomsIndex,
}

impl StoredRooms {
  pub fn without_drafts(&self) -> Self {
    let mut copy = self.clone();
    for room in &mut copy.index.rooms {
      room.terminal_draft = None;
      room.active_dialog = None;
    }
    copy
  }
}

pub fn serialize_persisted_rooms<S: Serializer>(rooms: &BTreeMap<String, StoredRooms>, s: S) -> Result<S::Ok, S::Error> {
  let stripped: BTreeMap<&String, StoredRooms> = rooms.iter().map(|(k, v)| (k, v.without_drafts())).collect();
  stripped.serialize(s)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MachineIndex {
  pub machine: String,
  pub label: String,
  pub role: String,
  pub followers: Vec<String>,
  #[serde(default)]
  pub folders: bool,
}

pub fn valid_machine(id: &str) -> bool {
  id.starts_with("mx_") && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn valid_index_msg_id(id: &str) -> bool {
  id.len() == 34 && id.starts_with("i_") && id[2..].bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

impl RoomsIndex {
  pub fn sanitize(&mut self) {
    for room in &mut self.rooms {
      if room.title.len() > MAX_TITLE {
        room.title = truncate_utf8_bytes(&room.title, MAX_TITLE);
      }
    }
  }

  pub fn is_valid(&self) -> bool {
    let label_ok = (1..=MAX_LABEL).contains(&self.machine_label.chars().count()) && !self.machine_label.chars().any(char::is_control);
    let role_ok = match self.role.as_str() {
      "top" => self.followers.len() <= MAX_FOLLOWERS && self.followers.iter().all(|f| valid_machine(f)),
      "sub" => self.followers.is_empty(),
      _ => false,
    };
    self.v == 1
      && valid_machine(&self.machine)
      && label_ok
      && role_ok
      && self.rooms.len() <= MAX_ROOMS
      && self.rooms.iter().all(|r| {
        let shape = match r.room.kind {
          RoomKind::Manager => r.room.session.is_none(),
          RoomKind::Session => r.room.session.is_some(),
        };
        let agent_ok = r.agent.as_ref().is_none_or(|a| (1..=MAX_AGENT).contains(&a.chars().count()) && !a.chars().any(char::is_control));
        let model_ok = r.model.as_deref().is_none_or(tmgr_chat_relay::rooms::valid_room_model);
        let effort_ok = r.effort.as_deref().is_none_or(|e| matches!(e, "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"));
        let options_ok =
          r.effort_options.as_ref().is_none_or(|levels| levels.len() <= 8 && levels.iter().all(|e| matches!(e.as_str(), "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra")));
        let draft_ok = r.terminal_draft.as_ref().is_none_or(|d| d.validate().is_ok());
        let dialog_ok = r.active_dialog.as_ref().is_none_or(|d| d.validate().is_ok());
        let questions_ok = r.questions.len() <= tmgr_ipc::chat::limits::MAX_OPEN_QUESTIONS && r.questions.iter().all(|q| q.validate().is_ok());
        let switch_ok = !r.switch_available
          || (r.room.kind == RoomKind::Session
            && matches!(r.agent.as_deref(), Some("claude-code" | "codex" | "opencode" | "agy"))
            && r.model.as_deref().is_some_and(tmgr_chat_relay::rooms::valid_switch_source_model));
        shape && r.room.machine == self.machine && r.title.len() <= MAX_TITLE && agent_ok && model_ok && effort_ok && options_ok && draft_ok && dialog_ok && questions_ok && switch_ok
      })
      && self.switch_models.len() <= 4
      && self.switch_models.iter().all(|(profile, models)| {
        matches!(profile.as_str(), "claude-code" | "codex" | "opencode" | "agy")
          && !models.is_empty()
          && models.len() <= tmgr_chat_relay::rooms::MAX_SWITCH_MODELS
          && models.iter().all(|m| tmgr_chat_relay::rooms::valid_switch_model(m))
      })
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;
  use tmgr_ipc::chat::{CaptureAgent, CaptureBlocked, CaptureState};

  fn room_json(capture: serde_json::Value) -> serde_json::Value {
    json!({ "room": { "kind": "session", "machine": "mx_local", "session": "s1" }, "title": "t", "capture_blocked": capture })
  }

  #[test]
  fn index_room_keeps_valid_capture_blocked_and_drops_unknown_values() {
    let ok: IndexRoom = serde_json::from_value(room_json(json!({ "agent": "codex", "state": "denied" }))).unwrap();
    assert_eq!(ok.capture_blocked, Some(CaptureBlocked { agent: CaptureAgent::Codex, state: CaptureState::Denied }));
    assert_eq!(serde_json::to_value(&ok).unwrap()["capture_blocked"], json!({ "agent": "codex", "state": "denied" }));

    let unknown_agent: IndexRoom = serde_json::from_value(room_json(json!({ "agent": "gemini", "state": "unset" }))).unwrap();
    assert_eq!(unknown_agent.capture_blocked, None);
    let unknown_state: IndexRoom = serde_json::from_value(room_json(json!({ "agent": "claude", "state": "maybe" }))).unwrap();
    assert_eq!(unknown_state.capture_blocked, None);
  }

  #[test]
  fn index_with_unknown_capture_value_stays_valid() {
    let index: RoomsIndex = serde_json::from_value(json!({
      "v": 1,
      "machine": "mx_local",
      "machine_label": "Mac",
      "role": "sub",
      "rooms": [room_json(json!({ "agent": "gemini", "state": "unset" }))]
    }))
    .unwrap();
    assert!(index.is_valid());
    assert_eq!(index.rooms[0].capture_blocked, None);
  }

  #[test]
  fn index_room_deserializes_manager_running_leniently() {
    let omitted: IndexRoom = serde_json::from_value(json!({
      "room": { "kind": "manager", "machine": "mx_local" },
      "title": "Manager"
    }))
    .unwrap();
    assert_eq!(omitted.manager_running, None);

    let stopped: IndexRoom = serde_json::from_value(json!({
      "room": { "kind": "manager", "machine": "mx_local" },
      "title": "Manager",
      "manager_running": false
    }))
    .unwrap();
    assert_eq!(stopped.manager_running, Some(false));

    let running: IndexRoom = serde_json::from_value(json!({
      "room": { "kind": "manager", "machine": "mx_local" },
      "title": "Manager",
      "manager_running": true
    }))
    .unwrap();
    assert_eq!(running.manager_running, Some(true));
  }
}
