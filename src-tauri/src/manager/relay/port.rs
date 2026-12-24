//! Contract between the composite Manager backend and the relay engine (rooms of other machines).
//! The engine is built on the sans-IO crate `tmgr-chat-relay`; HTTP and key storage sit behind ports.

use serde::{Deserialize, Serialize};
use tmgr_ipc::chat::{ChatActivity, PollPick};

use super::permit::PermitAnswer;
use super::rooms::MachineIndex;
use crate::manager::backend::{ChatMessage, HistoryParams, RoomInfo, RoomRef, SearchParams, SendParams};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
  Trusted,
  Pending,
  Revoked,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrustDevice {
  pub id: String,
  pub kind: String,
  pub label: String,
  pub fp: String,
  pub state: DeviceState,
  pub is_self: bool,
  #[serde(default)]
  pub kind_verified: bool,
  #[serde(default)]
  pub can_confirm_kind: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingJoin {
  pub device_id: String,
  pub label: String,
  pub fp: String,
  #[serde(default)]
  pub kind: Option<String>,
  pub requested_at_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingRevoke {
  pub statement_id: String,
  pub revoker_label: String,
  pub revoker_fp: String,
  pub target_id: String,
  pub target_label: String,
  pub target_fp: String,
  #[serde(default)]
  pub received_at_ms: u64,
  #[serde(default)]
  pub issued_at_ms: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReceiptState {
  Delivered,
  Queued,
  Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Receipt {
  pub id: String,
  pub state: ReceiptState,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SeqGap {
  pub from_device: String,
  pub expected: u64,
  pub got: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrustAlert {
  pub kind: String,
  pub device_id: String,
  pub at_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TrustState {
  pub registered: bool,
  pub self_fp: Option<String>,
  pub devices: Vec<TrustDevice>,
  pub pending_joins: Vec<PendingJoin>,
  #[serde(default)]
  pub pending_revokes: Vec<PendingRevoke>,
  #[serde(default)]
  pub key_mismatch: Vec<String>,
  #[serde(default)]
  pub seq_gaps: Vec<SeqGap>,
  #[serde(default)]
  pub alerts: Vec<TrustAlert>,
  #[serde(default)]
  pub gate_blockers: Vec<String>,
  #[serde(default)]
  pub auto_join_error: Option<String>,
  #[serde(default)]
  pub joining: bool,
  #[serde(default)]
  pub can_join_with_code: bool,
}

pub const RENAME_TIMEOUT: &str = "The runner on that machine did not answer. It may need an update.";

pub const LIFECYCLE_UNSUPPORTED: &str = "This runner does not support resuming, restarting, forking or deleting chats from here yet. Update tmgr on that machine.";

pub const INTERRUPT_UNSUPPORTED: &str = "This runner does not support interrupting yet. Update tmgr on that machine.";

pub const RENAME_UNSUPPORTED: &str = "This runner does not support renaming sessions yet. Update tmgr on that machine.";

pub const PTY_UNSUPPORTED: &str = "This runner does not support live terminal view yet. Update tmgr on that machine.";

#[derive(Debug)]
pub struct RemotePtyStream {
  pub stream_id: String,
  pub session: String,
  pub name: String,
  pub state: String,
  pub task: Option<tmgr_ipc::api::TaskRef>,
  pub rx: std::sync::mpsc::Receiver<tmgr_ipc::pty_relay::PtyRelayRes>,
  pub direct_active: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

pub const FOREIGN_RUNNER: &str = "This prompt did not come from the runner of this chat, so it was not confirmed with Touch ID.";

pub const UNVERIFIED_RUNNER: &str = "Could not verify the runner of this chat, so the prompt was not confirmed with Touch ID. Check that the runner is connected to the chat relay.";

#[derive(Clone, Copy)]
pub enum DialogRunner<'a> {
  Relay { machine: &'a str },
  Local { machine: &'a str, self_info: Option<&'a tmgr_ipc::chat::RelaySelf> },
}

impl<'a> DialogRunner<'a> {
  pub fn machine(self) -> &'a str {
    match self {
      Self::Relay { machine } | Self::Local { machine, .. } => machine,
    }
  }
}

pub fn verify_dialog_runner(expected_fp: Option<&str>, machine: &str, c: &tmgr_ipc::chat::DialogPresence) -> Result<(), String> {
  let fp = expected_fp.ok_or_else(|| UNVERIFIED_RUNNER.to_owned())?;
  if c.runner_id == machine && c.runner_fp == fp {
    Ok(())
  } else {
    Err(FOREIGN_RUNNER.to_owned())
  }
}

#[allow(dead_code)]
pub trait RelayPort: Send + Sync {
  fn rooms(&self) -> Result<Vec<RoomInfo>, String>;
  fn history(&self, params: &HistoryParams) -> Result<Vec<ChatMessage>, String>;
  fn search(&self, params: &SearchParams) -> Result<Vec<ChatMessage>, String>;
  fn send(&self, params: SendParams) -> Result<ChatMessage, String>;
  fn owns(&self, room: &RoomRef) -> bool;
  fn blob_put(&self, _room: &RoomRef, _sha256: &str, _bytes: &[u8]) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn is_bound_runner(&self, _machine: &str, _device: &str, _fp: &str) -> bool {
    false
  }
  fn bound_runner_fp(&self, _machine: &str) -> Option<String> {
    None
  }
  fn is_trusted_runner(&self, _device: &str, _fp: &str) -> bool {
    false
  }
  fn trust_state(&self) -> Result<TrustState, String>;
  fn decide_join(&self, device_id: &str, accept: bool) -> Result<(), String>;
  fn revoke(&self, device_id: &str) -> Result<(), String>;
  fn confirm_device_kind(&self, _device_id: &str, _kind: &str) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn decide_revoke(&self, _statement_id: &str, _accept: bool) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn open_join_code(&self) -> Result<String, String> {
    Err("chat sync is not set up".into())
  }
  fn join_with_code(&self, _code: &str) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn close_join_code(&self, _expires_at_ms: u64) -> Result<(), String> {
    Ok(())
  }
  fn expect_join(&self, _device_id: &str, _fp: &str) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn machine_indexes(&self) -> Vec<MachineIndex> {
    vec![]
  }
  fn rooms_digest(&self) -> Option<[u8; 32]> {
    None
  }
  fn set_local_machine(&self, _machine: &str) {}
  fn reset_identity(&self) -> Result<(), String>;
  fn answer_poll(&self, _card_id: &str, _picks: &[PollPick]) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn answer_permit(&self, _card_id: &str, _answer: PermitAnswer, _confirmed: bool) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn sign_spawn_card(&self, _card_id: &str) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn refresh_permit(&self, _card_id: &str) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn publish_presence(&self) -> Result<usize, String> {
    Err("chat sync is not set up".into())
  }
  fn unlock_dialog_presence(&self, _runner: DialogRunner<'_>, _challenge: &tmgr_ipc::chat::DialogPresence) -> Result<bool, String> {
    Ok(false)
  }
  fn can_confirm_dialog(&self, _runner: DialogRunner<'_>, _challenge: &tmgr_ipc::chat::DialogPresence) -> bool {
    false
  }
  fn sign_dialog_presence_unlocked(&self, _runner: DialogRunner<'_>, _challenge: &tmgr_ipc::chat::DialogPresence, _session: &str, _dialog_id: &str, _option: u8) -> Result<Option<tmgr_ipc::chat::DialogPresenceProof>, String> {
    Ok(None)
  }
  fn sign_dialog_presence(&self, _runner: DialogRunner<'_>, _challenge: &tmgr_ipc::chat::DialogPresence, _session: &str, _dialog_id: &str, _option: u8) -> Result<Option<tmgr_ipc::chat::DialogPresenceProof>, String> {
    Ok(None)
  }
  fn poll_once(&self) -> Result<Vec<ChatMessage>, String>;
  fn take_receipts(&self) -> Vec<Receipt> {
    vec![]
  }
  fn take_activities(&self) -> Vec<ChatActivity> {
    vec![]
  }
  fn subscribe_activity(&self, _visible: bool) -> Result<(), String> {
    Ok(())
  }
  fn flush(&self) {}
  fn poll_with_receipts(&self, _on_receipt: &dyn Fn(Receipt)) -> Result<Vec<ChatMessage>, String> {
    self.poll_once()
  }
  fn artifact_rpc(&self, _room: &RoomRef, _op: tmgr_ipc::artifacts::ArtifactRpcOp, _args: serde_json::Value) -> Result<serde_json::Value, String> {
    Err("chat sync is not set up".into())
  }
  fn rename_rpc(&self, _room: &RoomRef, _name: &str) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn session_ctrl_rpc(&self, _room: &RoomRef, _op: tmgr_ipc::session_ctrl::SessionCtrlOp, _question_id: Option<&str>) -> Result<tmgr_ipc::session_ctrl::SessionCtrlRes, String> {
    Err("chat sync is not set up".into())
  }
  fn remove_room(&self, room: &RoomRef) -> Result<(), String> {
    self.session_ctrl_rpc(room, tmgr_ipc::session_ctrl::SessionCtrlOp::Close, None).map(drop)
  }
  fn lifecycle_rpc(&self, room: &RoomRef, op: tmgr_ipc::session_ctrl::SessionCtrlOp, _no_sandbox: Option<bool>, _bypass: Option<bool>) -> Result<tmgr_ipc::session_ctrl::SessionCtrlRes, String> {
    self.session_ctrl_rpc(room, op, None)
  }
  fn resolve_dialog_rpc(&self, _room: &RoomRef, _dialog_id: &str, _option_index: Option<u8>, _cancel: Option<bool>, _presence: Option<tmgr_ipc::chat::DialogPresenceProof>) -> Result<tmgr_ipc::session_ctrl::SessionCtrlRes, String> {
    Err("chat sync is not set up".into())
  }
  fn switch_session(&self, _room: &RoomRef, _to_profile: &str, _to_model: &str, _keep_bypass: bool) -> Result<String, String> {
    Err("chat sync is not set up".into())
  }
  fn switch_models_for(&self, _machine: &str, _profile: &str) -> Vec<String> {
    vec![]
  }
  fn folder_rpc(&self, _machine: &str, _op: tmgr_ipc::folders::FolderRpcOp, _args: serde_json::Value) -> Result<serde_json::Value, String> {
    Err("chat sync is not set up".into())
  }
  fn pty_open(&self, _room: &RoomRef, _cols: u16, _rows: u16) -> Result<RemotePtyStream, String> {
    Err("chat sync is not set up".into())
  }
  fn pty_send(&self, _stream_id: &str, _req: &tmgr_ipc::pty_relay::PtyRelayReq) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn pty_close(&self, _stream_id: &str) {}
  fn has_pending_artifact_reqs(&self) -> bool {
    false
  }
  fn wait_for_poll_wakeup(&self, dur: std::time::Duration) {
    std::thread::sleep(dur);
  }
}

pub struct NoRelay;

impl RelayPort for NoRelay {
  fn rooms(&self) -> Result<Vec<RoomInfo>, String> {
    Ok(vec![])
  }
  fn history(&self, _: &HistoryParams) -> Result<Vec<ChatMessage>, String> {
    Err("unknown room".into())
  }
  fn search(&self, _: &SearchParams) -> Result<Vec<ChatMessage>, String> {
    Ok(vec![])
  }
  fn send(&self, _: SendParams) -> Result<ChatMessage, String> {
    Err("chat sync is not set up".into())
  }
  fn owns(&self, _: &RoomRef) -> bool {
    false
  }
  fn trust_state(&self) -> Result<TrustState, String> {
    Ok(TrustState::default())
  }
  fn decide_join(&self, _: &str, _: bool) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn revoke(&self, _: &str) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn reset_identity(&self) -> Result<(), String> {
    Err("chat sync is not set up".into())
  }
  fn poll_once(&self) -> Result<Vec<ChatMessage>, String> {
    Ok(vec![])
  }
}
