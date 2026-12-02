//! Versioned Manager Chat Session Control contract (`chat.session_ctrl.v1`),
//! shared by `tmgr-runner`, `tmgr-chat-relay`, Desktop (`src-tauri`), and Mobile.

use serde::{Deserialize, Serialize};

use crate::chat::{valid_question_id, RoomKind, RoomRef};

pub const SESSION_CTRL_V: u8 = 1;
pub const RELAY_REQ_KIND: &str = "session_ctrl_req";
pub const RELAY_RES_KIND: &str = "session_ctrl_res";
pub const MAX_RELAY_PAYLOAD_BYTES: usize = 8192;
pub const MAX_TTL_MS: u64 = 60_000;

pub fn valid_session_ctrl_req_id(s: &str) -> bool {
    s.strip_prefix("sc_")
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn new_session_ctrl_req_id() -> String {
    let mut r = [0u8; 16];
    getrandom::fill(&mut r).expect("system random source");
    let mut s = String::with_capacity(35);
    s.push_str("sc_");
    for b in r {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionCtrlOp {
    Stop,
    ForceStop,
    DismissQuestion,
    DismissAllQuestions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionCtrlErrorCode {
    NotFound,
    Invalid,
    Limit,
    Forbidden,
    Expired,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCtrlError {
    pub code: SessionCtrlErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCtrlReq {
    pub v: u8,
    pub req_id: String,
    pub room: RoomRef,
    pub op: SessionCtrlOp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_id: Option<String>,
    pub exp_ms: u64,
}

impl SessionCtrlReq {
    pub fn validate(&self) -> Result<(), String> {
        if self.v != SESSION_CTRL_V {
            return Err("unsupported session control version".into());
        }
        if !valid_session_ctrl_req_id(&self.req_id) {
            return Err("invalid session control req_id".into());
        }
        if self.exp_ms == 0 {
            return Err("invalid session control expiry".into());
        }
        self.room.validate()?;
        match self.op {
            SessionCtrlOp::Stop | SessionCtrlOp::ForceStop => {
                if self.room.kind != RoomKind::Session {
                    return Err("stop requires a session room".into());
                }
                if self.question_id.is_some() {
                    return Err("unexpected question_id for stop".into());
                }
            }
            SessionCtrlOp::DismissQuestion => {
                let Some(qid) = self.question_id.as_deref() else {
                    return Err("dismiss_question requires question_id".into());
                };
                if !valid_question_id(qid) {
                    return Err("invalid question_id".into());
                }
            }
            SessionCtrlOp::DismissAllQuestions => {
                if self.question_id.is_some() {
                    return Err("unexpected question_id for dismiss_all_questions".into());
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCtrlRes {
    pub v: u8,
    pub req_id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exited: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<SessionCtrlError>,
}

impl SessionCtrlRes {
    pub fn ok_stop(req_id: impl Into<String>, exited: bool) -> Self {
        Self {
            v: SESSION_CTRL_V,
            req_id: req_id.into(),
            ok: true,
            exited: Some(exited),
            dismissed: None,
            error: None,
        }
    }

    pub fn ok_dismiss_question(req_id: impl Into<String>) -> Self {
        Self {
            v: SESSION_CTRL_V,
            req_id: req_id.into(),
            ok: true,
            exited: None,
            dismissed: None,
            error: None,
        }
    }

    pub fn ok_dismiss_all(req_id: impl Into<String>, dismissed: u32) -> Self {
        Self {
            v: SESSION_CTRL_V,
            req_id: req_id.into(),
            ok: true,
            exited: None,
            dismissed: Some(dismissed),
            error: None,
        }
    }

    pub fn err(
        req_id: impl Into<String>,
        code: SessionCtrlErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            v: SESSION_CTRL_V,
            req_id: req_id.into(),
            ok: false,
            exited: None,
            dismissed: None,
            error: Some(SessionCtrlError {
                code,
                message: message.into(),
            }),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.v != SESSION_CTRL_V {
            return Err("unsupported session control response version".into());
        }
        if !valid_session_ctrl_req_id(&self.req_id) {
            return Err("invalid session control req_id".into());
        }
        if self.ok {
            if self.error.is_some() {
                return Err("ok response must not carry error".into());
            }
            if self.exited.is_some() && self.dismissed.is_some() {
                return Err("ok response must not carry both exited and dismissed".into());
            }
        } else if self.error.is_none() || self.exited.is_some() || self.dismissed.is_some() {
            return Err("error response must carry error only".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_and_res_validate_and_reject_bad_shapes() {
        let req_id = new_session_ctrl_req_id();
        assert!(valid_session_ctrl_req_id(&req_id));

        let session_room = RoomRef::session("mx_0123456789abcdef", "s_abcdefghij");
        let manager_room = RoomRef::manager("mx_0123456789abcdef");

        let stop = SessionCtrlReq {
            v: SESSION_CTRL_V,
            req_id: req_id.clone(),
            room: session_room.clone(),
            op: SessionCtrlOp::Stop,
            question_id: None,
            exp_ms: 1_800_000_015_000,
        };
        stop.validate().unwrap();

        let bad_stop_manager = SessionCtrlReq {
            room: manager_room.clone(),
            ..stop.clone()
        };
        assert!(bad_stop_manager.validate().is_err());

        let bad_stop_exp = SessionCtrlReq {
            exp_ms: 0,
            ..stop.clone()
        };
        assert!(bad_stop_exp.validate().is_err());

        let dismiss = SessionCtrlReq {
            v: SESSION_CTRL_V,
            req_id: req_id.clone(),
            room: manager_room,
            op: SessionCtrlOp::DismissQuestion,
            question_id: Some("0123456789ab".into()),
            exp_ms: 1_800_000_015_000,
        };
        dismiss.validate().unwrap();

        let bad_dismiss = SessionCtrlReq {
            question_id: None,
            ..dismiss.clone()
        };
        assert!(bad_dismiss.validate().is_err());

        SessionCtrlRes::ok_stop(&req_id, true).validate().unwrap();
        SessionCtrlRes::ok_dismiss_question(&req_id)
            .validate()
            .unwrap();
        SessionCtrlRes::ok_dismiss_all(&req_id, 3)
            .validate()
            .unwrap();
        SessionCtrlRes::err(&req_id, SessionCtrlErrorCode::Expired, "expired")
            .validate()
            .unwrap();
    }
}
