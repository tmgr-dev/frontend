use super::*;
use crate::chat::artifacts::{
    ArtifactError, RollbackRequest, StoredIdempotency, WriteOutcome, WriteRequest,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use tmgr_chat_relay::engine::ArtifactReqSink;
use tmgr_ipc::artifacts::{
    fits_relay_payload_budget, ArtifactAction, ArtifactAuthor, ArtifactCard, ArtifactListResult,
    ArtifactRpcErrorCode, ArtifactRpcOp, ArtifactRpcReq, ArtifactRpcRes, ARTIFACT_V,
};
use tmgr_ipc::chat::{
    new_message_id, Author, AuthorKind, ChatMessage, MessageKind, RoomKind, RoomRef,
};

const INBOX_MAX: usize = 32;
const RATE_LIMIT_PER_MIN: usize = 60;
const RATE_WINDOW_MS: u64 = 60_000;

struct Item {
    device: String,
    fp: String,
    payload: Value,
}

pub(super) struct ArtifactReqInbox {
    tx: SyncSender<Item>,
}

impl ArtifactReqSink for ArtifactReqInbox {
    fn deliver_artifact_req(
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

fn req_digest(req: &ArtifactRpcReq) -> String {
    let canonical = json!({
        "room": &req.room,
        "op": req.op,
        "args": &req.args,
    });
    let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(&bytes);
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    for b in out {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn map_artifact_err(req_id: &str, err: ArtifactError) -> ArtifactRpcRes {
    let code = match &err {
        ArtifactError::Conflict(_) => ArtifactRpcErrorCode::Conflict,
        ArtifactError::NotFound(_) => ArtifactRpcErrorCode::NotFound,
        ArtifactError::Invalid(_) => ArtifactRpcErrorCode::Invalid,
        ArtifactError::Limit(_) => ArtifactRpcErrorCode::Limit,
        ArtifactError::Forbidden(_) => ArtifactRpcErrorCode::Forbidden,
        ArtifactError::Internal(_) => ArtifactRpcErrorCode::Internal,
    };
    ArtifactRpcRes::err(req_id, code, err.message())
}

pub(super) fn artifact_error_to_api(err: ArtifactError) -> ApiErr {
    let code = match &err {
        ArtifactError::Conflict(_) => ErrorCode::Other("conflict".into()),
        ArtifactError::NotFound(_) => ErrorCode::NotFound,
        ArtifactError::Invalid(_) => ErrorCode::InvalidParams,
        ArtifactError::Limit(_) => ErrorCode::Limit,
        ArtifactError::Forbidden(_) => ErrorCode::Forbidden,
        ArtifactError::Internal(_) => ErrorCode::Internal,
    };
    api(code, err.message())
}

impl Runner {
    pub(super) fn artifact_room_exists(&self, room: &RoomRef) -> bool {
        if room.machine != self.chat.machine() {
            return false;
        }
        match (room.kind, room.session.as_deref()) {
            (RoomKind::Manager, None) => true,
            (RoomKind::Session, Some(id)) => self.session(id).is_some(),
            _ => false,
        }
    }

    pub(super) fn emit_artifact_card(&self, room: &RoomRef, outcome: &WriteOutcome) {
        if outcome.replayed {
            return;
        }
        let doc = &outcome.doc;
        let verb = match outcome.action {
            ArtifactAction::Created => "Created",
            ArtifactAction::Updated => "Updated",
            ArtifactAction::RolledBack => "Rolled back",
        };
        let rollback_note = match doc.rolled_back_from {
            Some(from) => format!(" from v{from}"),
            None => String::new(),
        };
        let summary_note = match &doc.summary {
            Some(s) if !s.is_empty() => format!(" — {s}"),
            _ => String::new(),
        };
        let body_md = format!(
            "{verb} artifact {} (v{}{rollback_note}, +{}/-{}){summary_note}",
            doc.name, doc.version, doc.added_lines, doc.removed_lines
        );
        let card = ArtifactCard {
            v: ARTIFACT_V,
            name: doc.name.clone(),
            version: doc.version,
            action: outcome.action,
            author: doc.author,
            added_lines: doc.added_lines,
            removed_lines: doc.removed_lines,
            size: doc.size,
            summary: doc.summary.clone(),
            rolled_back_from: doc.rolled_back_from,
        };
        let msg = ChatMessage {
            v: tmgr_ipc::chat::CHAT_V,
            id: new_message_id(),
            room: room.clone(),
            author: Author {
                kind: AuthorKind::System,
                id: "runner".into(),
                machine: Some(room.machine.clone()),
                device: None,
                agent: None,
            },
            ts_ms: doc.ts_ms,
            kind: MessageKind::Text,
            body_md,
            attachments: Vec::new(),
            reply_to: None,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention: None,
            poll: None,
            dialog_ref: None,
            secret_drop: None,
            artifact: Some(card),
        };
        if let Err(e) = self.chat.append(msg) {
            log(&format!("artifact card emit failed for {}: {e}", doc.name));
        }
    }

    pub(super) fn start_artifact_intake(self: &Arc<Self>) -> Arc<ArtifactReqInbox> {
        let (tx, rx) = mpsc::sync_channel::<Item>(INBOX_MAX);
        let rt = self.clone();
        let _ = thread::Builder::new()
            .name("artifact-intake".into())
            .spawn(move || {
                let mut rates: HashMap<String, VecDeque<u64>> = HashMap::new();
                while !rt.stop.load(Ordering::SeqCst) {
                    match rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(item) => rt.process_artifact_req(&item, &mut rates, now_ms()),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        Arc::new(ArtifactReqInbox { tx })
    }

    fn process_artifact_req(
        &self,
        item: &Item,
        rates: &mut HashMap<String, VecDeque<u64>>,
        now: u64,
    ) {
        let Ok(req) = serde_json::from_value::<ArtifactRpcReq>(item.payload.clone()) else {
            return;
        };
        if req.validate().is_err() {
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
            let reply = ArtifactRpcRes::err(
                &req.req_id,
                ArtifactRpcErrorCode::Limit,
                "too many artifact requests; try again shortly",
            );
            self.send_artifact_reply(&item.device, &item.fp, &reply);
            return;
        }
        sender_bucket.push_back(now);

        let reply = self.execute_artifact_rpc(&item.device, &item.fp, &req);
        self.send_artifact_reply(&item.device, &item.fp, &reply);
    }

    fn send_artifact_reply(&self, device: &str, fp: &str, reply: &ArtifactRpcRes) {
        let mut val = serde_json::to_value(reply).unwrap_or_else(|_| {
            serde_json::to_value(ArtifactRpcRes::err(
                &reply.req_id,
                ArtifactRpcErrorCode::Internal,
                "failed to encode artifact response",
            ))
            .unwrap()
        });
        if !fits_relay_payload_budget(&val) {
            val = serde_json::to_value(ArtifactRpcRes::err(
                &reply.req_id,
                ArtifactRpcErrorCode::Limit,
                "artifact payload exceeds relay size limit",
            ))
            .unwrap();
        }
        if let Err(e) = self.chat.send_artifact_res(device, fp, &val) {
            log(&format!("artifact relay: response delivery failed: {e}"));
        }
    }

    fn execute_artifact_rpc(
        &self,
        from_device: &str,
        from_fp: &str,
        req: &ArtifactRpcReq,
    ) -> ArtifactRpcRes {
        if req.room.machine != self.chat.machine() {
            return ArtifactRpcRes::err(
                &req.req_id,
                ArtifactRpcErrorCode::Forbidden,
                "room belongs to another machine",
            );
        }
        match req.op {
            ArtifactRpcOp::List => match self
                .artifacts
                .list(&req.room, || self.artifact_room_exists(&req.room))
            {
                Ok(artifacts) => ArtifactRpcRes::ok(
                    &req.req_id,
                    serde_json::to_value(ArtifactListResult { artifacts }).unwrap(),
                ),
                Err(e) => map_artifact_err(&req.req_id, e),
            },
            ArtifactRpcOp::Read => {
                let Some(name) = req.args.get("name").and_then(Value::as_str) else {
                    return ArtifactRpcRes::err(
                        &req.req_id,
                        ArtifactRpcErrorCode::Invalid,
                        "missing artifact name",
                    );
                };
                let version = match req.args.get("version") {
                    None | Some(Value::Null) => None,
                    Some(v) => match v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                        Some(n) => Some(n),
                        None => {
                            return ArtifactRpcRes::err(
                                &req.req_id,
                                ArtifactRpcErrorCode::Invalid,
                                "invalid version",
                            );
                        }
                    },
                };
                match self.artifacts.read(&req.room, name, version, || {
                    self.artifact_room_exists(&req.room)
                }) {
                    Ok(doc) => ArtifactRpcRes::ok(&req.req_id, serde_json::to_value(doc).unwrap()),
                    Err(e) => map_artifact_err(&req.req_id, e),
                }
            }
            ArtifactRpcOp::Versions => {
                let Some(name) = req.args.get("name").and_then(Value::as_str) else {
                    return ArtifactRpcRes::err(
                        &req.req_id,
                        ArtifactRpcErrorCode::Invalid,
                        "missing artifact name",
                    );
                };
                match self
                    .artifacts
                    .versions(&req.room, name, || self.artifact_room_exists(&req.room))
                {
                    Ok(res) => ArtifactRpcRes::ok(&req.req_id, serde_json::to_value(res).unwrap()),
                    Err(e) => map_artifact_err(&req.req_id, e),
                }
            }
            ArtifactRpcOp::Write => {
                let Some(name) = req.args.get("name").and_then(Value::as_str) else {
                    return ArtifactRpcRes::err(
                        &req.req_id,
                        ArtifactRpcErrorCode::Invalid,
                        "missing artifact name",
                    );
                };
                let Some(content) = req.args.get("content").and_then(Value::as_str) else {
                    return ArtifactRpcRes::err(
                        &req.req_id,
                        ArtifactRpcErrorCode::Invalid,
                        "missing artifact content",
                    );
                };
                let mime = req.args.get("mime").and_then(Value::as_str);
                let summary = req.args.get("summary").and_then(Value::as_str);
                let expected_version = match req.args.get("expected_version") {
                    None | Some(Value::Null) => None,
                    Some(v) => match v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                        Some(n) => Some(n),
                        None => {
                            return ArtifactRpcRes::err(
                                &req.req_id,
                                ArtifactRpcErrorCode::Invalid,
                                "invalid expected_version",
                            );
                        }
                    },
                };
                let idem = StoredIdempotency {
                    req_id: req.req_id.clone(),
                    from_device: from_device.to_owned(),
                    from_fp: from_fp.to_owned(),
                    req_sha256: req_digest(req),
                };
                match self.artifacts.write(
                    &req.room,
                    WriteRequest {
                        name,
                        content,
                        mime,
                        summary,
                        expected_version,
                        author: ArtifactAuthor::User,
                        idempotency: Some(idem),
                    },
                    || self.artifact_room_exists(&req.room),
                ) {
                    Ok(outcome) => {
                        self.emit_artifact_card(&req.room, &outcome);
                        ArtifactRpcRes::ok(&req.req_id, serde_json::to_value(outcome.doc).unwrap())
                    }
                    Err(e) => map_artifact_err(&req.req_id, e),
                }
            }
            ArtifactRpcOp::Rollback => {
                let Some(name) = req.args.get("name").and_then(Value::as_str) else {
                    return ArtifactRpcRes::err(
                        &req.req_id,
                        ArtifactRpcErrorCode::Invalid,
                        "missing artifact name",
                    );
                };
                let Some(target_version) = req
                    .args
                    .get("target_version")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                else {
                    return ArtifactRpcRes::err(
                        &req.req_id,
                        ArtifactRpcErrorCode::Invalid,
                        "missing or invalid target_version",
                    );
                };
                let expected_version = match req.args.get("expected_version") {
                    None | Some(Value::Null) => None,
                    Some(v) => match v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                        Some(n) => Some(n),
                        None => {
                            return ArtifactRpcRes::err(
                                &req.req_id,
                                ArtifactRpcErrorCode::Invalid,
                                "invalid expected_version",
                            );
                        }
                    },
                };
                let summary = req.args.get("summary").and_then(Value::as_str);
                let idem = StoredIdempotency {
                    req_id: req.req_id.clone(),
                    from_device: from_device.to_owned(),
                    from_fp: from_fp.to_owned(),
                    req_sha256: req_digest(req),
                };
                match self.artifacts.rollback(
                    &req.room,
                    RollbackRequest {
                        name,
                        target_version,
                        expected_version,
                        summary,
                        author: ArtifactAuthor::User,
                        idempotency: Some(idem),
                    },
                    || self.artifact_room_exists(&req.room),
                ) {
                    Ok(outcome) => {
                        self.emit_artifact_card(&req.room, &outcome);
                        ArtifactRpcRes::ok(&req.req_id, serde_json::to_value(outcome.doc).unwrap())
                    }
                    Err(e) => map_artifact_err(&req.req_id, e),
                }
            }
        }
    }
}
