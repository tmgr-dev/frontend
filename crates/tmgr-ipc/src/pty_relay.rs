//! Versioned Manager Chat Remote Agent PTY contract (`chat.pty_relay.v1`),
//! shared by `tmgr-runner`, `tmgr-chat-relay`, Desktop (`src-tauri`), and Mobile.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chat::{RoomKind, RoomRef};

pub const PTY_RELAY_V: u8 = 1;
pub const RELAY_REQ_KIND: &str = "pty_req";
pub const RELAY_RES_KIND: &str = "pty_res";
pub const MAX_REQ_PAYLOAD_BYTES: usize = 16 * 1024;
pub const MAX_RES_PAYLOAD_BYTES: usize = 256 * 1024;
pub const MAX_INPUT_BYTES: usize = 4096;
pub const MAX_SCROLL: u32 = 1_000_000;
pub const MAX_TTL_MS: u64 = 60_000;
pub const MAX_UNACKED: u64 = 32;
pub const MIN_COLS: u16 = 1;
pub const MAX_COLS: u16 = 500;
pub const MIN_ROWS: u16 = 1;
pub const MAX_ROWS: u16 = 200;
pub const MAX_TEXT_CHARS: usize = 256;

pub fn clamp_size(cols: u16, rows: u16) -> (u16, u16) {
    (
        cols.clamp(MIN_COLS, MAX_COLS),
        rows.clamp(MIN_ROWS, MAX_ROWS),
    )
}

pub fn valid_stream_id(s: &str) -> bool {
    s.strip_prefix("pt_")
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn new_stream_id() -> String {
    let mut r = [0u8; 16];
    getrandom::fill(&mut r).expect("system random source");
    let mut s = String::with_capacity(35);
    s.push_str("pt_");
    for b in r {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn encode_input(bytes: &[u8]) -> Result<String, String> {
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
        return Err("invalid input size".into());
    }
    Ok(B64.encode(bytes))
}

pub fn decode_input(b64: &str) -> Result<Vec<u8>, String> {
    let max_b64 = MAX_INPUT_BYTES.div_ceil(3) * 4;
    if b64.is_empty() || b64.len() > max_b64 {
        return Err("invalid input encoding".into());
    }
    let bytes = B64
        .decode(b64)
        .map_err(|_| "invalid base64 input".to_owned())?;
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
        return Err("invalid decoded input size".into());
    }
    Ok(bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PtyRelayOp {
    Attach,
    Input,
    Resize,
    Scroll,
    Ack,
    Detach,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PtyRelayReq {
    pub v: u8,
    pub stream_id: String,
    pub op: PtyRelayOp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exp_ms: Option<u64>,
}

impl PtyRelayReq {
    pub fn attach(
        stream_id: impl Into<String>,
        room: RoomRef,
        cols: u16,
        rows: u16,
        exp_ms: u64,
    ) -> Self {
        let (cols, rows) = clamp_size(cols, rows);
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Attach,
            room: Some(room),
            cols: Some(cols),
            rows: Some(rows),
            data_b64: None,
            offset: None,
            seq: None,
            exp_ms: Some(exp_ms),
        }
    }

    pub fn input(stream_id: impl Into<String>, data_b64: String) -> Self {
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Input,
            room: None,
            cols: None,
            rows: None,
            data_b64: Some(data_b64),
            offset: None,
            seq: None,
            exp_ms: None,
        }
    }

    pub fn resize(stream_id: impl Into<String>, cols: u16, rows: u16) -> Self {
        let (cols, rows) = clamp_size(cols, rows);
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Resize,
            room: None,
            cols: Some(cols),
            rows: Some(rows),
            data_b64: None,
            offset: None,
            seq: None,
            exp_ms: None,
        }
    }

    pub fn scroll(stream_id: impl Into<String>, offset: u32) -> Self {
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Scroll,
            room: None,
            cols: None,
            rows: None,
            data_b64: None,
            offset: Some(offset.min(MAX_SCROLL)),
            seq: None,
            exp_ms: None,
        }
    }

    pub fn ack(stream_id: impl Into<String>, seq: u64) -> Self {
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Ack,
            room: None,
            cols: None,
            rows: None,
            data_b64: None,
            offset: None,
            seq: Some(seq),
            exp_ms: None,
        }
    }

    pub fn detach(stream_id: impl Into<String>) -> Self {
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Detach,
            room: None,
            cols: None,
            rows: None,
            data_b64: None,
            offset: None,
            seq: None,
            exp_ms: None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.v != PTY_RELAY_V {
            return Err("unsupported pty relay version".into());
        }
        if !valid_stream_id(&self.stream_id) {
            return Err("invalid pty stream id".into());
        }
        match self.op {
            PtyRelayOp::Attach => {
                let Some(room) = &self.room else {
                    return Err("attach requires room".into());
                };
                match room.kind {
                    RoomKind::Session => room.validate()?,
                    RoomKind::Manager => {
                        if !crate::chat::valid_token(&room.machine) {
                            return Err(
                                "room.machine must be 1 to 64 characters of A-Za-z0-9._-".into()
                            );
                        }
                        if let Some(session) = room.session.as_deref() {
                            if !crate::chat::valid_token(session) {
                                return Err("invalid manager session id".into());
                            }
                        }
                    }
                }
                let Some(cols) = self.cols else {
                    return Err("attach requires cols".into());
                };
                let Some(rows) = self.rows else {
                    return Err("attach requires rows".into());
                };
                if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows)
                {
                    return Err("invalid terminal size".into());
                }
                if self.exp_ms.is_none_or(|e| e == 0) {
                    return Err("attach requires exp_ms".into());
                }
                if self.data_b64.is_some() || self.offset.is_some() || self.seq.is_some() {
                    return Err("unexpected fields for attach".into());
                }
            }
            PtyRelayOp::Input => {
                let Some(data) = self.data_b64.as_deref() else {
                    return Err("input requires data_b64".into());
                };
                decode_input(data)?;
                if self.room.is_some()
                    || self.cols.is_some()
                    || self.rows.is_some()
                    || self.offset.is_some()
                    || self.seq.is_some()
                    || self.exp_ms.is_some()
                {
                    return Err("unexpected fields for input".into());
                }
            }
            PtyRelayOp::Resize => {
                let Some(cols) = self.cols else {
                    return Err("resize requires cols".into());
                };
                let Some(rows) = self.rows else {
                    return Err("resize requires rows".into());
                };
                if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows)
                {
                    return Err("invalid terminal size".into());
                }
                if self.room.is_some()
                    || self.data_b64.is_some()
                    || self.offset.is_some()
                    || self.seq.is_some()
                    || self.exp_ms.is_some()
                {
                    return Err("unexpected fields for resize".into());
                }
            }
            PtyRelayOp::Scroll => {
                let Some(offset) = self.offset else {
                    return Err("scroll requires offset".into());
                };
                if offset > MAX_SCROLL {
                    return Err("scroll offset too large".into());
                }
                if self.room.is_some()
                    || self.cols.is_some()
                    || self.rows.is_some()
                    || self.data_b64.is_some()
                    || self.seq.is_some()
                    || self.exp_ms.is_some()
                {
                    return Err("unexpected fields for scroll".into());
                }
            }
            PtyRelayOp::Ack => {
                if self.seq.is_none() {
                    return Err("ack requires seq".into());
                }
                if self.room.is_some()
                    || self.cols.is_some()
                    || self.rows.is_some()
                    || self.data_b64.is_some()
                    || self.offset.is_some()
                    || self.exp_ms.is_some()
                {
                    return Err("unexpected fields for ack".into());
                }
            }
            PtyRelayOp::Detach => {
                if self.room.is_some()
                    || self.cols.is_some()
                    || self.rows.is_some()
                    || self.data_b64.is_some()
                    || self.offset.is_some()
                    || self.seq.is_some()
                    || self.exp_ms.is_some()
                {
                    return Err("unexpected fields for detach".into());
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PtyRelayErrorCode {
    NotFound,
    Forbidden,
    Invalid,
    Limit,
    Expired,
    NotAttached,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PtyRelayError {
    pub code: PtyRelayErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PtyRelayRes {
    Attached {
        v: u8,
        stream_id: String,
        session: String,
        name: String,
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<crate::api::TaskRef>,
    },
    Screen {
        v: u8,
        stream_id: String,
        seq: u64,
        push: Value,
    },
    State {
        v: u8,
        stream_id: String,
        state: String,
    },
    Closed {
        v: u8,
        stream_id: String,
        reason: String,
    },
    Error {
        v: u8,
        stream_id: String,
        error: PtyRelayError,
    },
}

fn valid_short_text(s: &str) -> bool {
    let n = s.chars().count();
    n <= MAX_TEXT_CHARS && !s.chars().any(char::is_control)
}

fn valid_state(s: &str) -> bool {
    matches!(
        s,
        "starting" | "working" | "waiting" | "blocked" | "idle" | "exited" | "unknown"
    )
}

impl PtyRelayRes {
    pub fn stream_id(&self) -> &str {
        match self {
            Self::Attached { stream_id, .. }
            | Self::Screen { stream_id, .. }
            | Self::State { stream_id, .. }
            | Self::Closed { stream_id, .. }
            | Self::Error { stream_id, .. } => stream_id,
        }
    }

    pub fn version(&self) -> u8 {
        match self {
            Self::Attached { v, .. }
            | Self::Screen { v, .. }
            | Self::State { v, .. }
            | Self::Closed { v, .. }
            | Self::Error { v, .. } => *v,
        }
    }

    pub fn err(
        stream_id: impl Into<String>,
        code: PtyRelayErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self::Error {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            error: PtyRelayError {
                code,
                message: message.into(),
            },
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version() != PTY_RELAY_V {
            return Err("unsupported pty relay response version".into());
        }
        if !valid_stream_id(self.stream_id()) {
            return Err("invalid pty stream id".into());
        }
        match self {
            Self::Attached {
                session,
                name,
                state,
                ..
            } => {
                if session.is_empty() || session.len() > 128 || !valid_short_text(name) {
                    return Err("invalid attached metadata".into());
                }
                if !valid_state(state) {
                    return Err("invalid attached state".into());
                }
            }
            Self::Screen { seq, push, .. } => {
                if *seq == 0 || !push.is_object() {
                    return Err("invalid screen frame".into());
                }
            }
            Self::State { state, .. } => {
                if !valid_state(state) {
                    return Err("invalid state value".into());
                }
            }
            Self::Closed { reason, .. } => {
                if reason.is_empty() || !valid_short_text(reason) {
                    return Err("invalid closed reason".into());
                }
            }
            Self::Error { error, .. } => {
                if error.message.is_empty() || !valid_short_text(&error.message) {
                    return Err("invalid error message".into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_room() -> RoomRef {
        RoomRef {
            kind: RoomKind::Session,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: Some("sess-123".into()),
        }
    }

    #[test]
    fn stream_id_round_trips_and_rejects_bad_ids() {
        let id = new_stream_id();
        assert!(valid_stream_id(&id));
        assert!(!valid_stream_id("sc_0123456789abcdef0123456789abcdef"));
        assert!(!valid_stream_id("pt_0123"));
        assert!(!valid_stream_id("pt_0123456789ABCDEF0123456789abcdef"));
    }

    #[test]
    fn attach_and_control_requests_validate() {
        let sid = new_stream_id();
        let attach = PtyRelayReq::attach(&sid, sample_room(), 120, 40, 1_800_000_000_000);
        assert!(attach.validate().is_ok());

        let mut mgr_room = attach.clone();
        mgr_room.room = Some(RoomRef {
            kind: RoomKind::Manager,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: None,
        });
        assert!(mgr_room.validate().is_ok());

        let mut mgr_with_sid = attach.clone();
        mgr_with_sid.room = Some(RoomRef {
            kind: RoomKind::Manager,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: Some("s_mgr123".into()),
        });
        assert!(mgr_with_sid.validate().is_ok());

        let mut bad_mgr_sid = attach.clone();
        bad_mgr_sid.room = Some(RoomRef {
            kind: RoomKind::Manager,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: Some("bad session!".into()),
        });
        assert!(bad_mgr_sid.validate().is_err());

        let mut bad_mgr_machine = attach.clone();
        bad_mgr_machine.room = Some(RoomRef {
            kind: RoomKind::Manager,
            machine: "".into(),
            session: None,
        });
        assert!(bad_mgr_machine.validate().is_err());

        let mut bad_session_room = attach.clone();
        bad_session_room.room = Some(RoomRef {
            kind: RoomKind::Session,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: None,
        });
        assert!(bad_session_room.validate().is_err());

        let input = PtyRelayReq::input(&sid, encode_input(b"hello\r").unwrap());
        assert!(input.validate().is_ok());
        assert_eq!(
            decode_input(input.data_b64.as_deref().unwrap()).unwrap(),
            b"hello\r"
        );

        assert!(PtyRelayReq::resize(&sid, 80, 24).validate().is_ok());
        assert!(PtyRelayReq::scroll(&sid, 12).validate().is_ok());
        assert!(PtyRelayReq::ack(&sid, 3).validate().is_ok());
        assert!(PtyRelayReq::detach(&sid).validate().is_ok());
    }

    #[test]
    fn oversized_or_malformed_input_is_rejected() {
        assert!(encode_input(&[]).is_err());
        assert!(encode_input(&vec![b'a'; MAX_INPUT_BYTES + 1]).is_err());
        assert!(decode_input("not valid base64!!!").is_err());
    }

    #[test]
    fn responses_round_trip_and_validate() {
        let sid = new_stream_id();
        let attached = PtyRelayRes::Attached {
            v: PTY_RELAY_V,
            stream_id: sid.clone(),
            session: "sess-123".into(),
            name: "TMGR-AGY".into(),
            state: "working".into(),
            task: Some(crate::api::TaskRef {
                workspace_id: 1,
                task_id: 42,
            }),
        };
        let encoded = serde_json::to_value(&attached).unwrap();
        let decoded: PtyRelayRes = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, attached);
        assert!(decoded.validate().is_ok());

        let screen = PtyRelayRes::Screen {
            v: PTY_RELAY_V,
            stream_id: sid.clone(),
            seq: 1,
            push: json!({"full": true}),
        };
        assert!(screen.validate().is_ok());

        let err = PtyRelayRes::err(&sid, PtyRelayErrorCode::Forbidden, "not allowed");
        assert!(err.validate().is_ok());
    }
}
