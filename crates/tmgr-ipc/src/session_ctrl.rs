//! Versioned Manager Chat Session Control contract (`chat.session_ctrl.v1`),
//! shared by `tmgr-runner`, `tmgr-chat-relay`, Desktop (`src-tauri`), and Mobile.

use serde::{Deserialize, Serialize};

use crate::chat::{
    valid_question_id, validate_dialog_presence_proof, validate_resolve_dialog,
    DialogPresenceProof, RoomKind, RoomRef,
};

pub const SESSION_CTRL_V: u8 = 1;
pub const RELAY_REQ_KIND: &str = "session_ctrl_req";
pub const RELAY_RES_KIND: &str = "session_ctrl_res";
pub const MAX_RELAY_PAYLOAD_BYTES: usize = 8192;
pub const MAX_TTL_MS: u64 = 300_000;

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
    ResolveDialog,
    Rename,
    Interrupt,
    Resume,
    Restart,
    Fork,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionCtrlErrorCode {
    NotFound,
    Invalid,
    Limit,
    Forbidden,
    Expired,
    Stale,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_index: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dangerous_ack: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<DialogPresenceProof>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_sandbox: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bypass: Option<bool>,
    pub exp_ms: u64,
}

pub const MAX_SESSION_NAME_CHARS: usize = 64;

pub fn interrupt_agent(profile: &str) -> bool {
    matches!(
        profile,
        "claude-code" | "codex" | "opencode" | "agy" | "aider"
    )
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
        let has_dialog_fields =
            self.dialog_id.is_some() || self.option_index.is_some() || self.cancel.is_some();
        if self.op != SessionCtrlOp::Rename && self.name.is_some() {
            return Err("unexpected name field".into());
        }
        if self.op != SessionCtrlOp::ResolveDialog && self.dangerous_ack.is_some() {
            return Err("unexpected dangerous_ack field".into());
        }
        if self.op != SessionCtrlOp::ResolveDialog && self.presence.is_some() {
            return Err("unexpected presence field".into());
        }
        if !matches!(self.op, SessionCtrlOp::Resume | SessionCtrlOp::Restart)
            && (self.no_sandbox.is_some() || self.bypass.is_some())
        {
            return Err("unexpected no_sandbox or bypass field".into());
        }
        match self.op {
            SessionCtrlOp::Rename => {
                if self.room.kind != RoomKind::Session {
                    return Err("rename requires a session room".into());
                }
                if self.question_id.is_some() || has_dialog_fields {
                    return Err("unexpected extra fields for rename".into());
                }
                let Some(name) = self.name.as_deref() else {
                    return Err("rename requires name".into());
                };
                let n = name.chars().count();
                if n == 0 || n > MAX_SESSION_NAME_CHARS || name.chars().any(char::is_control) {
                    return Err("invalid session name".into());
                }
            }
            SessionCtrlOp::Stop | SessionCtrlOp::ForceStop => {
                if self.room.kind != RoomKind::Session {
                    return Err("stop requires a session room".into());
                }
                if self.question_id.is_some() || has_dialog_fields {
                    return Err("unexpected extra fields for stop".into());
                }
            }
            SessionCtrlOp::Interrupt => {
                if self.room.kind != RoomKind::Session {
                    return Err("interrupt requires a session room".into());
                }
                if self.question_id.is_some() || has_dialog_fields {
                    return Err("unexpected extra fields for interrupt".into());
                }
            }
            SessionCtrlOp::Resume
            | SessionCtrlOp::Restart
            | SessionCtrlOp::Fork
            | SessionCtrlOp::Close => {
                if self.room.kind != RoomKind::Session {
                    return Err("session lifecycle requires a session room".into());
                }
                if self.question_id.is_some() || has_dialog_fields {
                    return Err("unexpected extra fields for session lifecycle".into());
                }
            }
            SessionCtrlOp::DismissQuestion => {
                if has_dialog_fields {
                    return Err("unexpected dialog fields for dismiss_question".into());
                }
                let Some(qid) = self.question_id.as_deref() else {
                    return Err("dismiss_question requires question_id".into());
                };
                if !valid_question_id(qid) {
                    return Err("invalid question_id".into());
                }
            }
            SessionCtrlOp::DismissAllQuestions => {
                if self.question_id.is_some() || has_dialog_fields {
                    return Err("unexpected extra fields for dismiss_all_questions".into());
                }
            }
            SessionCtrlOp::ResolveDialog => {
                if self.room.kind != RoomKind::Session {
                    return Err("resolve_dialog requires a session room".into());
                }
                if self.question_id.is_some() {
                    return Err("unexpected question_id for resolve_dialog".into());
                }
                let Some(did) = self.dialog_id.as_deref() else {
                    return Err("resolve_dialog requires dialog_id".into());
                };
                validate_resolve_dialog(did, self.option_index, self.cancel)?;
                validate_dialog_presence_proof(self.presence.as_ref(), self.option_index)?;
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
    pub session: Option<String>,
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
            session: None,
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
            session: None,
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
            session: None,
            error: None,
        }
    }

    pub fn ok_resolve_dialog(req_id: impl Into<String>) -> Self {
        Self {
            v: SESSION_CTRL_V,
            req_id: req_id.into(),
            ok: true,
            exited: None,
            dismissed: None,
            session: None,
            error: None,
        }
    }

    pub fn ok_rename(req_id: impl Into<String>) -> Self {
        Self::ok_dismiss_question(req_id)
    }

    pub fn ok_interrupt(req_id: impl Into<String>) -> Self {
        Self::ok_dismiss_question(req_id)
    }

    pub fn ok_close(req_id: impl Into<String>) -> Self {
        Self::ok_dismiss_question(req_id)
    }

    pub fn ok_lifecycle(req_id: impl Into<String>, session: impl Into<String>) -> Self {
        Self {
            session: Some(session.into()),
            ..Self::ok_dismiss_question(req_id)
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
            session: None,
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
            if self.session.is_some() && (self.exited.is_some() || self.dismissed.is_some()) {
                return Err("ok response must not carry session with exited or dismissed".into());
            }
            if self.exited.is_some() && self.dismissed.is_some() {
                return Err("ok response must not carry both exited and dismissed".into());
            }
        } else if self.error.is_none()
            || self.exited.is_some()
            || self.dismissed.is_some()
            || self.session.is_some()
        {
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
            dialog_id: None,
            option_index: None,
            cancel: None,
            dangerous_ack: None,
            name: None,
            presence: None,
            no_sandbox: None,
            bypass: None,
            exp_ms: 1_800_000_015_000,
        };
        stop.validate().unwrap();
        let stop_json = serde_json::to_value(&stop).unwrap();
        assert!(stop_json.get("dialog_id").is_none());
        assert!(stop_json.get("option_index").is_none());
        assert!(stop_json.get("cancel").is_none());

        let bad_stop_cancel_false = SessionCtrlReq {
            cancel: Some(false),
            ..stop.clone()
        };
        assert!(bad_stop_cancel_false.validate().is_err());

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
            room: manager_room.clone(),
            op: SessionCtrlOp::DismissQuestion,
            question_id: Some("0123456789ab".into()),
            dialog_id: None,
            option_index: None,
            cancel: None,
            dangerous_ack: None,
            name: None,
            presence: None,
            no_sandbox: None,
            bypass: None,
            exp_ms: 1_800_000_015_000,
        };
        dismiss.validate().unwrap();

        let bad_dismiss = SessionCtrlReq {
            question_id: None,
            ..dismiss.clone()
        };
        assert!(bad_dismiss.validate().is_err());

        let resolve = SessionCtrlReq {
            v: SESSION_CTRL_V,
            req_id: req_id.clone(),
            room: session_room.clone(),
            op: SessionCtrlOp::ResolveDialog,
            question_id: None,
            dialog_id: Some("0123456789abcdef".into()),
            option_index: Some(0),
            cancel: None,
            dangerous_ack: None,
            name: None,
            presence: None,
            no_sandbox: None,
            bypass: None,
            exp_ms: 1_800_000_015_000,
        };
        resolve.validate().unwrap();
        SessionCtrlReq {
            dangerous_ack: Some(true),
            ..resolve.clone()
        }
        .validate()
        .unwrap();
        for req in [&stop, &dismiss] {
            assert!(SessionCtrlReq {
                dangerous_ack: Some(true),
                ..req.clone()
            }
            .validate()
            .is_err());
        }

        let resolve_cancel = SessionCtrlReq {
            option_index: None,
            cancel: Some(true),
            ..resolve.clone()
        };
        resolve_cancel.validate().unwrap();

        let proof = DialogPresenceProof {
            device_fp: "d".repeat(64),
            sig: "MEUCIQabc=".into(),
        };
        let with_proof = SessionCtrlReq {
            presence: Some(proof.clone()),
            ..resolve.clone()
        };
        with_proof.validate().unwrap();
        let wire = serde_json::to_value(&with_proof).unwrap();
        assert_eq!(wire["presence"]["device_fp"], "d".repeat(64));
        assert!(serde_json::to_value(&resolve)
            .unwrap()
            .get("presence")
            .is_none());
        assert!(SessionCtrlReq {
            presence: Some(proof.clone()),
            ..resolve_cancel.clone()
        }
        .validate()
        .is_err());
        for req in [&stop, &dismiss] {
            assert!(SessionCtrlReq {
                presence: Some(proof.clone()),
                ..req.clone()
            }
            .validate()
            .is_err());
        }

        assert!(SessionCtrlReq {
            room: manager_room.clone(),
            ..resolve.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlReq {
            cancel: Some(false),
            ..resolve.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlReq {
            option_index: None,
            cancel: Some(false),
            ..resolve.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlReq {
            option_index: Some(0),
            cancel: Some(true),
            ..resolve.clone()
        }
        .validate()
        .is_err());

        let rename = SessionCtrlReq {
            op: SessionCtrlOp::Rename,
            name: Some("Build box".into()),
            ..stop.clone()
        };
        rename.validate().unwrap();
        assert_eq!(serde_json::to_value(&rename).unwrap()["op"], "rename");
        assert_eq!(serde_json::to_value(&rename).unwrap()["name"], "Build box");

        let interrupt = SessionCtrlReq {
            op: SessionCtrlOp::Interrupt,
            ..stop.clone()
        };
        interrupt.validate().unwrap();
        assert_eq!(serde_json::to_value(&interrupt).unwrap()["op"], "interrupt");
        assert!(SessionCtrlReq {
            room: manager_room.clone(),
            ..interrupt.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlReq {
            name: Some("x".into()),
            ..interrupt.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlReq {
            dangerous_ack: Some(true),
            ..interrupt.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlReq {
            cancel: Some(true),
            ..interrupt.clone()
        }
        .validate()
        .is_err());
        assert!(serde_json::from_value::<SessionCtrlOp>(serde_json::json!("future_op")).is_err());
        for (op, wire) in [
            (SessionCtrlOp::Resume, "resume"),
            (SessionCtrlOp::Restart, "restart"),
            (SessionCtrlOp::Fork, "fork"),
            (SessionCtrlOp::Close, "close"),
        ] {
            let lifecycle = SessionCtrlReq { op, ..stop.clone() };
            lifecycle.validate().unwrap();
            assert_eq!(serde_json::to_value(&lifecycle).unwrap()["op"], wire);
            assert!(SessionCtrlReq {
                room: manager_room.clone(),
                ..lifecycle.clone()
            }
            .validate()
            .is_err());
            assert!(SessionCtrlReq {
                question_id: Some("q_aaaaaaaaaaaa".into()),
                ..lifecycle.clone()
            }
            .validate()
            .is_err());
            assert!(SessionCtrlReq {
                cancel: Some(true),
                ..lifecycle.clone()
            }
            .validate()
            .is_err());
            assert!(SessionCtrlReq {
                name: Some("x".into()),
                ..lifecycle.clone()
            }
            .validate()
            .is_err());
            assert!(SessionCtrlReq {
                dangerous_ack: Some(true),
                ..lifecycle.clone()
            }
            .validate()
            .is_err());
            let with_flags = SessionCtrlReq {
                no_sandbox: Some(true),
                bypass: Some(true),
                ..lifecycle.clone()
            };
            if matches!(op, SessionCtrlOp::Resume | SessionCtrlOp::Restart) {
                with_flags.validate().unwrap();
                let wire = serde_json::to_value(&with_flags).unwrap();
                assert_eq!(wire["no_sandbox"], true);
                assert_eq!(wire["bypass"], true);
            } else {
                assert!(with_flags.validate().is_err());
            }
        }
        let started = SessionCtrlRes::ok_lifecycle(&req_id, "s_newsession");
        started.validate().unwrap();
        assert_eq!(
            serde_json::to_value(&started).unwrap()["session"],
            "s_newsession"
        );
        assert!(serde_json::to_value(SessionCtrlRes::ok_close(&req_id))
            .unwrap()
            .get("session")
            .is_none());
        assert!(SessionCtrlRes {
            exited: Some(true),
            ..started.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlRes {
            ok: false,
            error: Some(SessionCtrlError {
                code: SessionCtrlErrorCode::Stale,
                message: "x".into()
            }),
            ..started
        }
        .validate()
        .is_err());
        assert!(interrupt_agent("claude-code"));
        assert!(!interrupt_agent("cursor-agent"));
        let rename_with = |f: &dyn Fn(&mut SessionCtrlReq)| {
            let mut r = rename.clone();
            f(&mut r);
            r.validate()
        };
        assert!(rename_with(&|r| r.name = None).is_err());
        assert!(rename_with(&|r| r.name = Some(String::new())).is_err());
        assert!(rename_with(&|r| r.name = Some("a\nb".into())).is_err());
        assert!(rename_with(&|r| r.name = Some("x".repeat(65))).is_err());
        rename_with(&|r| r.name = Some("x".repeat(64))).unwrap();
        assert!(rename_with(&|r| r.room = manager_room.clone()).is_err());
        assert!(rename_with(&|r| r.question_id = Some("0123456789ab".into())).is_err());
        assert!(rename_with(&|r| r.cancel = Some(true)).is_err());
        assert!(SessionCtrlReq {
            name: Some("x".into()),
            ..stop.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlReq {
            name: Some("x".into()),
            ..dismiss.clone()
        }
        .validate()
        .is_err());
        assert!(SessionCtrlReq {
            name: Some("x".into()),
            ..resolve.clone()
        }
        .validate()
        .is_err());

        let mut old = serde_json::to_value(&stop).unwrap();
        old.as_object_mut().unwrap().remove("name");
        let parsed: SessionCtrlReq = serde_json::from_value(old).unwrap();
        assert_eq!(parsed.name, None);
        parsed.validate().unwrap();

        SessionCtrlRes::ok_stop(&req_id, true).validate().unwrap();
        SessionCtrlRes::ok_dismiss_question(&req_id)
            .validate()
            .unwrap();
        SessionCtrlRes::ok_dismiss_all(&req_id, 3)
            .validate()
            .unwrap();
        SessionCtrlRes::ok_resolve_dialog(&req_id)
            .validate()
            .unwrap();
        SessionCtrlRes::err(&req_id, SessionCtrlErrorCode::Stale, "stale")
            .validate()
            .unwrap();
        SessionCtrlRes::err(&req_id, SessionCtrlErrorCode::Expired, "expired")
            .validate()
            .unwrap();
    }
}
