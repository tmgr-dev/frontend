use super::lifecycle::{Lifecycle, LifecycleOpts};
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
const CLOCK_SKEW_GRACE_MS: u64 = 60_000;
const SEEN_REQ_MAX: usize = 2048;
const MAX_LIFECYCLE_WORKERS: usize = 4;
const STOP_WAIT_MS: u64 = 2_000;
const STOP_POLL_MS: u64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeenInsert {
    Inserted,
    Duplicate,
    Full,
}

#[derive(Default)]
struct SeenReqs {
    order: VecDeque<((String, String), u64)>,
    set: std::collections::HashSet<(String, String)>,
}

impl SeenReqs {
    fn prune(&mut self, now: u64) {
        let retention = MAX_TTL_MS.saturating_add(CLOCK_SKEW_GRACE_MS);
        while self
            .order
            .front()
            .is_some_and(|(_, seen_at)| now.saturating_sub(*seen_at) > retention)
        {
            if let Some((key, _)) = self.order.pop_front() {
                self.set.remove(&key);
            }
        }
    }

    fn contains(&self, device: &str, req_id: &str) -> bool {
        self.set.contains(&(device.to_owned(), req_id.to_owned()))
    }

    fn try_insert(&mut self, device: &str, req_id: &str, now: u64) -> SeenInsert {
        self.prune(now);
        let key = (device.to_owned(), req_id.to_owned());
        if self.set.contains(&key) {
            return SeenInsert::Duplicate;
        }
        if self.set.len() >= SEEN_REQ_MAX {
            return SeenInsert::Full;
        }
        self.set.insert(key.clone());
        self.order.push_back((key, now));
        SeenInsert::Inserted
    }
}

struct WorkerSlot(Arc<AtomicUsize>);

impl WorkerSlot {
    fn take(count: &Arc<AtomicUsize>) -> Option<Self> {
        let taken = count.fetch_add(1, Ordering::AcqRel) < MAX_LIFECYCLE_WORKERS;
        let slot = Self(count.clone());
        taken.then_some(slot)
    }
}

impl Drop for WorkerSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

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
                let mut seen_reqs = SeenReqs::default();
                while !rt.stop.load(Ordering::SeqCst) {
                    match rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(item) => {
                            rt.process_session_ctrl_req(&item, &mut rates, &mut seen_reqs, now_ms())
                        }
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
        self: &Arc<Self>,
        item: &Item,
        rates: &mut HashMap<String, VecDeque<u64>>,
        seen_reqs: &mut SeenReqs,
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
        if now.saturating_sub(CLOCK_SKEW_GRACE_MS) > req.exp_ms
            || req.exp_ms > now.saturating_add(MAX_TTL_MS)
        {
            let reply = SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Expired,
                "session control request expired or exceeds max ttl",
            );
            self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
            return;
        }
        seen_reqs.prune(now);
        if seen_reqs.contains(&item.device, &req.req_id) {
            let reply = SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Stale,
                "duplicate session control request",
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
        if !self.authorize_session_ctrl_sender(&item.device, &item.fp) {
            let reply = SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Forbidden,
                "sender is no longer an authorized owner device",
            );
            self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
            return;
        }
        match seen_reqs.try_insert(&item.device, &req.req_id, now) {
            SeenInsert::Inserted => {}
            SeenInsert::Duplicate => {
                let reply = SessionCtrlRes::err(
                    &req.req_id,
                    SessionCtrlErrorCode::Stale,
                    "duplicate session control request",
                );
                self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
                return;
            }
            SeenInsert::Full => {
                let reply = SessionCtrlRes::err(
                    &req.req_id,
                    SessionCtrlErrorCode::Limit,
                    "too many session control requests; try again shortly",
                );
                self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
                return;
            }
        }
        sender_bucket.push_back(now);
        let kind = self
            .permit_ids()
            .and_then(|(auth, _)| auth.permit_sender_kind(&item.device, &item.fp));
        if matches!(
            req.op,
            SessionCtrlOp::Resume | SessionCtrlOp::Restart | SessionCtrlOp::Fork
        ) {
            let rt = self.clone();
            let (device, fp, req_id) = (item.device.clone(), item.fp.clone(), req.req_id.clone());
            let Some(slot) = WorkerSlot::take(&self.lifecycle_workers) else {
                let reply = SessionCtrlRes::err(
                    &req_id,
                    SessionCtrlErrorCode::Limit,
                    "too many session control requests in progress; try again shortly",
                );
                self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
                return;
            };
            let spawned = thread::Builder::new()
                .name("session-ctrl-lifecycle".into())
                .spawn(move || {
                    let _slot = slot;
                    rt.reply_session_ctrl(&req, now, kind, &device, &fp)
                });
            if spawned.is_err() {
                let reply = SessionCtrlRes::err(
                    &req_id,
                    SessionCtrlErrorCode::Internal,
                    "could not start the session control worker",
                );
                self.send_session_ctrl_reply(&item.device, &item.fp, &reply);
            }
            return;
        }
        self.reply_session_ctrl(&req, now, kind, &item.device, &item.fp);
    }

    fn reply_session_ctrl(
        self: &Arc<Self>,
        req: &SessionCtrlReq,
        now: u64,
        kind: Option<PermitSenderKind>,
        device: &str,
        fp: &str,
    ) {
        let actor = remote_actor(kind, device);
        let reply = self.execute_session_ctrl_rpc_as(req, now, kind, Some(fp), &actor);
        if reply.ok {
            self.chat.wake_rooms_sync();
        }
        self.send_session_ctrl_reply(device, fp, &reply);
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

    pub(super) fn wait_session_exit(&self, session: &Session, max_ms: u64, exp_ms: u64) -> bool {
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

    pub(super) fn stop_ladder_as(
        &self,
        session: &Session,
        exp_ms: u64,
        actor: &str,
        reason: &str,
    ) -> bool {
        self.signal_session_as(session, libc::SIGINT, actor, reason, None);
        if self.wait_session_exit(session, STOP_WAIT_MS, exp_ms) {
            return true;
        }
        if now_ms() > exp_ms {
            return session.is_exited();
        }
        self.signal_session_as(session, libc::SIGTERM, actor, reason, None);
        self.wait_session_exit(session, STOP_WAIT_MS, exp_ms)
    }

    #[cfg(test)]
    pub(super) fn execute_session_ctrl_rpc(
        self: &Arc<Self>,
        req: &SessionCtrlReq,
        now: u64,
        kind: Option<PermitSenderKind>,
        sender_fp: Option<&str>,
    ) -> SessionCtrlRes {
        let actor = remote_actor(kind, "");
        self.execute_session_ctrl_rpc_as(req, now, kind, sender_fp, &actor)
    }

    fn execute_session_ctrl_rpc_as(
        self: &Arc<Self>,
        req: &SessionCtrlReq,
        now: u64,
        kind: Option<PermitSenderKind>,
        sender_fp: Option<&str>,
        actor: &str,
    ) -> SessionCtrlRes {
        if req.room.machine != self.chat.machine() {
            return SessionCtrlRes::err(
                &req.req_id,
                SessionCtrlErrorCode::Forbidden,
                "room belongs to another machine",
            );
        }
        let effective_exp_ms = req.exp_ms.saturating_add(CLOCK_SKEW_GRACE_MS);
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
                    self.signal_session_as(&session, libc::SIGKILL, actor, "force-stop", None);
                    let exited = self.wait_session_exit(&session, STOP_WAIT_MS, effective_exp_ms);
                    return SessionCtrlRes::ok_stop(&req.req_id, exited);
                }
                let exited = self.stop_ladder_as(&session, effective_exp_ms, actor, "user-stop");
                SessionCtrlRes::ok_stop(&req.req_id, exited)
            }
            SessionCtrlOp::Interrupt => {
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
                        "manager session cannot be interrupted remotely",
                    );
                }
                match session.interrupt_turn(chat_api::REMOTE_CLIENT) {
                    Ok(()) => SessionCtrlRes::ok_interrupt(&req.req_id),
                    Err(e) => {
                        let code = match &e.code {
                            ErrorCode::NotFound => SessionCtrlErrorCode::NotFound,
                            ErrorCode::Busy => SessionCtrlErrorCode::Limit,
                            ErrorCode::Other(c) if c == "conflict" => SessionCtrlErrorCode::Stale,
                            _ => SessionCtrlErrorCode::Invalid,
                        };
                        SessionCtrlRes::err(&req.req_id, code, e.msg)
                    }
                }
            }
            SessionCtrlOp::Resume
            | SessionCtrlOp::Restart
            | SessionCtrlOp::Fork
            | SessionCtrlOp::Close => {
                let op = match req.op {
                    SessionCtrlOp::Resume => Lifecycle::Resume,
                    SessionCtrlOp::Restart => Lifecycle::Restart,
                    SessionCtrlOp::Fork => Lifecycle::Fork,
                    _ => Lifecycle::Close,
                };
                let opts = LifecycleOpts {
                    no_sandbox: req.no_sandbox.unwrap_or(false),
                    bypass: req.bypass.unwrap_or(false),
                };
                match self.run_lifecycle_as(&req.room, op, opts, effective_exp_ms, actor) {
                    Ok(Some(session)) => SessionCtrlRes::ok_lifecycle(&req.req_id, session),
                    Ok(None) => SessionCtrlRes::ok_close(&req.req_id),
                    Err(e) => {
                        let code = match &e.code {
                            ErrorCode::NotFound => SessionCtrlErrorCode::NotFound,
                            ErrorCode::Forbidden => SessionCtrlErrorCode::Forbidden,
                            ErrorCode::Busy => SessionCtrlErrorCode::Stale,
                            ErrorCode::Other(c) if c == "conflict" => SessionCtrlErrorCode::Stale,
                            _ => SessionCtrlErrorCode::Invalid,
                        };
                        SessionCtrlRes::err(&req.req_id, code, e.msg)
                    }
                }
            }
            SessionCtrlOp::Rename => {
                let Some(session_id) = req.room.session.as_deref() else {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Invalid,
                        "missing session id",
                    );
                };
                let Some(name) = req.name.as_deref() else {
                    return SessionCtrlRes::err(
                        &req.req_id,
                        SessionCtrlErrorCode::Invalid,
                        "missing name",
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
                        "manager session cannot be renamed remotely",
                    );
                }
                match self.rename(session_id, name) {
                    Ok(()) => SessionCtrlRes::ok_rename(&req.req_id),
                    Err(e) => {
                        let code = if e.code == ErrorCode::NotFound {
                            SessionCtrlErrorCode::NotFound
                        } else {
                            SessionCtrlErrorCode::Invalid
                        };
                        SessionCtrlRes::err(&req.req_id, code, e.msg)
                    }
                }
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
                let sender = DialogSender::remote(kind, req.dangerous_ack == Some(true));
                let policy = if sender == DialogSender::RemoteDesktop {
                    self.desktop_policy()
                } else {
                    DesktopPolicy::Safe
                };
                let check = if sender == DialogSender::RemoteDesktop
                    && policy == DesktopPolicy::Presence
                {
                    self.dialog_presence_check(req.presence.clone(), sender_fp.map(str::to_owned))
                } else {
                    None
                };
                match session.resolve_dialog(
                    dialog_id,
                    req.option_index,
                    req.cancel,
                    Some(effective_exp_ms),
                    sender,
                    policy,
                    check.as_ref(),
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
                    Err(ResolveDialogErr::Forbidden(msg)) => {
                        if check.is_some() {
                            self.chat.wake_rooms_sync();
                        }
                        SessionCtrlRes::err(&req.req_id, SessionCtrlErrorCode::Forbidden, msg)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::manager::tests::{add_meta, runner};
    use serde_json::json;
    use tmgr_ipc::chat::RoomRef;
    use tmgr_ipc::session_ctrl::new_session_ctrl_req_id;

    fn rig() -> (tempfile::TempDir, Arc<Runner>) {
        let t = tempfile::Builder::new()
            .prefix("scr")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        add_meta(&rt, t.path(), "s_aaaaaaaaaa", json!({"manager": true}));
        add_meta(&rt, t.path(), "s_bbbbbbbbbb", json!({"name": "alpha"}));
        add_meta(&rt, t.path(), "s_cccccccccc", json!({"name": "beta"}));
        (t, rt)
    }

    fn rename_req(rt: &Runner, session: &str, name: &str) -> SessionCtrlReq {
        SessionCtrlReq {
            v: 1,
            req_id: new_session_ctrl_req_id(),
            room: RoomRef::session(rt.chat.machine(), session),
            op: SessionCtrlOp::Rename,
            question_id: None,
            dialog_id: None,
            option_index: None,
            cancel: None,
            dangerous_ack: None,
            name: Some(name.into()),
            presence: None,
            no_sandbox: None,
            bypass: None,
            exp_ms: now_ms() + 10_000,
        }
    }

    fn name_of(rt: &Runner, id: &str) -> String {
        rt.session(id).unwrap().info().name
    }

    #[test]
    fn rename_request_renames_the_session() {
        let (_t, rt) = rig();
        let req = rename_req(&rt, "s_bbbbbbbbbb", "Build box");
        req.validate().unwrap();
        let res =
            rt.execute_session_ctrl_rpc(&req, now_ms(), Some(PermitSenderKind::Desktop), None);
        res.validate().unwrap();
        assert!(res.ok, "{res:?}");
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "Build box");
        let again =
            rt.execute_session_ctrl_rpc(&req, now_ms(), Some(PermitSenderKind::Desktop), None);
        assert!(again.ok);
    }

    #[test]
    fn rename_request_refuses_a_duplicate_name_and_a_missing_session() {
        let (_t, rt) = rig();
        let res = rt.execute_session_ctrl_rpc(
            &rename_req(&rt, "s_bbbbbbbbbb", "beta"),
            now_ms(),
            Some(PermitSenderKind::Desktop),
            None,
        );
        assert!(!res.ok);
        let e = res.error.unwrap();
        assert_eq!(e.code, SessionCtrlErrorCode::Invalid);
        assert!(e.message.contains("already named"), "{}", e.message);
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "alpha");
        let res = rt.execute_session_ctrl_rpc(
            &rename_req(&rt, "s_zzzzzzzzzz", "x"),
            now_ms(),
            Some(PermitSenderKind::Desktop),
            None,
        );
        assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::NotFound);
    }

    #[test]
    fn rename_request_refuses_the_manager_session() {
        let (_t, rt) = rig();
        let before = name_of(&rt, "s_aaaaaaaaaa");
        let res = rt.execute_session_ctrl_rpc(
            &rename_req(&rt, "s_aaaaaaaaaa", "Other"),
            now_ms(),
            Some(PermitSenderKind::Desktop),
            None,
        );
        assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::Forbidden);
        assert_eq!(name_of(&rt, "s_aaaaaaaaaa"), before);
    }

    #[test]
    fn rename_request_collides_with_the_plain_name_after_policy_cleaning() {
        let (_t, rt) = rig();
        let res = rt.execute_session_ctrl_rpc(
            &rename_req(&rt, "s_bbbbbbbbbb", "Manager"),
            now_ms(),
            Some(PermitSenderKind::Desktop),
            None,
        );
        assert!(res.ok);
        let res = rt.execute_session_ctrl_rpc(
            &rename_req(&rt, "s_cccccccccc", "Manager\u{e0041}"),
            now_ms(),
            Some(PermitSenderKind::Desktop),
            None,
        );
        assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::Invalid);
        assert_eq!(name_of(&rt, "s_cccccccccc"), "beta");
        let res = rt.execute_session_ctrl_rpc(
            &rename_req(&rt, "s_cccccccccc", "Other\u{e0041}"),
            now_ms(),
            Some(PermitSenderKind::Desktop),
            None,
        );
        assert!(res.ok);
        assert_eq!(name_of(&rt, "s_cccccccccc"), "Other");
    }

    fn interrupt_req(rt: &Runner, session: &str) -> SessionCtrlReq {
        SessionCtrlReq {
            op: SessionCtrlOp::Interrupt,
            name: None,
            ..rename_req(rt, session, "x")
        }
    }

    #[test]
    fn interrupt_request_is_refused_like_stop_for_manager_missing_and_exited_sessions() {
        let (_t, rt) = rig();
        let kind = Some(PermitSenderKind::Mobile);
        let res =
            rt.execute_session_ctrl_rpc(&interrupt_req(&rt, "s_aaaaaaaaaa"), now_ms(), kind, None);
        assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::Forbidden);
        let res =
            rt.execute_session_ctrl_rpc(&interrupt_req(&rt, "s_zzzzzzzzzz"), now_ms(), kind, None);
        assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::NotFound);
        let res =
            rt.execute_session_ctrl_rpc(&interrupt_req(&rt, "s_bbbbbbbbbb"), now_ms(), kind, None);
        assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::Stale);
        let mut other = interrupt_req(&rt, "s_bbbbbbbbbb");
        other.room = RoomRef::session("mx_0123456789abcdef", "s_bbbbbbbbbb");
        let res = rt.execute_session_ctrl_rpc(&other, now_ms(), kind, None);
        assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::Forbidden);
    }

    #[test]
    fn interrupt_request_from_an_untrusted_sender_is_forbidden() {
        let (t, rt) = rig();
        let replies = gated(
            &rt,
            t.path(),
            TrustStatus::Revoked,
            Some(PermitSenderKind::Mobile),
        );
        let item = Item {
            device: "dev_a".into(),
            fp: "fp".into(),
            payload: serde_json::to_value(interrupt_req(&rt, "s_bbbbbbbbbb")).unwrap(),
        };
        rt.process_session_ctrl_req(
            &item,
            &mut HashMap::new(),
            &mut SeenReqs::default(),
            now_ms(),
        );
        let got = lock(&replies).clone();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["ok"], false);
        assert_eq!(got[0]["error"]["code"], "forbidden");
    }

    fn lifecycle_req(rt: &Runner, session: &str, op: SessionCtrlOp) -> SessionCtrlReq {
        SessionCtrlReq {
            op,
            name: None,
            ..rename_req(rt, session, "x")
        }
    }

    const LIFECYCLE_OPS: [SessionCtrlOp; 4] = [
        SessionCtrlOp::Resume,
        SessionCtrlOp::Restart,
        SessionCtrlOp::Fork,
        SessionCtrlOp::Close,
    ];

    #[test]
    fn lifecycle_requests_are_refused_for_the_manager_a_missing_session_and_another_machine() {
        let (_t, rt) = rig();
        let kind = Some(PermitSenderKind::Mobile);
        for op in LIFECYCLE_OPS {
            let res = rt.execute_session_ctrl_rpc(
                &lifecycle_req(&rt, "s_aaaaaaaaaa", op),
                now_ms(),
                kind,
                None,
            );
            assert_eq!(
                res.error.unwrap().code,
                SessionCtrlErrorCode::Forbidden,
                "{op:?}"
            );
            let res = rt.execute_session_ctrl_rpc(
                &lifecycle_req(&rt, "s_zzzzzzzzzz", op),
                now_ms(),
                kind,
                None,
            );
            assert_eq!(
                res.error.unwrap().code,
                SessionCtrlErrorCode::NotFound,
                "{op:?}"
            );
            let mut other = lifecycle_req(&rt, "s_bbbbbbbbbb", op);
            other.room = RoomRef::session("mx_0123456789abcdef", "s_bbbbbbbbbb");
            let res = rt.execute_session_ctrl_rpc(&other, now_ms(), kind, None);
            assert_eq!(
                res.error.unwrap().code,
                SessionCtrlErrorCode::Forbidden,
                "{op:?}"
            );
        }
        assert!(rt.session("s_aaaaaaaaaa").is_some());
        assert!(rt.session("s_bbbbbbbbbb").is_some());
    }

    #[test]
    fn lifecycle_is_refused_for_shell_link_and_profileless_sessions() {
        let (t, rt) = rig();
        add_meta(&rt, t.path(), "s_ffffffffff", json!({"kind": "shell"}));
        add_meta(
            &rt,
            t.path(),
            "s_gggggggggg",
            json!({"origin": {"link": "l", "generation": 1}}),
        );
        add_meta(&rt, t.path(), "s_hhhhhhhhhh", json!({"profile": null}));
        let kind = Some(PermitSenderKind::Mobile);
        for id in ["s_ffffffffff", "s_gggggggggg", "s_hhhhhhhhhh"] {
            rt.session(id).unwrap().mark_revoked_with(None);
            for op in LIFECYCLE_OPS {
                let res =
                    rt.execute_session_ctrl_rpc(&lifecycle_req(&rt, id, op), now_ms(), kind, None);
                assert_eq!(
                    res.error.unwrap().code,
                    SessionCtrlErrorCode::Forbidden,
                    "{id} {op:?}"
                );
                assert!(rt.session(id).is_some(), "{id} {op:?}");
            }
        }
    }

    #[test]
    fn worker_slots_are_capped_and_released_on_drop() {
        let count = Arc::new(AtomicUsize::new(0));
        let held: Vec<_> = (0..MAX_LIFECYCLE_WORKERS)
            .map(|_| WorkerSlot::take(&count).unwrap())
            .collect();
        assert!(WorkerSlot::take(&count).is_none());
        drop(held);
        assert_eq!(count.load(Ordering::Acquire), 0);
        assert!(WorkerSlot::take(&count).is_some());
        assert_eq!(count.load(Ordering::Acquire), 0);
    }

    #[test]
    fn close_removes_an_exited_session_and_refuses_a_running_one() {
        let (_t, rt) = rig();
        let kind = Some(PermitSenderKind::Mobile);
        let (_d, live, _rx) = crate::daemon::tests::lone_session_for("claude-code", 120, 40);
        lock(&live.inner).meta.id = "s_dddddddddd".into();
        lock(&rt.sessions).insert("s_dddddddddd".into(), live);

        let res = rt.execute_session_ctrl_rpc(
            &lifecycle_req(&rt, "s_dddddddddd", SessionCtrlOp::Close),
            now_ms(),
            kind,
            None,
        );
        let err = res.error.unwrap();
        assert_eq!(err.code, SessionCtrlErrorCode::Forbidden);
        assert!(
            err.message.contains("Stop the chat first"),
            "{}",
            err.message
        );
        assert!(rt.session("s_dddddddddd").is_some());
        let res = rt.execute_session_ctrl_rpc(
            &lifecycle_req(&rt, "s_dddddddddd", SessionCtrlOp::Resume),
            now_ms(),
            kind,
            None,
        );
        assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::Stale);

        rt.session("s_bbbbbbbbbb").unwrap().mark_revoked_with(None);
        let res = rt.execute_session_ctrl_rpc(
            &lifecycle_req(&rt, "s_bbbbbbbbbb", SessionCtrlOp::Close),
            now_ms(),
            kind,
            None,
        );
        res.validate().unwrap();
        assert!(res.ok, "{res:?}");
        assert!(res.session.is_none());
        assert!(rt.session("s_bbbbbbbbbb").is_none());
        assert!(rt.session("s_cccccccccc").is_some());
    }

    #[test]
    fn fork_is_refused_for_other_agents_and_unknown_conversations_and_answers_from_a_worker() {
        let (t, rt) = rig();
        add_meta(
            &rt,
            t.path(),
            "s_eeeeeeeeee",
            json!({"profile": "opencode"}),
        );
        let kind = Some(PermitSenderKind::Mobile);
        let res = rt.execute_session_ctrl_rpc(
            &lifecycle_req(&rt, "s_eeeeeeeeee", SessionCtrlOp::Fork),
            now_ms(),
            kind,
            None,
        );
        let err = res.error.unwrap();
        assert_eq!(err.code, SessionCtrlErrorCode::Forbidden);
        assert!(
            err.message.contains("Claude Code or Codex"),
            "{}",
            err.message
        );

        let replies = gated(&rt, t.path(), TrustStatus::Trusted, kind);
        let item = Item {
            device: "dev_a".into(),
            fp: "fp".into(),
            payload: serde_json::to_value(lifecycle_req(&rt, "s_bbbbbbbbbb", SessionCtrlOp::Fork))
                .unwrap(),
        };
        rt.process_session_ctrl_req(
            &item,
            &mut HashMap::new(),
            &mut SeenReqs::default(),
            now_ms(),
        );
        let end = Instant::now() + Duration::from_secs(10);
        while lock(&replies).is_empty() && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        let got = lock(&replies).clone();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0]["ok"], false);
        assert_eq!(got[0]["error"]["code"], "not_found");
    }

    struct Gate(Mutex<TrustStatus>, Option<PermitSenderKind>);

    impl crate::spawnauth::TrustSource for Gate {
        fn status(&self, _: &str, _: &str) -> TrustStatus {
            *lock(&self.0)
        }

        fn permit_sender_kind(&self, _: &str, _: &str) -> Option<PermitSenderKind> {
            (*lock(&self.0) == TrustStatus::Trusted)
                .then_some(self.1)
                .flatten()
        }
    }

    fn gated(
        rt: &Arc<Runner>,
        dir: &Path,
        status: TrustStatus,
        kind: Option<PermitSenderKind>,
    ) -> Arc<Mutex<Vec<Value>>> {
        let identity = crate::spawnauth::Identity::new(
            "00000000-0000-4000-8000-0000000000aa",
            rt.chat.machine(),
            &"b".repeat(64),
        )
        .unwrap();
        let gate = Arc::new(Gate(Mutex::new(status), kind));
        let auth =
            Arc::new(crate::spawnauth::SpawnAuth::open(&dir.join("sa"), identity, gate).unwrap());
        *lock(&rt.spawn_gate.fixed) = Some(auth);
        let replies = Arc::new(Mutex::new(Vec::new()));
        let sink = replies.clone();
        rt.chat
            .set_session_ctrl_res_sink(Some(Arc::new(move |_, _, v| {
                lock(&sink).push(v.clone());
                Ok(())
            })));
        replies
    }

    fn send(rt: &Arc<Runner>, name: &str, session: &str) {
        let item = Item {
            device: "dev_a".into(),
            fp: "fp".into(),
            payload: serde_json::to_value(rename_req(rt, session, name)).unwrap(),
        };
        rt.process_session_ctrl_req(
            &item,
            &mut HashMap::new(),
            &mut SeenReqs::default(),
            now_ms(),
        );
    }

    #[test]
    fn rename_request_from_a_trusted_desktop_renames_and_marks_the_name_user_set() {
        let (t, rt) = rig();
        let replies = gated(
            &rt,
            t.path(),
            TrustStatus::Trusted,
            Some(PermitSenderKind::Desktop),
        );
        send(&rt, "Build box", "s_bbbbbbbbbb");
        let got = lock(&replies).clone();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["ok"], true, "{got:?}");
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "Build box");
        assert!(
            lock(&rt.session("s_bbbbbbbbbb").unwrap().inner)
                .meta
                .name_user
        );
    }

    #[test]
    fn rename_request_from_an_untrusted_sender_is_forbidden_and_changes_nothing() {
        let (t, rt) = rig();
        let replies = gated(
            &rt,
            t.path(),
            TrustStatus::Revoked,
            Some(PermitSenderKind::Desktop),
        );
        send(&rt, "Hijacked", "s_bbbbbbbbbb");
        let got = lock(&replies).clone();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["error"]["code"], "forbidden", "{got:?}");
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "alpha");
    }

    #[test]
    fn rename_request_from_a_trusted_sender_of_a_forbidden_kind_is_refused() {
        let (t, rt) = rig();
        let replies = gated(&rt, t.path(), TrustStatus::Trusted, None);
        send(&rt, "Hijacked", "s_bbbbbbbbbb");
        let got = lock(&replies).clone();
        assert_eq!(got[0]["error"]["code"], "forbidden", "{got:?}");
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "alpha");
    }

    #[test]
    fn clock_skew_within_tolerance_succeeds_while_expired_and_replayed_requests_are_rejected() {
        let (t, rt) = rig();
        let replies = gated(
            &rt,
            t.path(),
            TrustStatus::Trusted,
            Some(PermitSenderKind::Mobile),
        );
        let mut rates = HashMap::new();
        let mut seen = SeenReqs::default();
        let now = now_ms();

        let mut send_req = |req: &SessionCtrlReq| {
            let item = Item {
                device: "dev_mobile".into(),
                fp: "fp".into(),
                payload: serde_json::to_value(req).unwrap(),
            };
            rt.process_session_ctrl_req(&item, &mut rates, &mut seen, now);
        };

        let mut ahead = rename_req(&rt, "s_bbbbbbbbbb", "Ahead box");
        ahead.exp_ms = now + 75_000;
        send_req(&ahead);
        assert_eq!(lock(&replies).last().unwrap()["ok"], true);
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "Ahead box");

        let mut behind = rename_req(&rt, "s_bbbbbbbbbb", "Behind box");
        behind.exp_ms = now.saturating_sub(30_000);
        send_req(&behind);
        assert_eq!(lock(&replies).last().unwrap()["ok"], true);
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "Behind box");

        let mut replay = ahead.clone();
        replay.name = Some("Replayed box".into());
        send_req(&replay);
        assert_eq!(lock(&replies).last().unwrap()["ok"], false);
        assert_eq!(lock(&replies).last().unwrap()["error"]["code"], "stale");
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "Behind box");

        let mut expired_past = rename_req(&rt, "s_bbbbbbbbbb", "Old box");
        expired_past.exp_ms = now.saturating_sub(CLOCK_SKEW_GRACE_MS + 1_000);
        send_req(&expired_past);
        assert_eq!(lock(&replies).last().unwrap()["ok"], false);
        assert_eq!(lock(&replies).last().unwrap()["error"]["code"], "expired");

        let mut too_far = rename_req(&rt, "s_bbbbbbbbbb", "Future box");
        too_far.exp_ms = now + MAX_TTL_MS + 1_000;
        send_req(&too_far);
        assert_eq!(lock(&replies).last().unwrap()["ok"], false);
        assert_eq!(lock(&replies).last().unwrap()["error"]["code"], "expired");
        assert_eq!(name_of(&rt, "s_bbbbbbbbbb"), "Behind box");
    }

    #[test]
    fn seen_reqs_never_evicts_unexpired_ids_and_untrusted_sender_cannot_poison() {
        let mut seen = SeenReqs::default();
        let t0 = 1_800_000_000_000;
        for i in 0..SEEN_REQ_MAX {
            assert_eq!(
                seen.try_insert("dev_a", &format!("sc_{i:032x}"), t0),
                SeenInsert::Inserted
            );
        }
        assert_eq!(
            seen.try_insert("dev_a", "sc_ffffffffffffffffffffffffffffffff", t0 + 1_000),
            SeenInsert::Full
        );
        assert_eq!(
            seen.try_insert("dev_a", &format!("sc_{:032x}", 0), t0 + 1_000),
            SeenInsert::Duplicate
        );
        let after_window = t0 + MAX_TTL_MS + CLOCK_SKEW_GRACE_MS + 1;
        assert_eq!(
            seen.try_insert("dev_a", "sc_ffffffffffffffffffffffffffffffff", after_window),
            SeenInsert::Inserted
        );
        assert_eq!(
            seen.try_insert("dev_b", "sc_ffffffffffffffffffffffffffffffff", after_window),
            SeenInsert::Inserted
        );

        let (t, rt) = rig();
        let replies = gated(
            &rt,
            t.path(),
            TrustStatus::Revoked,
            Some(PermitSenderKind::Mobile),
        );
        let mut rates = HashMap::new();
        let mut req_seen = SeenReqs::default();
        let req = rename_req(&rt, "s_bbbbbbbbbb", "Legit box");
        let item = Item {
            device: "dev_mobile".into(),
            fp: "fp".into(),
            payload: serde_json::to_value(&req).unwrap(),
        };
        let now = now_ms();
        rt.process_session_ctrl_req(&item, &mut rates, &mut req_seen, now);
        assert_eq!(lock(&replies).last().unwrap()["error"]["code"], "forbidden");
        assert!(!req_seen.contains("dev_mobile", &req.req_id));
    }

    mod presence_wiring {
        use super::*;
        use crate::spawnauth::testutil::{fp_of, presence_offer, secret, spawn_fp, USER};
        use p256::ecdsa::signature::Signer;
        use p256::ecdsa::Signature;
        use std::os::unix::net::UnixStream;
        use tmgr_ipc::chat::{DialogPresenceProof, ResolveDialogParams};
        use tmgr_ipc::session_ctrl::SessionCtrlOp;
        use tmgr_spawn_auth::{b64_encode, dialog_presence_signed_string, DialogPresenceRecord};

        const SID: &str = "s_dddddddddd";
        const DANGEROUS: &str =
            include_str!("../../profiles/screens/claude-bash-subagent-warning-approval.txt");

        struct World {
            _t: tempfile::TempDir,
            rt: Arc<Runner>,
            rx: mpsc::Receiver<Frame>,
            fp: String,
        }

        fn world() -> World {
            let (t, rt) = rig();
            add_meta(
                &rt,
                t.path(),
                SID,
                json!({"name": "dialog", "cols": 160, "rows": 40}),
            );
            std::fs::create_dir_all(&rt.cfg.dir).unwrap();
            std::fs::write(
                rt.cfg.dir.join("permit.toml"),
                "desktop_may_answer = \"presence\"\n",
            )
            .unwrap();
            std::fs::set_permissions(
                rt.cfg.dir.join("permit.toml"),
                std::os::unix::fs::PermissionsExt::from_mode(0o600),
            )
            .unwrap();
            let identity =
                crate::spawnauth::Identity::new(USER, rt.chat.machine(), &"b".repeat(64)).unwrap();
            let gate = Arc::new(Gate(
                Mutex::new(TrustStatus::Trusted),
                Some(PermitSenderKind::Desktop),
            ));
            let auth = Arc::new(
                crate::spawnauth::SpawnAuth::open(&t.path().join("sa"), identity, gate).unwrap(),
            );
            let offer = presence_offer(11, now_ms() - 5_000);
            let fp = fp_of(&offer);
            auth.offer_presence_key(offer, now_ms()).unwrap();
            auth.presence_keys()
                .approve(&fp[..8], &spawn_fp(11)[..16], now_ms())
                .unwrap();
            *lock(&rt.spawn_gate.fixed) = Some(auth);
            let s = rt.session(SID).unwrap();
            let (tx, rx) = mpsc::sync_channel::<Frame>(SHIM_QUEUE);
            *lock(&s.shim) = Some(ShimLink {
                tx,
                queued_bytes: Arc::new(AtomicUsize::new(0)),
                queued_frames: Arc::new(AtomicUsize::new(0)),
                credit: None,
            });
            s.feed(DANGEROUS.replace('\n', "\r\n").as_bytes(), true);
            World { _t: t, rt, rx, fp }
        }

        fn queued_keys(w: &World) -> Vec<Vec<u8>> {
            let mut out = Vec::new();
            while let Ok(Frame::Bin(b)) = w.rx.try_recv() {
                out.push(b.data.to_vec());
            }
            out
        }

        fn challenge(w: &World) -> (String, tmgr_ipc::chat::DialogPresence) {
            let ctx = w.rt.dialog_presence_ctx().expect("approved presence key");
            let d =
                w.rt.session(SID)
                    .unwrap()
                    .active_dialog_with(Some(&ctx), now_ms())
                    .expect("dialog");
            (d.dialog_id, d.presence.expect("challenge"))
        }

        fn proof(w: &World, id: &str, c: &tmgr_ipc::chat::DialogPresence) -> DialogPresenceProof {
            let record = DialogPresenceRecord {
                user_id: USER.into(),
                runner_id: c.runner_id.clone(),
                runner_fp: c.runner_fp.clone(),
                session: SID.into(),
                dialog_id: id.into(),
                option: 0,
                nonce: c.nonce.clone(),
                exp_ms: c.exp_ms,
            };
            let msg = dialog_presence_signed_string(&record, &w.fp).unwrap();
            let sig: Signature = secret(11).sign(msg.as_bytes());
            DialogPresenceProof {
                device_fp: w.fp.clone(),
                sig: b64_encode(sig.to_der().as_bytes()),
            }
        }

        fn resolve_req(w: &World, id: &str, proof: Option<DialogPresenceProof>) -> SessionCtrlReq {
            SessionCtrlReq {
                op: SessionCtrlOp::ResolveDialog,
                name: None,
                dialog_id: Some(id.into()),
                option_index: Some(0),
                presence: proof,
                ..rename_req(&w.rt, SID, "x")
            }
        }

        #[test]
        fn a_relayed_desktop_proof_answers_only_for_the_signing_sender() {
            let w = world();
            let (id, c) = challenge(&w);
            let p = proof(&w, &id, &c);
            let req = resolve_req(&w, &id, Some(p));
            req.validate().unwrap();
            let kind = Some(PermitSenderKind::Desktop);
            let other = "e".repeat(64);
            let res =
                w.rt.execute_session_ctrl_rpc(&req, now_ms(), kind, Some(&other));
            assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::Forbidden);
            assert!(queued_keys(&w).is_empty());
            let res =
                w.rt.execute_session_ctrl_rpc(&req, now_ms(), kind, Some(&w.fp));
            assert!(res.ok, "{res:?}");
            assert_eq!(queued_keys(&w), vec![b"1".to_vec()]);
        }

        #[test]
        fn a_relayed_mobile_sender_ignores_the_proof() {
            let w = world();
            let (id, c) = challenge(&w);
            let req = resolve_req(&w, &id, Some(proof(&w, &id, &c)));
            let res = w.rt.execute_session_ctrl_rpc(
                &req,
                now_ms(),
                Some(PermitSenderKind::Mobile),
                Some(&w.fp),
            );
            assert_eq!(res.error.unwrap().code, SessionCtrlErrorCode::Forbidden);
            assert!(queued_keys(&w).is_empty());
        }

        #[test]
        fn a_local_desktop_proof_answers_through_the_chat_api() {
            let w = world();
            let (id, c) = challenge(&w);
            let (a, _b) = UnixStream::pair().unwrap();
            let conn = Arc::new(Conn {
                id: 1,
                w: Mutex::new(a),
                watched: Mutex::new(Vec::new()),
                scroll: Mutex::new(HashMap::new()),
                sizes: Mutex::new(HashMap::new()),
                closed: AtomicBool::new(false),
                attached: AtomicBool::new(false),
                client: CLIENT_DESKTOP.into(),
                peer_pid: None,
                pending_rx: Mutex::new(None),
                chat_rx: Mutex::new(None),
                chat_subscribed: AtomicBool::new(false),
                shell_origins: Mutex::new(HashMap::new()),
            });
            let call = |presence: Option<DialogPresenceProof>| {
                let params = ResolveDialogParams {
                    room: RoomRef::session(w.rt.chat.machine(), SID),
                    dialog_id: id.clone(),
                    option_index: Some(0),
                    cancel: None,
                    presence,
                };
                w.rt.dispatch(
                    &conn,
                    &Request {
                        id: 1,
                        method: tmgr_ipc::chat::method::RESOLVE_DIALOG.into(),
                        params: serde_json::to_value(params).unwrap(),
                    },
                )
            };
            assert!(call(None).is_err());
            assert!(queued_keys(&w).is_empty());
            call(Some(proof(&w, &id, &c))).unwrap();
            assert_eq!(queued_keys(&w), vec![b"1".to_vec()]);
        }
    }
}
