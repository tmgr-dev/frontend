//! Project / Folder Picker contract (`folders.v1`), shared by
//! `tmgr-runner`, `tmgr-cli`, `tmgr-chat-relay`, Desktop (`src-tauri`), and Mobile.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::mgr_rpc::valid_machine_id;

pub const FOLDER_V: u8 = 1;
pub const RELAY_REQ_KIND: &str = "folder_req";
pub const RELAY_RES_KIND: &str = "folder_res";

pub mod limits {
    pub const MAX_PATH_CHARS: usize = 512;
    pub const MAX_SEGMENT_CHARS: usize = 128;
    pub const MAX_BRANCH_CHARS: usize = 128;
    pub const MAX_SLUG_CHARS: usize = 80;
    pub const MAX_PINS: usize = 50;
    pub const MAX_PROJECTS: usize = 200;
    pub const MAX_BROWSE_ENTRIES: usize = 200;
    pub const MAX_WORKTREES: usize = 200;
    pub const MAX_RELAY_SINGLE_JSON_BYTES: usize = 640 * 1024;
    pub const MAX_RELAY_DOUBLE_JSON_BYTES: usize = 960 * 1024;
}

pub fn odd_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

pub fn valid_folder_path(path: &str) -> bool {
    if path.is_empty() || path.chars().count() > limits::MAX_PATH_CHARS {
        return false;
    }
    if path.chars().any(odd_char) {
        return false;
    }
    path == "~" || path.starts_with("~/") || path.starts_with('/')
}

pub fn valid_dir_segment(name: &str) -> bool {
    if name.is_empty() || name.chars().count() > limits::MAX_SEGMENT_CHARS {
        return false;
    }
    if matches!(name, "." | "..") {
        return false;
    }
    if name.contains('/') || name.contains('\\') || name.chars().any(odd_char) {
        return false;
    }
    true
}

pub fn valid_branch_name(branch: &str) -> bool {
    if branch.is_empty() || branch.len() > limits::MAX_BRANCH_CHARS {
        return false;
    }
    if !branch
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric())
    {
        return false;
    }
    if !branch
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
    {
        return false;
    }
    if branch.contains("..")
        || branch.contains("//")
        || branch.contains("@{")
        || branch.ends_with('/')
        || branch.ends_with('.')
        || branch.ends_with(".lock")
    {
        return false;
    }
    for part in branch.split('/') {
        if part.is_empty()
            || part.starts_with('.')
            || part.ends_with('.')
            || part.ends_with(".lock")
        {
            return false;
        }
    }
    true
}

pub fn worktree_slug(branch: &str) -> Option<String> {
    if !valid_branch_name(branch) {
        return None;
    }
    let mut slug = String::with_capacity(branch.len().min(limits::MAX_SLUG_CHARS));
    for c in branch.chars() {
        let mapped = if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            c
        } else {
            '-'
        };
        slug.push(mapped);
    }
    let trimmed = slug.trim_matches(['.', '-']);
    let truncated: String = trimmed.chars().take(limits::MAX_SLUG_CHARS).collect();
    let final_slug = truncated.trim_end_matches(['.', '-']);
    if final_slug.is_empty() || matches!(final_slug, "." | "..") {
        return None;
    }
    Some(final_slug.to_owned())
}

pub fn valid_folder_req_id(s: &str) -> bool {
    s.strip_prefix("fr_")
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn new_folder_req_id() -> String {
    let mut r = [0u8; 16];
    getrandom::fill(&mut r).expect("system random source");
    let mut s = String::with_capacity(35);
    s.push_str("fr_");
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
pub struct FolderProject {
    pub path: String,
    pub name: String,
    pub pinned: bool,
    pub live: u32,
    pub last_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_children: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderProjectsResult {
    pub home: String,
    pub pins: Vec<String>,
    pub projects: Vec<FolderProject>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseEntry {
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_children: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_git: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub live: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderBrowseResult {
    pub dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub exists: bool,
    pub entries: Vec<BrowseEntry>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderWorktree {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub parent_path: String,
    pub branch: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub live: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderWorktreesResult {
    pub worktrees: Vec<FolderWorktree>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderPinResult {
    pub pins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMkdirResult {
    pub path: String,
    pub name: String,
    pub created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderCreateWorktreeResult {
    pub worktree: FolderWorktree,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderRpcOp {
    Projects,
    Browse,
    Worktrees,
    Pin,
    Unpin,
    Mkdir,
    CreateWorktree,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderRpcErrorCode {
    Invalid,
    NotFound,
    Conflict,
    Forbidden,
    Limit,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderRpcError {
    pub code: FolderRpcErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderRpcReq {
    pub v: u8,
    pub req_id: String,
    pub machine: String,
    pub op: FolderRpcOp,
    #[serde(default)]
    pub args: Value,
}

impl FolderRpcReq {
    pub fn validate(&self) -> Result<(), String> {
        if self.v != FOLDER_V {
            return Err("unsupported folder rpc version".into());
        }
        if !valid_folder_req_id(&self.req_id) {
            return Err("invalid folder req_id".into());
        }
        if !valid_machine_id(&self.machine) {
            return Err("invalid machine id".into());
        }
        if !self.args.is_object() && !self.args.is_null() {
            return Err("folder rpc args must be an object".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderRpcRes {
    pub v: u8,
    pub req_id: String,
    pub machine: String,
    pub op: FolderRpcOp,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FolderRpcError>,
}

impl FolderRpcRes {
    pub fn ok(req_id: &str, machine: &str, op: FolderRpcOp, result: Value) -> Self {
        Self {
            v: FOLDER_V,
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
        op: FolderRpcOp,
        code: FolderRpcErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            v: FOLDER_V,
            req_id: req_id.to_owned(),
            machine: machine.to_owned(),
            op,
            ok: false,
            result: None,
            error: Some(FolderRpcError {
                code,
                message: message.into(),
            }),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.v != FOLDER_V {
            return Err("unsupported folder rpc response version".into());
        }
        if !valid_folder_req_id(&self.req_id) {
            return Err("invalid folder req_id".into());
        }
        if !valid_machine_id(&self.machine) {
            return Err("invalid machine id".into());
        }
        if self.ok {
            if self.result.is_none() || self.error.is_some() {
                return Err("malformed ok folder response".into());
            }
        } else if self.error.is_none() || self.result.is_some() {
            return Err("malformed error folder response".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_paths_segments_and_branches() {
        assert!(valid_folder_path("/"));
        assert!(valid_folder_path("~"));
        assert!(valid_folder_path("~/projects/app"));
        assert!(valid_folder_path("/workspace/project"));
        assert!(!valid_folder_path(""));
        assert!(!valid_folder_path("relative/path"));
        assert!(!valid_folder_path("/a\0b"));
        assert!(!valid_folder_path("/a\u{202e}b"));
        assert!(!valid_folder_path("/a\u{061c}b"));

        assert!(valid_dir_segment("my-folder"));
        assert!(valid_dir_segment(".hidden"));
        assert!(!valid_dir_segment(""));
        assert!(!valid_dir_segment("."));
        assert!(!valid_dir_segment(".."));
        assert!(!valid_dir_segment("a/b"));
        assert!(!valid_dir_segment("a\\b"));
        assert!(!valid_dir_segment("a\nb"));
        assert!(!valid_dir_segment("a\u{061c}b"));

        assert!(valid_branch_name("feat/11557-folder-picker"));
        assert!(valid_branch_name("main"));
        assert!(!valid_branch_name("-bad"));
        assert!(!valid_branch_name("a..b"));
        assert!(!valid_branch_name("a//b"));
        assert!(!valid_branch_name("a/.hidden"));
        assert!(!valid_branch_name("a/foo.lock"));
        assert!(!valid_branch_name("a/foo.lock/bar"));
        assert!(!valid_branch_name("feat/"));
        assert!(!valid_branch_name("feat."));

        assert_eq!(
            worktree_slug("feat/11557-folder-picker").as_deref(),
            Some("feat-11557-folder-picker")
        );
        assert!(worktree_slug("../bad").is_none());
    }

    #[test]
    fn req_and_res_roundtrip_and_validate() {
        let req_id = new_folder_req_id();
        assert!(valid_folder_req_id(&req_id));
        let req = FolderRpcReq {
            v: FOLDER_V,
            req_id: req_id.clone(),
            machine: "mx_0123456789abcdef".into(),
            op: FolderRpcOp::Browse,
            args: serde_json::json!({ "dir": "~" }),
        };
        req.validate().unwrap();
        let res = FolderRpcRes::ok(
            &req_id,
            "mx_0123456789abcdef",
            FolderRpcOp::Browse,
            serde_json::json!({ "dir": "/home/u", "exists": true, "entries": [] }),
        );
        res.validate().unwrap();
        let err = FolderRpcRes::err(
            &req_id,
            "mx_0123456789abcdef",
            FolderRpcOp::Mkdir,
            FolderRpcErrorCode::Conflict,
            "already exists",
        );
        err.validate().unwrap();
    }
}
