use std::collections::HashMap;
use std::sync::Mutex;

use tmgr_ipc::chat::{ChatMessage, PollAnswer, SecretCap};

use super::blob::BlobPart;
use crate::api::Request;
use crate::rooms::RoomsIndex;
use crate::trust::SpawnKey;
use tmgr_spawn_auth::{PermitSenderKind, SignedPermit, SignedSpawn, SignedSwitch};

pub trait Transport: Send + Sync {
    fn call(&self, req: &Request, device_token: Option<&str>) -> Result<String, String>;

    fn ensure_push(&self, _device_token: &str) {}

    fn push_connected(&self) -> bool {
        false
    }

    fn take_pushed_inbox(&self) -> Option<crate::api::Inbox> {
        None
    }

    fn take_needs_drain(&self) -> bool {
        false
    }

    fn wait_push(&self, _timeout: std::time::Duration, _stop: &dyn Fn() -> bool) -> Option<bool> {
        None
    }

    fn supports_ephemeral(&self) -> bool {
        false
    }

    fn try_send_ephemeral(&self, _to: &str, _body: &str) -> bool {
        false
    }

    fn take_ephemeral(&self) -> Option<crate::api::EphemeralFrame> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Identity,
    State,
    Log,
}

impl Slot {
    pub fn name(self) -> &'static str {
        match self {
            Slot::Identity => "identity",
            Slot::State => "state",
            Slot::Log => "log",
        }
    }

    pub const ALL: [Slot; 3] = [Slot::Identity, Slot::State, Slot::Log];
}

pub trait KeyStore: Send + Sync {
    fn load(&self, slot: Slot) -> Result<Option<String>, String>;
    fn save(&self, slot: Slot, value: &str) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

#[derive(Default)]
pub struct MemKeyStore(Mutex<HashMap<Slot, String>>);

impl KeyStore for MemKeyStore {
    fn load(&self, slot: Slot) -> Result<Option<String>, String> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&slot)
            .cloned())
    }

    fn save(&self, slot: Slot, value: &str) -> Result<(), String> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(slot, value.to_owned());
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clear();
        Ok(())
    }
}

pub trait ChatSink: Send + Sync {
    fn deliver(
        &self,
        from_device: &str,
        from_kind: Option<&str>,
        msg: ChatMessage,
    ) -> Result<(), String>;

    fn accepts_owner_input(&self, _from_kind: Option<&str>) -> bool {
        false
    }

    fn deliver_blob(&self, _from_device: &str, _part: BlobPart) -> Result<(), String> {
        Ok(())
    }

    /// The capability must be persisted only in a device-protected vault, never chat history.
    /// Default drops unsupported capabilities so older sinks do not stall their relay cursor;
    /// vault-capable sinks override this and return Err on transient vault failures to keep
    /// the packet unacked.
    fn deliver_secret_cap(
        &self,
        _from_device: &str,
        _from_fp: &str,
        _cap: SecretCap,
    ) -> Result<(), String> {
        Ok(())
    }

    fn dropped(&self, _reason: &'static str) {}

    fn dropped_foreign_owner_chat(
        &self,
        _from_device: &str,
        _from_kind: Option<&str>,
        _msg_id: &str,
        _room: &tmgr_ipc::chat::RoomRef,
    ) {
    }

    fn skipped_full(&self, _device_id: &str, _kind: &str) {}
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
pub trait RpcSink: Send + Sync {
    fn deliver_rpc(
        &self,
        from_device: &str,
        from_fp: &str,
        kind: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only persist or enqueue and never call back into the engine.
/// The statement is already verified against the sender's pinned keys.
pub trait SpawnKeySink: Send + Sync {
    fn deliver_spawnkey(
        &self,
        from_device: &str,
        from_fp: &str,
        sign_pub_b64: &str,
        kex_pub_b64: &str,
        key: &SpawnKey,
    );
}

/// Runs under the engine lock: implementations must only persist or enqueue and never call back into the engine.
/// The sender is a trusted, joined, non-revoked device other than ourselves and `signed.device_fp == from_fp`;
/// the signature itself is not checked here.
pub trait SpawnOkSink: Send + Sync {
    fn deliver_spawnok(&self, from_device: &str, from_fp: &str, signed: &SignedSpawn);
}

/// Runs under the engine lock: implementations must only persist or enqueue and never call back into the engine.
/// Only a runner engine calls this. The sender is a trusted, joined, non-revoked device other than ourselves,
/// pinned as exactly `desktop` or `mobile` (`kind`), and `signed.device_fp == from_fp`;
/// `sign_pub_b64` is the sender's relay signing key as stored. The signature itself is not checked here.
pub trait PermitOkSink: Send + Sync {
    fn deliver_permitok(
        &self,
        from_device: &str,
        from_fp: &str,
        kind: PermitSenderKind,
        sign_pub_b64: &str,
        label: &str,
        signed: &SignedPermit,
    );

    fn deliver_permit_refresh(
        &self,
        from_device: &str,
        from_fp: &str,
        kind: PermitSenderKind,
        card_id: &str,
        nonce: &str,
    );
}

/// Called under the relay engine lock. Implementations may only enqueue.
/// Sender is a joined, trusted, non-revoked owner mobile device and the
/// envelope fingerprint matches `signed.device_fp`. The P-256 command signature
/// has not been checked yet.
pub trait SwitchOkSink: Send + Sync {
    fn deliver_switchok(&self, from_device: &str, from_fp: &str, signed: &SignedSwitch);
}

/// Runs under the engine lock: implementations must only enqueue and never call back into the engine.
/// Only a runner engine calls this. The sender is a trusted, joined, non-revoked device other than ourselves,
/// without a pending revoke, pinned as exactly `desktop` or `mobile` (`kind`). The answer is unsigned and
/// only shape-checked by serde; the card, the indexes and the answer text are checked by the receiver.
pub trait PollSink: Send + Sync {
    fn deliver_poll(
        &self,
        from_device: &str,
        from_fp: &str,
        kind: PermitSenderKind,
        answer: &PollAnswer,
    );
}

/// Runs under the engine lock: implementations must only persist or enqueue and never call back into the engine.
/// The sender is a trusted, joined, non-revoked device other than ourselves, pinned as a phone or desktop.
pub trait ActivitySubSink: Send + Sync {
    fn deliver_activity_on(&self, from_device: &str, on: bool);
    fn deliver_rooms_resync(&self, _from_device: &str) {}
}

/// Runs under the engine lock: implementations must only persist or enqueue and never call back into the engine.
pub trait RoomsSink: Send + Sync {
    fn deliver_rooms(&self, from_device: &str, index: RoomsIndex);
}

/// The sender is a trusted, joined device; only non-runner engines receive receipts.
pub trait ReceiptSink: Send + Sync {
    fn deliver_receipt(&self, from_device: &str, id: &str, state: &str, reason: Option<&str>);
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only a runner engine calls this. The sender is a trusted, joined, non-revoked owner device (`desktop`, `mobile`, or `terminal`).
pub trait ArtifactReqSink: Send + Sync {
    fn deliver_artifact_req(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only non-runner engines call this. The sender is a trusted, joined, non-revoked `runner`.
pub trait ArtifactResSink: Send + Sync {
    fn deliver_artifact_res(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only a runner engine calls this. The sender is a trusted, joined, non-revoked owner device (`desktop`, `mobile`, or `terminal`).
pub trait SessionCtrlReqSink: Send + Sync {
    fn deliver_session_ctrl_req(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only non-runner engines call this. The sender is a trusted, joined, non-revoked `runner`.
pub trait SessionCtrlResSink: Send + Sync {
    fn deliver_session_ctrl_res(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only a runner engine calls this. The sender is a trusted, joined, non-revoked owner device (`desktop`, `mobile`, or `terminal`).
pub trait FolderReqSink: Send + Sync {
    fn deliver_folder_req(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only non-runner engines call this. The sender is a trusted, joined, non-revoked `runner`.
pub trait FolderResSink: Send + Sync {
    fn deliver_folder_res(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only a runner engine calls this. The sender is a trusted, joined, non-revoked owner device
/// pinned as exactly `desktop` or `mobile` (`kind`) — never `terminal`, `runner`, or unpinned.
pub trait PtyReqSink: Send + Sync {
    fn deliver_pty_req(
        &self,
        from_device: &str,
        from_fp: &str,
        kind: PermitSenderKind,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only desktop/mobile engines call this. The sender is a trusted, joined, non-revoked `runner`.
pub trait PtyResSink: Send + Sync {
    fn deliver_pty_res(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only a runner engine calls this. The sender is a trusted, joined, non-revoked owner device (`desktop`, `mobile`, or `terminal`).
pub trait FsReqSink: Send + Sync {
    fn deliver_fs_req(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}

/// Runs under the engine lock: implementations must only enqueue (try_send) and never call back into the engine.
/// Only non-runner engines call this. The sender is a trusted, joined, non-revoked `runner`.
pub trait FsResSink: Send + Sync {
    fn deliver_fs_res(
        &self,
        from_device: &str,
        from_fp: &str,
        msg_id: &str,
        payload: serde_json::Value,
    );
}
