use super::*;
use crate::folder_ops::{
    self, browse_folder, create_worktree, default_pins_path, fit_browse_budget,
    fit_projects_budget, fit_worktrees_budget, home_dir, list_projects, list_worktrees, load_pins,
    mkdir_folder, pin_folder, unpin_folder, FolderError, RecentInput,
};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use tmgr_chat_relay::engine::FolderReqSink;
use tmgr_ipc::folders::{
    fits_relay_payload_budget, FolderRpcErrorCode, FolderRpcOp, FolderRpcReq, FolderRpcRes,
};

const INBOX_MAX: usize = 32;
const RATE_LIMIT_PER_MIN: usize = 60;
const RATE_WINDOW_MS: u64 = 60_000;

struct Item {
    device: String,
    fp: String,
    payload: Value,
}

pub(super) struct FolderReqInbox {
    tx: SyncSender<Item>,
}

impl FolderReqSink for FolderReqInbox {
    fn deliver_folder_req(&self, from_device: &str, from_fp: &str, _msg_id: &str, payload: Value) {
        let _ = self.tx.try_send(Item {
            device: from_device.to_owned(),
            fp: from_fp.to_owned(),
            payload,
        });
    }
}

pub(super) fn folder_error_to_api(err: FolderError) -> ApiErr {
    let code = match err.code {
        FolderRpcErrorCode::Conflict => ErrorCode::Other("conflict".into()),
        FolderRpcErrorCode::NotFound => ErrorCode::NotFound,
        FolderRpcErrorCode::Invalid => ErrorCode::InvalidParams,
        FolderRpcErrorCode::Limit => ErrorCode::Limit,
        FolderRpcErrorCode::Forbidden => ErrorCode::Forbidden,
        FolderRpcErrorCode::Internal => ErrorCode::Internal,
    };
    api(code, err.message)
}

impl Runner {
    fn folder_live_and_recents(&self) -> (HashMap<String, u32>, Vec<RecentInput>) {
        let mut live_counts: HashMap<String, u32> = HashMap::new();
        let mut recents: Vec<RecentInput> = Vec::new();
        for s in self.all() {
            let info = s.info();
            if info.cwd.is_empty() {
                continue;
            }
            let is_live = info.state.kind != StateKind::Exited;
            if is_live {
                *live_counts.entry(info.cwd.clone()).or_insert(0) += 1;
            }
            recents.push(RecentInput {
                path: info.cwd,
                last_ms: info.created_ms,
                live: if is_live { 1 } else { 0 },
            });
        }
        (live_counts, recents)
    }

    pub(super) fn execute_folder_op(
        &self,
        op: FolderRpcOp,
        args: &Value,
        scope_repos: Option<&[String]>,
        for_relay: bool,
    ) -> Result<Value, FolderError> {
        let home = home_dir();
        let pins_path = default_pins_path()
            .ok_or_else(|| FolderError::internal("cannot determine config directory"))?;
        let (live_counts, recents) = self.folder_live_and_recents();

        match op {
            FolderRpcOp::Projects => {
                let mut res = list_projects(&pins_path, &recents, &home, scope_repos);
                if for_relay {
                    res = fit_projects_budget(res);
                }
                serde_json::to_value(res).map_err(|e| FolderError::internal(e.to_string()))
            }
            FolderRpcOp::Browse => {
                let dir = args
                    .get("dir")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("~");
                let pins = load_pins(&pins_path);
                let mut res = browse_folder(dir, &live_counts, &pins, &home, scope_repos)?;
                if for_relay {
                    res = fit_browse_budget(res);
                }
                serde_json::to_value(res).map_err(|e| FolderError::internal(e.to_string()))
            }
            FolderRpcOp::Worktrees => {
                let repo = args
                    .get("repo")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let pins = load_pins(&pins_path);
                let mut known: Vec<String> = pins.clone();
                for r in &recents {
                    if !known.contains(&r.path) {
                        known.push(r.path.clone());
                    }
                }
                let mut res =
                    list_worktrees(repo, &known, &live_counts, &pins, &home, scope_repos)?;
                if for_relay {
                    res = fit_worktrees_budget(res);
                }
                serde_json::to_value(res).map_err(|e| FolderError::internal(e.to_string()))
            }
            FolderRpcOp::Pin => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| FolderError::invalid("missing path"))?;
                let res = pin_folder(&pins_path, path, &home, scope_repos)?;
                serde_json::to_value(res).map_err(|e| FolderError::internal(e.to_string()))
            }
            FolderRpcOp::Unpin => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| FolderError::invalid("missing path"))?;
                let res = unpin_folder(&pins_path, path, &home, scope_repos)?;
                serde_json::to_value(res).map_err(|e| FolderError::internal(e.to_string()))
            }
            FolderRpcOp::Mkdir => {
                let parent = args
                    .get("parent")
                    .and_then(Value::as_str)
                    .ok_or_else(|| FolderError::invalid("missing parent"))?;
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| FolderError::invalid("missing name"))?;
                let res = mkdir_folder(parent, name, &home, scope_repos)?;
                serde_json::to_value(res).map_err(|e| FolderError::internal(e.to_string()))
            }
            FolderRpcOp::CreateWorktree => {
                let repo = args
                    .get("repo")
                    .and_then(Value::as_str)
                    .ok_or_else(|| FolderError::invalid("missing repo"))?;
                let branch = args
                    .get("branch")
                    .and_then(Value::as_str)
                    .ok_or_else(|| FolderError::invalid("missing branch"))?;
                let pins = load_pins(&pins_path);
                let res = create_worktree(repo, branch, &live_counts, &pins, &home, scope_repos)?;
                serde_json::to_value(res).map_err(|e| FolderError::internal(e.to_string()))
            }
        }
    }

    pub(super) fn start_folder_intake(self: &Arc<Self>) -> Arc<FolderReqInbox> {
        let (tx, rx) = mpsc::sync_channel::<Item>(INBOX_MAX);
        let rt = self.clone();
        let _ = thread::Builder::new()
            .name("folder-intake".into())
            .spawn(move || {
                let mut rates: HashMap<String, VecDeque<u64>> = HashMap::new();
                while !rt.stop.load(Ordering::SeqCst) {
                    match rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(item) => rt.process_folder_req(&item, &mut rates, now_ms()),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        Arc::new(FolderReqInbox { tx })
    }

    fn process_folder_req(
        &self,
        item: &Item,
        rates: &mut HashMap<String, VecDeque<u64>>,
        now: u64,
    ) {
        let Ok(req) = serde_json::from_value::<FolderRpcReq>(item.payload.clone()) else {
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
            let reply = FolderRpcRes::err(
                &req.req_id,
                self.chat.machine(),
                req.op,
                FolderRpcErrorCode::Limit,
                "too many folder requests; try again shortly",
            );
            self.send_folder_reply(&item.device, &item.fp, &reply);
            return;
        }
        sender_bucket.push_back(now);

        let reply = if req.machine != self.chat.machine() {
            FolderRpcRes::err(
                &req.req_id,
                self.chat.machine(),
                req.op,
                FolderRpcErrorCode::Forbidden,
                "folder request belongs to another machine",
            )
        } else {
            match self.execute_folder_op(req.op, &req.args, None, true) {
                Ok(val) => FolderRpcRes::ok(&req.req_id, self.chat.machine(), req.op, val),
                Err(e) => {
                    FolderRpcRes::err(&req.req_id, self.chat.machine(), req.op, e.code, e.message)
                }
            }
        };
        self.send_folder_reply(&item.device, &item.fp, &reply);
    }

    fn send_folder_reply(&self, device: &str, fp: &str, reply: &FolderRpcRes) {
        let mut val = serde_json::to_value(reply).unwrap_or_else(|_| {
            serde_json::to_value(FolderRpcRes::err(
                &reply.req_id,
                &reply.machine,
                reply.op,
                FolderRpcErrorCode::Internal,
                "failed to encode folder response",
            ))
            .unwrap()
        });
        if !fits_relay_payload_budget(&val) {
            val = serde_json::to_value(FolderRpcRes::err(
                &reply.req_id,
                &reply.machine,
                reply.op,
                FolderRpcErrorCode::Limit,
                "folder payload exceeds relay size limit",
            ))
            .unwrap();
        }
        if let Err(e) = self.chat.send_folder_res(device, fp, &val) {
            log(&format!("folder relay: response delivery failed: {e}"));
        }
    }

    pub(super) fn handle_folder_ipc(
        &self,
        conn: &Conn,
        method_name: &str,
        p: &Value,
    ) -> Result<Value, ApiErr> {
        let op = match method_name {
            method::FOLDERS_PROJECTS => FolderRpcOp::Projects,
            method::FOLDERS_BROWSE => FolderRpcOp::Browse,
            method::FOLDERS_WORKTREES => FolderRpcOp::Worktrees,
            method::FOLDERS_PIN => FolderRpcOp::Pin,
            method::FOLDERS_UNPIN => FolderRpcOp::Unpin,
            method::FOLDERS_MKDIR => FolderRpcOp::Mkdir,
            method::FOLDERS_CREATE_WORKTREE => FolderRpcOp::CreateWorktree,
            _ => {
                return Err(api(
                    ErrorCode::InvalidParams,
                    format!("unknown folder method {method_name}"),
                ))
            }
        };
        if conn.client == CLIENT_WORKER {
            return Err(api(
                ErrorCode::Forbidden,
                "folder operations are only available to owner clients",
            ));
        }
        let args = if p.is_null() { json!({}) } else { p.clone() };
        let _ = folder_ops::home_dir;
        self.execute_folder_op(op, &args, None, false)
            .map_err(folder_error_to_api)
    }
}
