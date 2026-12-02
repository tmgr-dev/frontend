//! Versioned Manager Chat Artifacts contract (`chat.artifacts.v1`), shared by
//! `tmgr-runner`, `tmgr-cli`, `tmgr-chat-relay`, Desktop (`src-tauri`), and Mobile.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chat::{AuthorKind, ChatMessage, MessageKind, RoomRef};

pub const ARTIFACT_V: u8 = 1;
pub const RELAY_REQ_KIND: &str = "artifact_req";
pub const RELAY_RES_KIND: &str = "artifact_res";

pub mod limits {
    pub const MAX_NAME: usize = 128;
    pub const MAX_CONTENT_BYTES: usize = 512 * 1024;
    // Leave >= 20 KiB single-JSON and >= 60 KiB double-JSON headroom below the
    // relay payload caps so any accepted content fits inside a wrapped
    // ArtifactRpcReq / ArtifactDocument / ArtifactRpcRes envelope.
    pub const MAX_SINGLE_JSON_BYTES: usize = 620 * 1024;
    pub const MAX_DOUBLE_JSON_BYTES: usize = 900 * 1024;
    pub const MAX_RELAY_SINGLE_JSON_BYTES: usize = 640 * 1024;
    pub const MAX_RELAY_DOUBLE_JSON_BYTES: usize = 960 * 1024;
    pub const MAX_META_BYTES: u64 = 256 * 1024;
    pub const MAX_VERSIONS: u32 = 100;
    pub const MAX_ARTIFACTS_PER_ROOM: usize = 64;
    pub const MAX_SUMMARY_BYTES: usize = 256;
    pub const MAX_MIME_BYTES: usize = 128;
}

const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn valid_artifact_name(name: &str) -> bool {
    if name.is_empty() || name.len() > limits::MAX_NAME {
        return false;
    }
    if name.starts_with('.') || name.starts_with('-') || name.ends_with('.') || name.contains("..")
    {
        return false;
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name);
    if WINDOWS_RESERVED
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return false;
    }
    true
}

pub fn valid_artifact_mime(mime: &str) -> bool {
    if mime.is_empty() || mime.len() > limits::MAX_MIME_BYTES {
        return false;
    }
    let Some((top, sub)) = mime.split_once('/') else {
        return false;
    };
    if top.is_empty() || sub.is_empty() || sub.contains('/') {
        return false;
    }
    let ok = |part: &str| {
        part.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-')
        })
    };
    ok(top) && ok(sub)
}

pub fn valid_artifact_summary(summary: &str) -> bool {
    summary.len() <= limits::MAX_SUMMARY_BYTES && !summary.chars().any(char::is_control)
}

pub fn valid_artifact_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn valid_artifact_req_id(s: &str) -> bool {
    s.strip_prefix("ar_")
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn new_artifact_req_id() -> String {
    let mut r = [0u8; 16];
    getrandom::fill(&mut r).expect("system random source");
    let mut s = String::with_capacity(35);
    s.push_str("ar_");
    for b in r {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn infer_mime_from_name(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "yaml" | "yml" => "application/yaml",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "sql" => "application/sql",
        _ => "text/plain",
    }
}

/// Ensures UTF-8 content fits within both local IPC (1 MiB) and E2E relay
/// double-encoded `Plain` (1 MiB `PAD_BUCKETS` / 2 MiB `MAX_BODY_BYTES`).
pub fn fits_artifact_wire_budget(content: &str) -> bool {
    if content.len() > limits::MAX_CONTENT_BYTES {
        return false;
    }
    let Ok(single) = serde_json::to_string(content) else {
        return false;
    };
    if single.len() > limits::MAX_SINGLE_JSON_BYTES {
        return false;
    }
    let Ok(double) = serde_json::to_string(&single) else {
        return false;
    };
    double.len() <= limits::MAX_DOUBLE_JSON_BYTES
}

/// Checks a full serialized relay RPC JSON payload (request or response)
/// against both single-encoded and double-encoded `Plain.body` limits.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactAuthor {
    Agent,
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactAction {
    Created,
    Updated,
    RolledBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactVersionMeta {
    pub version: u32,
    pub mime: String,
    pub author: ArtifactAuthor,
    pub ts_ms: u64,
    pub size: u64,
    pub sha256: String,
    pub added_lines: u32,
    pub removed_lines: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolled_back_from: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactSummary {
    pub name: String,
    pub mime: String,
    pub latest_version: u32,
    pub version_count: u32,
    pub updated_at_ms: u64,
    pub updated_by: ArtifactAuthor,
    pub size: u64,
    pub added_lines: u32,
    pub removed_lines: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactDocument {
    pub name: String,
    pub mime: String,
    pub version: u32,
    pub latest_version: u32,
    pub author: ArtifactAuthor,
    pub ts_ms: u64,
    pub size: u64,
    pub sha256: String,
    pub added_lines: u32,
    pub removed_lines: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolled_back_from: Option<u32>,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactVersionsResult {
    pub name: String,
    pub mime: String,
    pub latest_version: u32,
    pub versions: Vec<ArtifactVersionMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactCard {
    pub v: u8,
    pub name: String,
    pub version: u32,
    pub action: ArtifactAction,
    pub author: ArtifactAuthor,
    pub added_lines: u32,
    pub removed_lines: u32,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolled_back_from: Option<u32>,
}

impl ArtifactCard {
    pub fn validate(&self, message: &ChatMessage) -> Result<(), String> {
        if self.v != ARTIFACT_V {
            return Err("invalid artifact card version".into());
        }
        if !valid_artifact_name(&self.name) {
            return Err("invalid artifact name".into());
        }
        if self.version == 0 || self.version > limits::MAX_VERSIONS {
            return Err("invalid artifact version".into());
        }
        if self.size as usize > limits::MAX_CONTENT_BYTES {
            return Err("artifact size exceeds limit".into());
        }
        if let Some(s) = &self.summary {
            if !valid_artifact_summary(s) {
                return Err("invalid artifact summary".into());
            }
        }
        match (self.action, self.rolled_back_from) {
            (ArtifactAction::RolledBack, Some(from)) if from >= 1 && from < self.version => {}
            (ArtifactAction::RolledBack, _) => {
                return Err("rolled_back artifact card requires valid rolled_back_from".into());
            }
            (_, Some(_)) => {
                return Err("rolled_back_from is only valid on rolled_back action".into());
            }
            _ => {}
        }
        if message.kind != MessageKind::Text
            || message.author.kind != AuthorKind::System
            || message.author.id != "runner"
            || message.author.machine.as_deref() != Some(message.room.machine.as_str())
            || message.secret_drop.is_some()
            || message.poll.is_some()
            || message.decision.is_some()
            || message.mention.is_some()
        {
            return Err("invalid artifact card message".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactListParams {
    pub room: RoomRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactListResult {
    pub artifacts: Vec<ArtifactSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactReadParams {
    pub room: RoomRef,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactWriteParams {
    pub room: RoomRef,
    pub name: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<ArtifactAuthor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactVersionsParams {
    pub room: RoomRef,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRollbackParams {
    pub room: RoomRef,
    pub name: String,
    pub target_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<ArtifactAuthor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactRpcOp {
    List,
    Read,
    Write,
    Versions,
    Rollback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactRpcErrorCode {
    Conflict,
    NotFound,
    Invalid,
    Limit,
    Forbidden,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRpcError {
    pub code: ArtifactRpcErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactRpcReq {
    pub v: u8,
    pub req_id: String,
    pub room: RoomRef,
    pub op: ArtifactRpcOp,
    #[serde(default)]
    pub args: Value,
}

impl ArtifactRpcReq {
    pub fn validate(&self) -> Result<(), String> {
        if self.v != ARTIFACT_V {
            return Err("unsupported artifact rpc version".into());
        }
        if !valid_artifact_req_id(&self.req_id) {
            return Err("invalid artifact req_id".into());
        }
        self.room.validate()?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactRpcRes {
    pub v: u8,
    pub req_id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ArtifactRpcError>,
}

impl ArtifactRpcRes {
    pub fn ok(req_id: impl Into<String>, result: Value) -> Self {
        Self {
            v: ARTIFACT_V,
            req_id: req_id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(
        req_id: impl Into<String>,
        code: ArtifactRpcErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            v: ARTIFACT_V,
            req_id: req_id.into(),
            ok: false,
            result: None,
            error: Some(ArtifactRpcError {
                code,
                message: message.into(),
            }),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.v != ARTIFACT_V {
            return Err("unsupported artifact rpc response version".into());
        }
        if !valid_artifact_req_id(&self.req_id) {
            return Err("invalid artifact req_id".into());
        }
        if self.ok && (self.result.is_none() || self.error.is_some()) {
            return Err("ok response must carry result only".into());
        }
        if !self.ok && (self.error.is_none() || self.result.is_some()) {
            return Err("error response must carry error only".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{new_message_id, Author, CHAT_V};
    use serde_json::json;

    #[test]
    fn artifact_name_validation_rejects_traversal_reserved_and_trailing_dots() {
        for ok in ["plan.md", "A_b-1.2.json", "spec", "report-2026.csv"] {
            assert!(valid_artifact_name(ok), "expected valid: {ok}");
        }
        for bad in [
            "",
            ".hidden",
            "-flag",
            "foo.",
            "a..b",
            "../etc/passwd",
            "dir/file.md",
            "dir\\file.md",
            "has space.md",
            "ctrl\nchar.md",
            "CON",
            "con.txt",
            "NUL.md",
            "com1",
            "LPT9.json",
            &"a".repeat(limits::MAX_NAME + 1),
        ] {
            assert!(!valid_artifact_name(bad), "expected invalid: {bad}");
        }
    }

    #[test]
    fn artifact_mime_validation_and_inference() {
        assert!(valid_artifact_mime("text/markdown"));
        assert!(valid_artifact_mime("application/vnd.api+json"));
        for bad in [
            "",
            "text",
            "TEXT/plain",
            "text/plain; charset=utf-8",
            "a/b/c",
        ] {
            assert!(!valid_artifact_mime(bad), "expected invalid mime: {bad}");
        }
        assert_eq!(infer_mime_from_name("plan.MD"), "text/markdown");
        assert_eq!(infer_mime_from_name("data.json"), "application/json");
        assert_eq!(infer_mime_from_name("query.sql"), "application/sql");
        assert_eq!(infer_mime_from_name("notes.txt"), "text/plain");
    }

    #[test]
    fn wire_budget_rejects_double_encoded_expansion() {
        assert!(fits_artifact_wire_budget(
            &"a".repeat(limits::MAX_CONTENT_BYTES)
        ));
        assert!(!fits_artifact_wire_budget(
            &"a".repeat(limits::MAX_CONTENT_BYTES + 1)
        ));
        // 200 KiB of control chars expands 6x -> 1.2 MiB in JSON, rejected!
        assert!(!fits_artifact_wire_budget(&"\x01".repeat(200 * 1024)));
        // 300 KiB of quotes expands 2x -> 600 KiB single, 4x -> 1.2 MiB double, rejected!
        assert!(!fits_artifact_wire_budget(&"\"".repeat(300 * 1024)));
    }

    #[test]
    fn artifact_card_validates_against_chat_message() {
        let mut msg = ChatMessage {
            v: CHAT_V,
            id: new_message_id(),
            room: RoomRef::session("mx_0123456789abcdef", "s_abcdefghij"),
            author: Author {
                kind: AuthorKind::System,
                id: "runner".into(),
                machine: Some("mx_0123456789abcdef".into()),
                device: None,
                agent: None,
            },
            ts_ms: 1_700_000_000_000,
            kind: MessageKind::Text,
            body_md: "Created artifact plan.md (v1, +10/-0)".into(),
            attachments: vec![],
            reply_to: None,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention: None,
            poll: None,
            secret_drop: None,
            artifact: Some(ArtifactCard {
                v: 1,
                name: "plan.md".into(),
                version: 1,
                action: ArtifactAction::Created,
                author: ArtifactAuthor::Agent,
                added_lines: 10,
                removed_lines: 0,
                size: 120,
                summary: Some("Initial draft".into()),
                rolled_back_from: None,
            }),
        };
        msg.validate().unwrap();

        // RolledBack requires rolled_back_from < version
        {
            let card = msg.artifact.as_mut().unwrap();
            card.action = ArtifactAction::RolledBack;
            card.version = 3;
            card.rolled_back_from = Some(1);
        }
        msg.validate().unwrap();

        msg.artifact.as_mut().unwrap().rolled_back_from = Some(3);
        assert!(msg.validate().is_err());

        // Non-runner author refused
        msg.artifact.as_mut().unwrap().rolled_back_from = Some(1);
        msg.author.kind = AuthorKind::Owner;
        assert!(msg.validate().is_err());
    }

    #[test]
    fn rpc_req_and_res_round_trip_and_validate() {
        let req_id = new_artifact_req_id();
        assert!(valid_artifact_req_id(&req_id));
        let req = ArtifactRpcReq {
            v: 1,
            req_id: req_id.clone(),
            room: RoomRef::manager("mx_0123456789abcdef"),
            op: ArtifactRpcOp::List,
            args: json!({}),
        };
        req.validate().unwrap();
        let res = ArtifactRpcRes::ok(&req_id, json!({"artifacts": []}));
        res.validate().unwrap();
        let err = ArtifactRpcRes::err(&req_id, ArtifactRpcErrorCode::Conflict, "stale");
        err.validate().unwrap();
    }

    #[test]
    fn max_budget_content_fits_wrapped_relay_req_and_res() {
        // Construct worst-case escapable content near the 620 KiB single-JSON
        // and 900 KiB double-JSON limits (each `"` expands 2x single, 4x double;
        // each `\x00` expands 6x single, 7x double).
        let mut content = "\x00".repeat(100_000);
        // 100k NUL bytes -> 600,002 single-JSON bytes, 700,006 double-JSON bytes.
        assert!(fits_artifact_wire_budget(&content));
        content.push_str(&"a".repeat(19_000));
        assert!(fits_artifact_wire_budget(&content));

        let name = format!("{}.md", "a".repeat(limits::MAX_NAME - 3));
        let mime = format!("text/{}", "x".repeat(limits::MAX_MIME_BYTES - 5));
        let summary = "\"".repeat(limits::MAX_SUMMARY_BYTES);
        assert!(valid_artifact_name(&name));
        assert!(valid_artifact_mime(&mime));
        assert!(valid_artifact_summary(&summary));

        let req_id = new_artifact_req_id();
        let req = ArtifactRpcReq {
            v: ARTIFACT_V,
            req_id: req_id.clone(),
            room: RoomRef::session("mx_0123456789abcdef", "s_abcdefghij"),
            op: ArtifactRpcOp::Write,
            args: json!({
                "name": name,
                "content": content,
                "mime": mime,
                "summary": summary,
                "expected_version": 99,
            }),
        };
        assert!(fits_relay_payload_budget(
            &serde_json::to_value(&req).unwrap()
        ));

        let doc = ArtifactDocument {
            name,
            mime,
            version: 100,
            latest_version: 100,
            author: ArtifactAuthor::User,
            ts_ms: u64::MAX,
            size: content.len() as u64,
            sha256: "f".repeat(64),
            added_lines: u32::MAX,
            removed_lines: u32::MAX,
            summary: Some(summary),
            rolled_back_from: Some(99),
            content,
        };
        let res = ArtifactRpcRes::ok(&req_id, serde_json::to_value(&doc).unwrap());
        assert!(fits_relay_payload_budget(
            &serde_json::to_value(&res).unwrap()
        ));
    }
}
