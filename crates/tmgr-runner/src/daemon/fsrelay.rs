use super::*;
use crate::fs_ops::{fs_list, fs_read, fs_write, FsError};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use tmgr_chat_relay::engine::FsReqSink;
use tmgr_ipc::fs_rpc::{fits_relay_payload_budget, FsRpcErrorCode, FsRpcOp, FsRpcReq, FsRpcRes};

const INBOX_MAX: usize = 32;
const RATE_LIMIT_PER_MIN: usize = 60;
const RATE_WINDOW_MS: u64 = 60_000;

struct Item {
    device: String,
    fp: String,
    payload: Value,
}

pub(super) struct FsReqInbox {
    tx: SyncSender<Item>,
}

impl FsReqSink for FsReqInbox {
    fn deliver_fs_req(&self, from_device: &str, from_fp: &str, _msg_id: &str, payload: Value) {
        let _ = self.tx.try_send(Item {
            device: from_device.to_owned(),
            fp: from_fp.to_owned(),
            payload,
        });
    }
}

pub(super) fn fs_error_to_api(err: FsError) -> ApiErr {
    let code = match err.code {
        FsRpcErrorCode::Conflict => ErrorCode::Other("conflict".into()),
        FsRpcErrorCode::NotFound => ErrorCode::NotFound,
        FsRpcErrorCode::Invalid => ErrorCode::InvalidParams,
        FsRpcErrorCode::Limit => ErrorCode::Limit,
        FsRpcErrorCode::Forbidden => ErrorCode::Forbidden,
        FsRpcErrorCode::Internal => ErrorCode::Internal,
    };
    api(code, err.message)
}

fn sanitize_audit_field(raw: &str) -> String {
    raw.chars()
        .take(256)
        .map(|c| if c.is_control() || c == ' ' { '_' } else { c })
        .collect()
}

struct FsExecOutcome {
    session: String,
    rel_path: Option<String>,
    result: Result<Value, FsError>,
}

impl Runner {
    fn session_cwd_for_fs(&self, session_id: &str) -> Result<String, FsError> {
        if !valid_session_id(session_id) {
            return Err(FsError::invalid("invalid session id"));
        }
        let session = self
            .session(session_id)
            .ok_or_else(|| FsError::not_found("session not found"))?;
        let cwd = session.info().cwd;
        if cwd.trim().is_empty() {
            return Err(FsError::not_found("session has no working directory"));
        }
        Ok(cwd)
    }

    fn fs_audit(
        &self,
        actor: &str,
        op: FsRpcOp,
        session: &str,
        rel_path: Option<&str>,
        outcome: &str,
    ) {
        let actor_s = sanitize_audit_field(actor);
        let session_s = sanitize_audit_field(session);
        let rel_s = rel_path
            .filter(|s| !s.is_empty())
            .map(sanitize_audit_field)
            .unwrap_or_else(|| "-".to_owned());
        let line = format!(
            "fs_rpc actor={actor_s} op={} session={session_s} rel_path={rel_s} outcome={outcome}",
            op.as_str()
        );
        log(&line);
        #[cfg(test)]
        self.chat.record_fs_audit(line);
    }

    fn execute_fs_op(&self, op: FsRpcOp, args: &Value) -> FsExecOutcome {
        let Some(session_id) = args.get("session").and_then(Value::as_str) else {
            return FsExecOutcome {
                session: "-".into(),
                rel_path: None,
                result: Err(FsError::invalid("missing session")),
            };
        };
        let session = session_id.to_owned();
        let cwd = match self.session_cwd_for_fs(session_id) {
            Ok(c) => c,
            Err(e) => {
                return FsExecOutcome {
                    session,
                    rel_path: None,
                    result: Err(e),
                };
            }
        };

        match op {
            FsRpcOp::List => {
                let query = match args.get("query") {
                    None | Some(Value::Null) => None,
                    Some(v) => match v.as_str() {
                        Some(s) => Some(s),
                        None => {
                            return FsExecOutcome {
                                session,
                                rel_path: None,
                                result: Err(FsError::invalid("invalid query")),
                            };
                        }
                    },
                };
                let limit = match args.get("limit") {
                    None | Some(Value::Null) => None,
                    Some(v) => match v.as_u64().and_then(|n| usize::try_from(n).ok()) {
                        Some(n) => Some(n),
                        None => {
                            return FsExecOutcome {
                                session,
                                rel_path: None,
                                result: Err(FsError::invalid("invalid limit")),
                            };
                        }
                    },
                };
                let res = fs_list(&cwd, query, limit).and_then(|r| {
                    serde_json::to_value(r).map_err(|e| FsError::internal(e.to_string()))
                });
                FsExecOutcome {
                    session,
                    rel_path: None,
                    result: res,
                }
            }
            FsRpcOp::Read => {
                let Some(path) = args.get("path").and_then(Value::as_str) else {
                    return FsExecOutcome {
                        session,
                        rel_path: None,
                        result: Err(FsError::invalid("missing path")),
                    };
                };
                match fs_read(&cwd, path) {
                    Ok(doc) => {
                        let rel = doc.rel_path.clone();
                        let val =
                            serde_json::to_value(doc).map_err(|e| FsError::internal(e.to_string()));
                        FsExecOutcome {
                            session,
                            rel_path: Some(rel),
                            result: val,
                        }
                    }
                    Err(e) => FsExecOutcome {
                        session,
                        rel_path: None,
                        result: Err(e),
                    },
                }
            }
            FsRpcOp::Write => {
                let Some(path) = args.get("path").and_then(Value::as_str) else {
                    return FsExecOutcome {
                        session,
                        rel_path: None,
                        result: Err(FsError::invalid("missing path")),
                    };
                };
                let Some(content) = args.get("content").and_then(Value::as_str) else {
                    return FsExecOutcome {
                        session,
                        rel_path: None,
                        result: Err(FsError::invalid("missing content")),
                    };
                };
                let expected_modified_ms = match args.get("expected_modified_ms") {
                    None | Some(Value::Null) => None,
                    Some(v) => match v.as_u64() {
                        Some(n) => Some(n),
                        None => {
                            return FsExecOutcome {
                                session,
                                rel_path: None,
                                result: Err(FsError::invalid("invalid expected_modified_ms")),
                            };
                        }
                    },
                };
                let expected_rev = match args.get("expected_rev") {
                    None | Some(Value::Null) => None,
                    Some(v) => match v.as_str() {
                        Some(s) => Some(s),
                        None => {
                            return FsExecOutcome {
                                session,
                                rel_path: None,
                                result: Err(FsError::invalid("invalid expected_rev")),
                            };
                        }
                    },
                };
                let force = match args.get("force") {
                    None | Some(Value::Null) => false,
                    Some(v) => match v.as_bool() {
                        Some(b) => b,
                        None => {
                            return FsExecOutcome {
                                session,
                                rel_path: None,
                                result: Err(FsError::invalid("invalid force flag")),
                            };
                        }
                    },
                };
                match fs_write(
                    &cwd,
                    path,
                    content,
                    expected_modified_ms,
                    expected_rev,
                    force,
                ) {
                    Ok(written) => {
                        let rel = written.rel_path.clone();
                        let val = serde_json::to_value(written)
                            .map_err(|e| FsError::internal(e.to_string()));
                        FsExecOutcome {
                            session,
                            rel_path: Some(rel),
                            result: val,
                        }
                    }
                    Err(e) => FsExecOutcome {
                        session,
                        rel_path: None,
                        result: Err(e),
                    },
                }
            }
        }
    }

    pub(super) fn start_fs_intake(self: &Arc<Self>) -> Arc<FsReqInbox> {
        let (tx, rx) = mpsc::sync_channel::<Item>(INBOX_MAX);
        let rt = self.clone();
        let _ = thread::Builder::new()
            .name("fs-intake".into())
            .spawn(move || {
                let mut rates: HashMap<String, VecDeque<u64>> = HashMap::new();
                while !rt.stop.load(Ordering::SeqCst) {
                    match rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(item) => rt.process_fs_req(&item, &mut rates, now_ms()),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        Arc::new(FsReqInbox { tx })
    }

    fn process_fs_req(&self, item: &Item, rates: &mut HashMap<String, VecDeque<u64>>, now: u64) {
        let Ok(req) = serde_json::from_value::<FsRpcReq>(item.payload.clone()) else {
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
            self.fs_audit(&item.device, req.op, "-", None, "rate_limited");
            let reply = FsRpcRes::err(
                &req.req_id,
                self.chat.machine(),
                req.op,
                FsRpcErrorCode::Limit,
                "too many file requests; try again shortly",
            );
            self.send_fs_reply(&item.device, &item.fp, &reply);
            return;
        }
        sender_bucket.push_back(now);

        if req.machine != self.chat.machine() {
            self.fs_audit(&item.device, req.op, "-", None, "wrong_machine");
            let reply = FsRpcRes::err(
                &req.req_id,
                self.chat.machine(),
                req.op,
                FsRpcErrorCode::Forbidden,
                "file request belongs to another machine",
            );
            self.send_fs_reply(&item.device, &item.fp, &reply);
            return;
        }

        let exec = self.execute_fs_op(req.op, &req.args);
        let reply = match exec.result {
            Ok(val) => {
                self.fs_audit(
                    &item.device,
                    req.op,
                    &exec.session,
                    exec.rel_path.as_deref(),
                    "ok",
                );
                FsRpcRes::ok(&req.req_id, self.chat.machine(), req.op, val)
            }
            Err(e) => {
                self.fs_audit(
                    &item.device,
                    req.op,
                    &exec.session,
                    exec.rel_path.as_deref(),
                    e.code.as_str(),
                );
                FsRpcRes::err(&req.req_id, self.chat.machine(), req.op, e.code, e.message)
            }
        };
        self.send_fs_reply(&item.device, &item.fp, &reply);
    }

    fn send_fs_reply(&self, device: &str, fp: &str, reply: &FsRpcRes) {
        let mut val = serde_json::to_value(reply).unwrap_or_else(|_| {
            serde_json::to_value(FsRpcRes::err(
                &reply.req_id,
                &reply.machine,
                reply.op,
                FsRpcErrorCode::Internal,
                "failed to encode fs response",
            ))
            .unwrap()
        });
        if !fits_relay_payload_budget(&val) {
            val = serde_json::to_value(FsRpcRes::err(
                &reply.req_id,
                &reply.machine,
                reply.op,
                FsRpcErrorCode::Limit,
                "file payload exceeds relay size limit",
            ))
            .unwrap();
        }
        if let Err(e) = self.chat.send_fs_res(device, fp, &val) {
            log(&format!("fs relay: response delivery failed: {e}"));
        }
    }

    pub(super) fn handle_fs_ipc(
        &self,
        conn: &Conn,
        method_name: &str,
        p: &Value,
    ) -> Result<Value, ApiErr> {
        let op = match method_name {
            method::FS_LIST => FsRpcOp::List,
            method::FS_READ => FsRpcOp::Read,
            method::FS_WRITE => FsRpcOp::Write,
            _ => {
                return Err(api(
                    ErrorCode::InvalidParams,
                    format!("unknown fs method {method_name}"),
                ))
            }
        };
        if conn.client == CLIENT_WORKER {
            return Err(api(
                ErrorCode::Forbidden,
                "file operations are only available to owner clients",
            ));
        }
        let args = if p.is_null() { json!({}) } else { p.clone() };
        let exec = self.execute_fs_op(op, &args);
        match exec.result {
            Ok(val) => {
                self.fs_audit(
                    &conn.client,
                    op,
                    &exec.session,
                    exec.rel_path.as_deref(),
                    "ok",
                );
                Ok(val)
            }
            Err(e) => {
                self.fs_audit(
                    &conn.client,
                    op,
                    &exec.session,
                    exec.rel_path.as_deref(),
                    e.code.as_str(),
                );
                Err(fs_error_to_api(e))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;
    use tmgr_ipc::fs_rpc::{
        limits::MAX_FILE_BYTES, new_fs_req_id, FsListResult, SessionFileContent,
        SessionFileWriteResult, FS_RPC_V,
    };

    const DEV: &str = "11111111-2222-3333-4444-555555555555";
    const FP: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SESSION: &str = "s_dddddddddd";

    struct Rig {
        _tmp: TempDir,
        ws: PathBuf,
        outside: PathBuf,
        rt: Arc<Runner>,
        sent: Arc<Mutex<Vec<(String, String, Value)>>>,
        rates: HashMap<String, VecDeque<u64>>,
    }

    fn setup() -> Rig {
        let tmp = tempfile::Builder::new()
            .prefix("fsr")
            .tempdir_in("/tmp")
            .unwrap();
        let ws = tmp.path().join("workspace");
        fs::create_dir_all(ws.join("src")).unwrap();
        let outside = tmp.path().join("outside-secret.txt");
        fs::write(&outside, "TOP_SECRET_OUTSIDE_CONTENT").unwrap();

        let rt = super::super::handoff::tests::runner(tmp.path());
        let meta: Meta = serde_json::from_value(json!({
            "id": SESSION,
            "name": "claude",
            "argv": ["claude"],
            "cwd": ws.to_string_lossy(),
            "profile": "claude-code",
            "created_ms": 1,
            "cols": 100,
            "rows": 24,
            "shim_pid": 1,
            "child_pid": 2,
        }))
        .unwrap();
        let sdir = tmp.path().join("sessions").join(SESSION);
        fs::create_dir_all(&sdir).unwrap();
        let session = rt.new_session(meta, None, &sdir);
        lock(&rt.sessions).insert(SESSION.to_owned(), session);

        let sent = Arc::new(Mutex::new(Vec::new()));
        let sent_cb = sent.clone();
        rt.chat.set_fs_res_sink(Some(Arc::new(move |d, fp, v| {
            sent_cb
                .lock()
                .unwrap()
                .push((d.to_owned(), fp.to_owned(), v.clone()));
            Ok(())
        })));

        Rig {
            _tmp: tmp,
            ws,
            outside,
            rt,
            sent,
            rates: HashMap::new(),
        }
    }

    impl Rig {
        fn call(&mut self, op: FsRpcOp, args: Value) -> FsRpcRes {
            self.call_for_machine(self.rt.chat.machine().to_owned(), op, args)
        }

        fn call_for_machine(&mut self, machine: String, op: FsRpcOp, args: Value) -> FsRpcRes {
            let req = FsRpcReq {
                v: FS_RPC_V,
                req_id: new_fs_req_id(),
                machine,
                op,
                args,
            };
            let item = Item {
                device: DEV.into(),
                fp: FP.into(),
                payload: serde_json::to_value(&req).unwrap(),
            };
            let before = self.sent.lock().unwrap().len();
            self.rt.process_fs_req(&item, &mut self.rates, 10_000);
            let sent = self.sent.lock().unwrap();
            assert_eq!(sent.len(), before + 1);
            let (d, fp, val) = sent.last().unwrap();
            assert_eq!((d.as_str(), fp.as_str()), (DEV, FP));
            let res: FsRpcRes = serde_json::from_value(val.clone()).unwrap();
            res.validate().unwrap();
            assert_eq!(res.req_id, req.req_id);
            res
        }
    }

    #[test]
    fn roundtrip_list_read_write_is_silent_and_never_logs_file_contents() {
        let mut r = setup();
        let initial_secret = "SUPER_SECRET_TOKEN_ALPHA_9981";
        let updated_secret = "SUPER_SECRET_TOKEN_BETA_7742";
        fs::write(r.ws.join("src/app.rs"), initial_secret).unwrap();
        fs::create_dir_all(r.ws.join(".git")).unwrap();
        fs::write(r.ws.join(".git/config"), "ignored").unwrap();

        let list_res = r.call(
            FsRpcOp::List,
            json!({
                "session": SESSION,
                "cwd": r.outside.parent().unwrap().to_string_lossy(),
                "query": "app",
                "limit": 10
            }),
        );
        assert!(list_res.ok);
        let listed: FsListResult = serde_json::from_value(list_res.result.unwrap()).unwrap();
        assert_eq!(listed.files.len(), 1);
        assert_eq!(listed.files[0].rel_path, "src/app.rs");

        let read_res = r.call(
            FsRpcOp::Read,
            json!({
                "session": SESSION,
                "cwd": "/etc",
                "path": "src/app.rs"
            }),
        );
        assert!(read_res.ok);
        let doc: SessionFileContent = serde_json::from_value(read_res.result.unwrap()).unwrap();
        assert_eq!(doc.rel_path, "src/app.rs");
        assert_eq!(doc.content, initial_secret);
        assert!(!doc.read_only);

        let write_res = r.call(
            FsRpcOp::Write,
            json!({
                "session": SESSION,
                "path": "src/app.rs",
                "content": updated_secret,
                "expected_modified_ms": doc.modified_ms
            }),
        );
        assert!(write_res.ok);
        let written: SessionFileWriteResult =
            serde_json::from_value(write_res.result.unwrap()).unwrap();
        assert_eq!(written.rel_path, "src/app.rs");
        assert_eq!(
            fs::read_to_string(r.ws.join("src/app.rs")).unwrap(),
            updated_secret
        );

        let audits = r.rt.chat.fs_audits();
        assert_eq!(audits.len(), 3);
        assert!(audits[0].contains("op=fs.list") && audits[0].contains("outcome=ok"));
        assert!(
            audits[1].contains("op=fs.read")
                && audits[1].contains("rel_path=src/app.rs")
                && audits[1].contains("outcome=ok")
        );
        assert!(
            audits[2].contains("op=fs.write")
                && audits[2].contains("rel_path=src/app.rs")
                && audits[2].contains("outcome=ok")
        );
        for line in &audits {
            assert!(!line.contains(initial_secret), "audit leaked read content");
            assert!(!line.contains(updated_secret), "audit leaked write content");
        }

        // Zero chat messages created in either manager or session room.
        assert!(r
            .rt
            .chat
            .history(&r.rt.chat.manager_room(), None, Some(50))
            .unwrap()
            .is_empty());
        let session_room = tmgr_ipc::chat::RoomRef::session(r.rt.chat.machine(), SESSION);
        assert!(r
            .rt
            .chat
            .history(&session_room, None, Some(50))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn blocks_traversal_symlink_unknown_session_binary_oversized_conflict_and_wrong_machine() {
        let mut r = setup();
        fs::write(r.ws.join("ok.txt"), "v1").unwrap();
        fs::write(r.ws.join("bin.dat"), b"abc\0def").unwrap();
        fs::write(
            r.ws.join("huge.txt"),
            vec![b'x'; (MAX_FILE_BYTES as usize) + 1],
        )
        .unwrap();
        symlink(&r.outside, r.ws.join("escape.txt")).unwrap();

        // Path traversal (../etc/passwd & ../outside-secret.txt)
        let trav1 = r.call(
            FsRpcOp::Read,
            json!({ "session": SESSION, "path": "../../../../etc/passwd" }),
        );
        assert!(!trav1.ok);
        assert_eq!(trav1.error.unwrap().code, FsRpcErrorCode::Forbidden);

        let trav2 = r.call(
            FsRpcOp::Read,
            json!({ "session": SESSION, "path": "../outside-secret.txt" }),
        );
        assert!(!trav2.ok);
        assert_eq!(trav2.error.unwrap().code, FsRpcErrorCode::Forbidden);

        // Symlink escape on read & write
        let sym_read = r.call(
            FsRpcOp::Read,
            json!({ "session": SESSION, "path": "escape.txt" }),
        );
        assert!(!sym_read.ok);
        assert_eq!(sym_read.error.unwrap().code, FsRpcErrorCode::Forbidden);

        let sym_write = r.call(
            FsRpcOp::Write,
            json!({ "session": SESSION, "path": "escape.txt", "content": "pwn", "force": true }),
        );
        assert!(!sym_write.ok);
        assert_eq!(sym_write.error.unwrap().code, FsRpcErrorCode::Forbidden);
        assert_eq!(
            fs::read_to_string(&r.outside).unwrap(),
            "TOP_SECRET_OUTSIDE_CONTENT"
        );

        // Unknown session
        let unknown = r.call(
            FsRpcOp::Read,
            json!({ "session": "s_aaaaaaaaaa", "path": "ok.txt" }),
        );
        assert!(!unknown.ok);
        assert_eq!(unknown.error.unwrap().code, FsRpcErrorCode::NotFound);

        // Binary file & NUL write
        let bin = r.call(
            FsRpcOp::Read,
            json!({ "session": SESSION, "path": "bin.dat" }),
        );
        assert!(!bin.ok);
        assert_eq!(bin.error.unwrap().code, FsRpcErrorCode::Invalid);

        let nul_write = r.call(
            FsRpcOp::Write,
            json!({ "session": SESSION, "path": "ok.txt", "content": "a\0b", "force": true }),
        );
        assert!(!nul_write.ok);
        assert_eq!(nul_write.error.unwrap().code, FsRpcErrorCode::Invalid);

        // Oversized file (> 2 MiB)
        let huge = r.call(
            FsRpcOp::Read,
            json!({ "session": SESSION, "path": "huge.txt" }),
        );
        assert!(!huge.ok);
        assert_eq!(huge.error.unwrap().code, FsRpcErrorCode::Limit);

        // Mtime conflict & missing expected_modified_ms
        let missing_exp = r.call(
            FsRpcOp::Write,
            json!({ "session": SESSION, "path": "ok.txt", "content": "v2" }),
        );
        assert!(!missing_exp.ok);
        assert_eq!(missing_exp.error.unwrap().code, FsRpcErrorCode::Invalid);

        let conflict = r.call(
            FsRpcOp::Write,
            json!({
                "session": SESSION,
                "path": "ok.txt",
                "content": "v2",
                "expected_modified_ms": 1
            }),
        );
        assert!(!conflict.ok);
        assert_eq!(conflict.error.unwrap().code, FsRpcErrorCode::Conflict);
        assert_eq!(fs::read_to_string(r.ws.join("ok.txt")).unwrap(), "v1");

        // Wrong machine
        let wrong_machine = r.call_for_machine(
            "mx_ffffffffffffffff".into(),
            FsRpcOp::List,
            json!({ "session": SESSION }),
        );
        assert!(!wrong_machine.ok);
        assert_eq!(wrong_machine.error.unwrap().code, FsRpcErrorCode::Forbidden);
    }
}
