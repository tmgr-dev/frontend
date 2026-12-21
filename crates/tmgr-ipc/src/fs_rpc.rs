//! Remote silent session file viewer/editor contract (`fs.v1`), shared by
//! `tmgr-runner`, `tmgr-chat-relay`, Desktop (`src-tauri`), and Mobile.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::mgr_rpc::valid_machine_id;

pub const FS_RPC_V: u8 = 1;
pub const RELAY_REQ_KIND: &str = "fs_req";
pub const RELAY_RES_KIND: &str = "fs_res";

pub mod limits {
    pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
    pub const DEFAULT_LIST_LIMIT: usize = 200;
    pub const MAX_LIST_LIMIT: usize = 500;
    pub const MAX_WALK_VISITED: usize = 25_000;
    pub const MAX_PATH_CHARS: usize = 4096;
    pub const MAX_QUERY_CHARS: usize = 256;
    pub const MAX_RELAY_SINGLE_JSON_BYTES: usize = 960 * 1024;
    pub const MAX_RELAY_DOUBLE_JSON_BYTES: usize = 1_280 * 1024;
}

pub fn valid_fs_req_id(s: &str) -> bool {
    s.strip_prefix("sr_")
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn new_fs_req_id() -> String {
    let mut r = [0u8; 16];
    getrandom::fill(&mut r).expect("system random source");
    let mut s = String::with_capacity(35);
    s.push_str("sr_");
    for b in r {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn fits_relay_payload_budget(payload: &Value) -> bool {
    let Ok(single) = serde_json::to_string(payload) else {
        return false;
    };
    if single.len() > limits::MAX_RELAY_SINGLE_JSON_BYTES {
        return false;
    }
    let Ok(double) = serde_json::to_string(&single) else {
        return false;
    };
    double.len() <= limits::MAX_RELAY_DOUBLE_JSON_BYTES
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionFileEntry {
    pub rel_path: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsListResult {
    pub files: Vec<SessionFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionFileContent {
    pub path: String,
    pub rel_path: String,
    pub content: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionFileWriteResult {
    pub path: String,
    pub rel_path: String,
    pub size_bytes: u64,
    pub modified_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FsRpcOp {
    #[serde(rename = "fs.list")]
    List,
    #[serde(rename = "fs.read")]
    Read,
    #[serde(rename = "fs.write")]
    Write,
}

impl FsRpcOp {
    pub fn as_str(self) -> &'static str {
        match self {
            FsRpcOp::List => "fs.list",
            FsRpcOp::Read => "fs.read",
            FsRpcOp::Write => "fs.write",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FsRpcErrorCode {
    Invalid,
    NotFound,
    Conflict,
    Forbidden,
    Limit,
    Internal,
}

impl FsRpcErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            FsRpcErrorCode::Invalid => "invalid",
            FsRpcErrorCode::NotFound => "not_found",
            FsRpcErrorCode::Conflict => "conflict",
            FsRpcErrorCode::Forbidden => "forbidden",
            FsRpcErrorCode::Limit => "limit",
            FsRpcErrorCode::Internal => "internal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsRpcError {
    pub code: FsRpcErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FsRpcReq {
    pub v: u8,
    pub req_id: String,
    pub machine: String,
    pub op: FsRpcOp,
    #[serde(default)]
    pub args: Value,
}

impl FsRpcReq {
    pub fn validate(&self) -> Result<(), String> {
        if self.v != FS_RPC_V {
            return Err("unsupported fs rpc version".into());
        }
        if !valid_fs_req_id(&self.req_id) {
            return Err("invalid fs req_id".into());
        }
        if !valid_machine_id(&self.machine) {
            return Err("invalid machine id".into());
        }
        if !self.args.is_object() {
            return Err("fs rpc args must be an object".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FsRpcRes {
    pub v: u8,
    pub req_id: String,
    pub machine: String,
    pub op: FsRpcOp,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FsRpcError>,
}

impl FsRpcRes {
    pub fn ok(req_id: &str, machine: &str, op: FsRpcOp, result: Value) -> Self {
        Self {
            v: FS_RPC_V,
            req_id: req_id.to_owned(),
            machine: machine.to_owned(),
            op,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(
        req_id: &str,
        machine: &str,
        op: FsRpcOp,
        code: FsRpcErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            v: FS_RPC_V,
            req_id: req_id.to_owned(),
            machine: machine.to_owned(),
            op,
            ok: false,
            result: None,
            error: Some(FsRpcError {
                code,
                message: message.into(),
            }),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.v != FS_RPC_V {
            return Err("unsupported fs rpc response version".into());
        }
        if !valid_fs_req_id(&self.req_id) {
            return Err("invalid fs req_id".into());
        }
        if !valid_machine_id(&self.machine) {
            return Err("invalid machine id".into());
        }
        if self.ok {
            if self.result.is_none() || self.error.is_some() {
                return Err("malformed ok fs response".into());
            }
        } else if self.error.is_none() || self.result.is_some() {
            return Err("malformed error fs response".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn req_and_res_roundtrip_and_validate() {
        let req_id = new_fs_req_id();
        assert!(valid_fs_req_id(&req_id));
        assert!(!valid_fs_req_id("fr_0123456789abcdef0123456789abcdef"));

        for (op, wire) in [
            (FsRpcOp::List, "fs.list"),
            (FsRpcOp::Read, "fs.read"),
            (FsRpcOp::Write, "fs.write"),
        ] {
            assert_eq!(serde_json::to_value(op).unwrap(), json!(wire));
            assert_eq!(op.as_str(), wire);
        }

        let req = FsRpcReq {
            v: FS_RPC_V,
            req_id: req_id.clone(),
            machine: "mx_0123456789abcdef".into(),
            op: FsRpcOp::Read,
            args: json!({ "session": "s_abcdefghij", "path": "src/main.rs" }),
        };
        req.validate().unwrap();
        let encoded = serde_json::to_value(&req).unwrap();
        let decoded: FsRpcReq = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, req);

        let res = FsRpcRes::ok(
            &req_id,
            "mx_0123456789abcdef",
            FsRpcOp::Read,
            serde_json::to_value(SessionFileContent {
                path: "/repo/src/main.rs".into(),
                rel_path: "src/main.rs".into(),
                content: "fn main() {}\n".into(),
                size_bytes: 13,
                modified_ms: 1234,
                read_only: false,
                rev: None,
            })
            .unwrap(),
        );
        res.validate().unwrap();

        let err = FsRpcRes::err(
            &req_id,
            "mx_0123456789abcdef",
            FsRpcOp::Write,
            FsRpcErrorCode::Conflict,
            "conflict: file changed on disk",
        );
        err.validate().unwrap();
    }

    #[test]
    fn rejects_unknown_fields_and_oversized_relay_payloads() {
        let req_id = new_fs_req_id();
        let bad = json!({
            "v": 1,
            "req_id": req_id,
            "machine": "mx_0123456789abcdef",
            "op": "fs.read",
            "args": {"session": "s_abcdefghij", "path": "a.txt"},
            "extra": true
        });
        assert!(serde_json::from_value::<FsRpcReq>(bad).is_err());

        let small = json!({"content": "hello"});
        assert!(fits_relay_payload_budget(&small));

        let huge = json!({"content": "a".repeat(limits::MAX_RELAY_SINGLE_JSON_BYTES + 1)});
        assert!(!fits_relay_payload_budget(&huge));
    }
}
