use super::*;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use tmgr_chat_relay::engine::SessionCtrlReqSink;
use tmgr_ipc::chat::RoomKind;
use tmgr_ipc::session_ctrl::{
    SessionCtrlErrorCode, SessionCtrlOp, SessionCtrlReq, SessionCtrlRes, MAX_RELAY_PAYLOAD_BYTES,
    MAX_TTL_MS,
};
use tmgr_spawn_auth::{PermitSenderKind, TrustStatus, TrustView};

const INBOX_MAX: usize = 32;
const RATE_LIMIT_PER_MIN: usize = 30;
const RATE_WINDOW_MS: u64 = 60_000;
const STOP_WAIT_MS: u64 = 2_000;
const STOP_POLL_MS: u64 = 50;

struct Item {
    device: String,
    fp: String,
    payload: Value,
}

pub(super) struct SessionCtrlReqInbox {
    tx: SyncSender<Item>,
}

impl SessionCtrlReqSink for SessionCtrlReqInbox {
    fn deliver_session_ctrl_req(
        &self,
        from_device: &str,
        from_fp: &str,
        _msg_id: &str,
        payload: Value,
    ) {
        let _ = self.tx.try_send(Item {
            device: from_device.to_owned(),
            fp: from_fp.to_owned(),
            payload,
        });
    }
}

impl Runner {
    pub(super) fn start_session_ctrl_intake(self: &Arc<Self>) -> Arc<SessionCtrlReqInbox> {
        let (tx, rx) = mpsc::sync_channel::<Item>(INBOX_MAX);
        let rt = self.clone();
        let _ = thread::Builder::new()
            .name("session-ctrl-intake".into())
            .spawn(move || {
                let mut rates: HashMap<String, VecDeque<u64>> = HashMap::new();
                while !rt.stop.load(Ordering::SeqCst) {
                    match rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(item) => rt.process_session_ctrl_req(&item, &mut rates, now_ms()),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        Arc::new(SessionCtrlReqInbox { tx })
    }

    fn authorize_session_ctrl_sender(&self, device: &str, fp: &str) -> bool {
        let Some((auth, _)) = self.permit_ids() else {
            return false;
        };
        if auth.trust_view().status(device, fp) != TrustStatus::Trusted {
            return false;
        }
        matches!(
            auth.permit_sender_kind(device, fp),
            Some(PermitSenderKind::Desktop | PermitSenderKind::Mobile)
        ) || self.chat.relay_owners().iter().any(|id| id == device)
    }

    fn process_session_ctrl_req(
        &self,
        item: &Item,
        rates: &mut HashMap<String, VecDeque<u64>>,
        now: u64,
    ) {
        let Ok(req) = serde_json::from_value::<SessionCtrlReq>(item.payload.clone()) else {
            return;
        };
        if req.validate().is_err() {
            return;
        }
        if !self.authorize_session_ctrl_sender(&item.device, &item.fp) {
            let reply = SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Forbidden,
                "sender is not an authorized owner device",
            );
            self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
            return;
        }
        if now > req.exp_ms || req.exp_ms > now.saturating_add(MAX_TTL_MS) {
            let reply = SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Expired,
                "session control request expired or exceeds max ttl",
            );
            self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
            return;
        }
        let sender_bucket = rates.entry(item.device.clone()).or_default();
        while sender_bucket
            .front()
            .is_some_and(|t| now.saturating_sub(*t) >= RATE_WINDOW_MS)
        {
            sender_bucket.pop_front();
        }
        if sender_bucket.len() >= RATE_LIMIT_PER_MIN {
            let reply = SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Limit,
                "too many session control requests; try again shortly",
            );
            self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
            return;
        }
        sender_bucket.push_back(now);

        if !self.authorize_session_ctrl_sender(&item.device, &item.fp) {
            let reply = SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Forbidden,
                "sender is no longer an authorized owner device",
            );
            self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
            return;
        }
        let reply = self.execute_session_ctrl_rpc(&req, now);
        if reply.ok {
            self.chat.wake_rooms_sync();
        }
        self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
    }

    fn send_session_ctrl_reply(&self, device: &str, fp: &str, reply: &SessionCtrlRes) {
        let mut val = serde_json::to_value(reply).unwrap_or_else(|_| {
            serde_json::to_value(SessionCtrlRes::err(
                &reply.req_id,
                SessionCtrlErrorCode::Internal,
                "failed to encode session control response",
            ))
            .unwrap()
        });
        if serde_json::to_vec(&val).map_or(true, |v| v.len() > MAX_RELAY_PAYLOAD_BYTES) {
            val = serde_json::to_value(SessionCtrlRes::err(
                &reply.req_id,
                SessionCtrlErrorCode::Limit,
                "session control response exceeds relay size limit",
            ))
            .unwrap();
        }
        if let Err(e) = self.chat.send_session_ctrl_res(device, fp, &val) {
            log(&format!(
                "session control relay: response delivery failed: {e}"
            ));
        }
    }

    fn wait_session_exit(&self, session: &Session, max_ms: u64, exp_ms: u64) -> bool {
        let deadline = Instant::now() + Duration::from_millis(max_ms);
        while !self.stop.load(Ordering::SeqCst) {
            if session.is_exited() {
                return true;
            }
            if Instant::now() >= deadline || now_ms() > exp_ms {
                return session.is_exited();
            }
            thread::sleep(Duration::from_millis(STOP_POLL_MS));
        }
        session.is_exited()
    }

    fn execute_session_ctrl_rpc(&self, req: &SessionCtrlReq, now: u64) -> SessionCtrlRes {
        if req.room.machine != self.chat.machine() {
            return SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Forbidden,
                "room belongs to another machine",
            );
        }
        match req.op {
            SessionCtrlOp::Stop | SessionCtrlOp::ForceStop => {
                if req.room.kind != RoomKind::Session {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Forbidden,
                        "only agent sessions can be stopped remotely",
                    );
                }
                let Some(session_id) = req.room.session.as_deref() else {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Invalid,
                        "missing session id",
                    );
                };
                let Some(session) = self.session(session_id) else {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::NotFound,
                        "session not found",
                    );
                };
                if session.info().manager {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Forbidden,
                        "manager session cannot be stopped remotely",
                    );
                }
                if session.is_exited() {
                    return SessionCtrlRes::ok_stop(&req.req_id, true);
                }
                if req.op == SessionCtrlOp::ForceStop {
                    self.signal_session(&session, libc::SIGKILL, None);
                    let exited = self.wait_session_exit(&session, STOP_WAIT_MS, req.exp_ms);
                    return SessionCtrlRes::ok_stop(&req.req_id, exited);
                }
                self.signal_session(&session, libc::SIGINT, None);
                if self.wait_session_exit(&session, STOP_WAIT_MS, req.exp_ms) {
                    return SessionCtrlRes::ok_stop(&req.req_id, true);
                }
                if now_ms() > req.exp_ms {
                    return SessionCtrlRes::ok_stop(&req.req_id, session.is_exited());
                }
                self.signal_session(&session, libc::SIGTERM, None);
                let exited = self.wait_session_exit(&session, STOP_WAIT_MS, req.exp_ms);
                SessionCtrlRes::ok_stop(&req.req_id, exited)
            }
            SessionCtrlOp::DismissQuestion => {
                let Some(question_id) = req.question_id.as_deref() else {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Invalid,
                        "missing question_id",
                    );
                };
                let session_id = match self.question_session_id(&req.room) {
                    Ok(id) => id,
                    Err(e) => {
                        return SessionCtrlRes::err(
                            &req.req_id,
                            SessionCtrlErrorCode::NotFound,
                            e.msg,
                        );
                    }
                };
                match self.chat.questions_store().ignore_if_open_in_session(
                    &session_id,
                    question_id,
                    now / 1000,
                ) {
                    Ok(true) => SessionCtrlRes::ok_dismiss_question(&req.req_id),
                    Ok(false) => SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::NotFound,
                        "question not found in session",
                    ),
                    Err(e) => SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Internal,
                        format!("cannot save question mark: {e}"),
                    ),
                }
            }
            SessionCtrlOp::DismissAllQuestions => {
                let session_id = match self.question_session_id(&req.room) {
                    Ok(id) => id,
                    Err(e) => {
                        return SessionCtrlRes::err(
                            &req.req_id,
                            SessionCtrlErrorCode::NotFound,
                            e.msg,
                        );
                    }
                };
                match self
                    .chat
                    .questions_store()
                    .ignore_all_open(Some(&session_id), now / 1000)
                {
                    Ok(dismissed) => SessionCtrlRes::ok_dismiss_all(
                        &req.req_id,
                        dismissed.min(u32::MAX as usize) as u32,
                    ),
                    Err(e) => SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Internal,
                        format!("cannot save question marks: {e}"),
                    ),
                }
            }
            SessionCtrlOp::ResolveDialog => {
                if req.room.kind != RoomKind::Session {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Forbidden,
                        "interactive dialog resolution requires a session room",
                    );
                }
                let Some(session_id) = req.room.session.as_deref() else {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Invalid,
                        "missing session id",
                    );
                };
                let Some(dialog_id) = req.dialog_id.as_deref() else {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Invalid,
                        "missing dialog_id",
                    );
                };
                let Some(session) = self.session(session_id) else {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::NotFound,
                        "session not found",
                    );
                };
                match session.resolve_dialog(
                    dialog_id,
                    req.option_index,
                    req.cancel,
                    Some(req.exp_ms),
                    super::chat_api::REMOTE_CLIENT,
                ) {
                    Ok(()) => SessionCtrlRes::ok_resolve_dialog(&req.req_id),
                    Err(ResolveDialogErr::Expired) => SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Expired,
                        "session control request expired",
                    ),
                    Err(ResolveDialogErr::Stale(msg)) => {
                        SessionCtrlRes::err(&req.req_id, SessionCtrlErrorCode::Stale, msg)
                    }
                    Err(ResolveDialogErr::Busy(msg)) => {
                        SessionCtrlRes::err(&req.req_id, SessionCtrlErrorCode::Limit, msg)
                    }
                    Err(ResolveDialogErr::Invalid(msg)) => {
                        SessionCtrlRes::err(&req.req_id, SessionCtrlErrorCode::Invalid, msg)
                    }
                }
            }
        }
    }
}
