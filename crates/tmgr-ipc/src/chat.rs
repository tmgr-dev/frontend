//! Manager chat contract (`chat.v1`): the message envelope shared by the runner,
//! the desktop app, the relay (as sealed plaintext) and the mobile app, plus the
//! local IPC request and push types. JSON schema: `schema/chat-message.v1.json`.
//!
//! Compatibility: readers ignore unknown fields; an unknown `kind` decodes to
//! `Other` and renders like `system`; an unknown room or author kind is refused.

use serde::{Deserialize, Serialize};

pub const CHAT_V: u32 = 1;
pub const PUSH_TYPE: &str = "chat";

pub mod method {
    pub const ROOMS: &str = "chat.rooms";
    pub const HISTORY: &str = "chat.history";
    pub const SEND: &str = "chat.send";
    pub const SEARCH: &str = "chat.search";
    pub const SUBSCRIBE: &str = "chat.subscribe";
    pub const RELAY_SELF: &str = "chat.relay_self";
    pub const QUEUED: &str = "chat.queued";
    pub const QUEUED_WHY: &str = "chat.queued_why";
    pub const CANCEL: &str = "chat.cancel";
    pub const MENTION_INJECT: &str = "chat.mention_inject";
    pub const BLOB_PUT: &str = "chat.blob.put";
    pub const BLOB_GET: &str = "chat.blob.get";
    pub const POLL_ANSWER: &str = "chat.poll_answer";
    pub const SECRET_PUBLISH: &str = "chat.secret_publish";
    pub const SECRET_PREFLIGHT: &str = "chat.secret_preflight";
    pub const SUBMIT_DRAFT: &str = "chat.submit_draft";
    pub const CLEAR_DRAFT: &str = "chat.clear_draft";
    pub const DISMISS_QUESTION: &str = "chat.dismiss_question";
    pub const DISMISS_ALL_QUESTIONS: &str = "chat.dismiss_all_questions";
    pub const RESOLVE_DIALOG: &str = "chat.resolve_dialog";
    pub const INTERRUPT: &str = "chat.interrupt";
    pub const LIFECYCLE: &str = "chat.lifecycle";
    pub const PROPOSE_REMOTE_SPAWN: &str = "chat.propose_remote_spawn";
    pub const SPAWN_TARGETS: &str = "chat.spawn_targets";
    pub const START_MANAGER: &str = "chat.start_manager";
    pub const ARTIFACT_LIST: &str = "chat.artifact.list";
    pub const ARTIFACT_READ: &str = "chat.artifact.read";
    pub const ARTIFACT_WRITE: &str = "chat.artifact.write";
    pub const ARTIFACT_VERSIONS: &str = "chat.artifact.versions";
    pub const ARTIFACT_ROLLBACK: &str = "chat.artifact.rollback";
}

pub mod limits {
    pub const MAX_BODY: usize = 64 << 10;
    pub const MAX_ATTACHMENTS: usize = 16;
    pub const MAX_NAME: usize = 255;
    pub const MAX_ID: usize = 64;
    pub const MAX_HISTORY: u32 = 500;
    pub const MAX_QUERY: usize = 256;
    pub const MAX_MODEL: usize = 128;
    pub const MAX_SPAWN_REQUEST: usize = 16 << 10;
    pub const MAX_SPAWN_SUMMARY: usize = 2048;
    pub const MAX_POLL_QUESTIONS: usize = 4;
    pub const MAX_POLL_OPTIONS: usize = 8;
    pub const MAX_POLL_LABEL: usize = 200;
    pub const MAX_POLL_DESCRIPTION: usize = 500;
    pub const MAX_POLL_HEADER: usize = 60;
    pub const MAX_POLL_QUESTION: usize = 500;
    pub const MAX_POLL_OTHER: usize = 1000;
    pub const MAX_POLL_CLOSED: usize = 300;
    pub const MAX_TERMINAL_DRAFT: usize = 2000;
    pub const MAX_OPEN_QUESTIONS: usize = 32;
    pub const MAX_QUESTION_TEXT: usize = 300;
    pub const MAX_QUESTION_CONTEXT: usize = 600;
    pub const MAX_DIALOG_TITLE: usize = 200;
    pub const MAX_DIALOG_BODY: usize = 2000;
    pub const MAX_DIALOG_WARNING: usize = 400;
    pub const MAX_DIALOG_QUESTION: usize = 300;
    pub const MAX_DIALOG_OPTIONS: usize = 8;
    pub const MAX_DIALOG_OPTION_KEY: usize = 16;
    pub const MAX_DIALOG_OPTION_LABEL: usize = 200;
    pub const MAX_DIALOG_PRESENCE_FPS: usize = 16;
    pub const MAX_DIALOG_PRESENCE_SIG: usize = 256;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub v: u32,
    pub id: String,
    pub room: RoomRef,
    pub author: Author,
    pub ts_ms: u64,
    pub kind: MessageKind,
    pub body_md: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<DecisionRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_meta: Option<SessionMeta>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user_turn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention: Option<MentionRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<PollMsg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_drop: Option<SecretDrop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<crate::artifacts::ArtifactCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog_ref: Option<DialogRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogRef {
    pub session: String,
    pub dialog_id: String,
}

impl DialogRef {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_token(&self.session) {
            return Err("invalid dialog_ref session".into());
        }
        if !valid_dialog_id(&self.dialog_id) {
            return Err("invalid dialog_ref dialog_id".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretContentKind {
    Text,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretDrop {
    pub v: u8,
    pub content_kind: SecretContentKind,
    pub expires_at_ms: u64,
    pub cap_sha256: String,
}

impl SecretDrop {
    pub fn validate(&self, message: &ChatMessage) -> Result<(), String> {
        if self.v != 1 || !valid_sha256(&self.cap_sha256) {
            return Err("invalid secret card".into());
        }
        if self.expires_at_ms <= message.ts_ms
            || self.expires_at_ms > message.ts_ms.saturating_add(3_720_000)
        {
            return Err("invalid secret expiry".into());
        }
        let body = match self.content_kind {
            SecretContentKind::Text => "One-time secret",
            SecretContentKind::File => "One-time file",
        };
        if message.kind != MessageKind::Text
            || message.author.kind != AuthorKind::System
            || message.author.id != "runner"
            || message.room.kind != RoomKind::Manager
            || message.body_md != body
            || !message.attachments.is_empty()
            || message.reply_to.is_some()
            || message.decision.is_some()
            || message.poll.is_some()
            || message.dialog_ref.is_some()
            || message.session_meta.is_some()
            || message.user_turn
            || message.mention.is_some()
            || message.author.machine.as_deref() != Some(message.room.machine.as_str())
            || message.author.device.is_some()
            || message.author.agent.is_some()
        {
            return Err("invalid secret card message".into());
        }
        Ok(())
    }
}

/// Sensitive payload delivered only as a sealed `secret_cap` packet, never in chat history.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretCap {
    pub v: u8,
    pub card_id: String,
    pub room: RoomRef,
    pub url: String,
    pub expires_at_ms: u64,
}

impl Drop for SecretCap {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.url);
    }
}

/// Local CLI-to-runner request. The bearer URL must never enter logs or chat history.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretPublishParams {
    pub origin_session: String,
    pub expected_machine: String,
    pub url: String,
    pub content_kind: SecretContentKind,
    pub expires_at_ms: u64,
}

impl Drop for SecretPublishParams {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.url);
    }
}

/// Recursively zeroize all string buffers inside a JSON value.
pub fn zeroize_json_value(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::String(s) => zeroize::Zeroize::zeroize(s),
        serde_json::Value::Array(items) => {
            for item in items {
                zeroize_json_value(item);
            }
        }
        serde_json::Value::Object(map) => {
            for val in map.values_mut() {
                zeroize_json_value(val);
            }
        }
        _ => {}
    }
}

/// RAII wrapper that zeroizes all nested JSON strings on drop.
pub struct ZeroizingJson(pub serde_json::Value);

impl std::ops::Deref for ZeroizingJson {
    type Target = serde_json::Value;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for ZeroizingJson {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for ZeroizingJson {
    fn drop(&mut self) {
        zeroize_json_value(&mut self.0);
    }
}

#[derive(Serialize, Deserialize)]
pub struct SecretPreflightParams {
    pub origin_session: String,
    pub expected_machine: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SecretPublishResult {
    pub card_id: String,
    pub queued_devices: usize,
}

impl SecretCap {
    pub fn validate(&self) -> Result<(), String> {
        if self.v != 1 || !valid_message_id(&self.card_id) {
            return Err("invalid secret capability".into());
        }
        self.room.validate()?;
        if self.room.kind != RoomKind::Manager || self.room.session.is_some() {
            return Err("invalid secret capability room".into());
        }
        let prefix = if self.url.starts_with("https://onetime.aow.space/v/#") {
            "https://onetime.aow.space/v/#"
        } else if self.url.starts_with("https://onetime.aow.space/f/#") {
            "https://onetime.aow.space/f/#"
        } else {
            return Err("invalid secret capability host".into());
        };
        let fragment = &self.url[prefix.len()..];
        if fragment.len() != 42
            || !fragment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("invalid secret capability link".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionRef {
    pub id: String,
    pub target: RoomRef,
    pub target_title: String,
    pub state: MentionState,
    pub hop: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MentionState {
    Queued,
    Sent,
    Answering,
    Answered,
    Busy,
    Offline,
    Timeout,
    Interrupted,
    Expired,
    Refused,
    RateLimited,
    Cancelled,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionReq {
    pub target: RoomRef,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed_risky: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionTarget {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub risky: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionInjectParams {
    pub room: RoomRef,
    pub mention_id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed_risky: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl SessionMeta {
    pub fn validate(&self) -> Result<(), String> {
        if self.context_pct.is_some_and(|p| p > 100) {
            return Err("session_meta.context_pct must be 0 to 100".into());
        }
        if self.agent.as_deref().is_some_and(|a| !valid_token(a)) {
            return Err("invalid session_meta.agent".into());
        }
        if self.model.as_deref().is_some_and(|m| {
            m.is_empty() || m.len() > limits::MAX_MODEL || !m.bytes().all(|b| b.is_ascii_graphic())
        }) {
            return Err("invalid session_meta.model".into());
        }
        if self.effort.as_deref().is_some_and(|e| {
            !matches!(
                e,
                "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
            )
        }) {
            return Err("invalid session_meta.effort".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoomRef {
    pub kind: RoomKind,
    pub machine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    Manager,
    Session,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub kind: AuthorKind,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorKind {
    Owner,
    Manager,
    Session,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Text,
    Decision,
    System,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionRef {
    pub card_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn: Option<SpawnCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permit: Option<PermitCardMsg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermitCardMsg {
    pub session: String,
    pub runner_id: String,
    pub runner_fp: String,
    pub nonce: String,
    pub exp_ms: u64,
    pub req_sha256: String,
    pub reissue: u8,
    pub agent: String,
    pub tool: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub danger: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_label: Option<String>,
    #[serde(default)]
    pub desktop_ok: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presence_fps: Vec<String>,
}

fn default_true() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollMsg {
    pub card_id: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<PollQuestion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<String>,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub can_answer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollQuestion {
    pub header: String,
    pub question: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multi_select: bool,
    pub options: Vec<PollOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollAnswer {
    pub v: u8,
    pub card_id: String,
    pub answers: Vec<PollPick>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollAnswerResult {
    pub accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollPick {
    pub question_idx: u8,
    #[serde(default)]
    pub choices: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

impl PollMsg {
    fn validate(&self) -> Result<(), String> {
        if !valid_token(&self.card_id) {
            return Err("invalid poll card id".into());
        }
        if !valid_token(&self.session) {
            return Err("invalid poll session".into());
        }
        let short = |s: &Option<String>| {
            s.as_ref()
                .is_some_and(|t| t.len() > limits::MAX_POLL_CLOSED)
        };
        if short(&self.closed) || short(&self.picked) || short(&self.why_not) {
            return Err("poll status text too long".into());
        }
        if self.closed.is_some() {
            if !self.questions.is_empty() {
                return Err("a closed poll has no questions".into());
            }
            return Ok(());
        }
        if self.picked.is_some() {
            return Err("poll.picked needs poll.closed".into());
        }
        if self.questions.is_empty() || self.questions.len() > limits::MAX_POLL_QUESTIONS {
            return Err("a poll needs 1 to 4 questions".into());
        }
        self.questions.iter().try_for_each(PollQuestion::validate)
    }
}

impl PollQuestion {
    fn validate(&self) -> Result<(), String> {
        if self.header.len() > limits::MAX_POLL_HEADER {
            return Err("poll header too long".into());
        }
        if self.question.is_empty() || self.question.len() > limits::MAX_POLL_QUESTION {
            return Err("invalid poll question".into());
        }
        if self.options.is_empty() || self.options.len() > limits::MAX_POLL_OPTIONS {
            return Err("a poll question needs 1 to 8 options".into());
        }
        for o in &self.options {
            if o.label.is_empty() || o.label.len() > limits::MAX_POLL_LABEL {
                return Err("invalid poll option label".into());
            }
            if o.description.len() > limits::MAX_POLL_DESCRIPTION {
                return Err("poll option description too long".into());
            }
        }
        Ok(())
    }
}

impl PollAnswer {
    pub fn validate(&self) -> Result<(), String> {
        if self.v != 1 {
            return Err(format!("unsupported poll answer version {}", self.v));
        }
        if !valid_token(&self.card_id) {
            return Err("invalid poll card id".into());
        }
        if self.answers.is_empty() || self.answers.len() > limits::MAX_POLL_QUESTIONS {
            return Err("a poll answer needs 1 to 4 picks".into());
        }
        for p in &self.answers {
            if p.choices.len() > limits::MAX_POLL_OPTIONS {
                return Err("too many poll choices".into());
            }
            let mut seen = p.choices.clone();
            seen.sort_unstable();
            seen.dedup();
            if seen.len() != p.choices.len() {
                return Err("duplicate poll choice".into());
            }
            match p.other.as_deref() {
                Some(t) if t.len() > limits::MAX_POLL_OTHER => {
                    return Err("poll other text too long".into())
                }
                Some(t) if t.chars().any(char::is_control) => {
                    return Err("poll other text has control characters".into())
                }
                Some("") | None if p.choices.is_empty() => return Err("an empty poll pick".into()),
                _ => {}
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnCard {
    pub summary: String,
    pub request: String,
    pub nonce: String,
    pub exp_ms: u64,
    pub target_id: String,
    pub target_fp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}

impl SpawnCard {
    fn validate(&self) -> Result<(), String> {
        let lower_hex = |s: &str, n: usize| {
            s.len() == n && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        };
        if !lower_hex(&self.nonce, 32) {
            return Err("invalid spawn nonce".into());
        }
        if !valid_sha256(&self.target_fp) {
            return Err("invalid spawn target_fp".into());
        }
        if !valid_token(&self.target_id) {
            return Err("invalid spawn target_id".into());
        }
        if self.request.is_empty() || self.request.len() > limits::MAX_SPAWN_REQUEST {
            return Err("invalid spawn request".into());
        }
        if self.summary.len() > limits::MAX_SPAWN_SUMMARY {
            return Err("spawn summary too long".into());
        }
        if self.proposed_by.as_ref().is_some_and(|p| p.len() > 256)
            || self.prompt.as_ref().is_some_and(|p| p.len() > 1000)
        {
            return Err("spawn card detail too long".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalDraft {
    pub text: String,
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clearable: bool,
}

pub fn valid_draft_fingerprint(fp: &str) -> bool {
    fp.len() == 16 && fp.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

impl TerminalDraft {
    pub fn validate(&self) -> Result<(), String> {
        if self.text.is_empty() || self.text.len() > limits::MAX_TERMINAL_DRAFT {
            return Err("invalid terminal draft text length".into());
        }
        if self.text.chars().any(|c| c.is_control() && c != '\n') {
            return Err("terminal draft contains invalid control characters".into());
        }
        if !valid_draft_fingerprint(&self.fingerprint) {
            return Err("invalid terminal draft fingerprint".into());
        }
        if self.truncated && self.clearable {
            return Err("truncated terminal draft cannot be clearable".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftActionParams {
    pub room: RoomRef,
    pub expected_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenQuestion {
    pub id: String,
    pub text: String,
    pub asked_s: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub context: String,
}

pub fn valid_question_id(id: &str) -> bool {
    id.len() == 12 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

impl OpenQuestion {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_question_id(&self.id) {
            return Err("invalid open question id".into());
        }
        if self.text.is_empty() || self.text.len() > limits::MAX_QUESTION_TEXT {
            return Err("invalid open question text length".into());
        }
        if self.text.chars().any(char::is_control) {
            return Err("open question text contains control characters".into());
        }
        if self.context.len() > limits::MAX_QUESTION_CONTEXT {
            return Err("invalid open question context length".into());
        }
        if self.context.chars().any(|c| c.is_control() && c != '\n') {
            return Err("open question context contains invalid control characters".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DismissQuestionParams {
    pub room: RoomRef,
    pub question_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DismissAllQuestionsParams {
    pub room: RoomRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractiveDialogOption {
    pub index: u8,
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractiveDialog {
    pub dialog_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    pub question: String,
    pub options: Vec<InteractiveDialogOption>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancelable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dangerous: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<DialogPresence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogPresence {
    pub runner_id: String,
    pub runner_fp: String,
    pub nonce: String,
    pub exp_ms: u64,
    pub fps: Vec<String>,
}

impl DialogPresence {
    pub fn validate(&self) -> Result<(), String> {
        let ok = tmgr_spawn_auth::is_target_id(&self.runner_id)
            && tmgr_spawn_auth::is_hex_lower(&self.runner_fp, 64)
            && tmgr_spawn_auth::is_dialog_nonce(&self.nonce)
            && self.exp_ms > 0
            && self.exp_ms < 1 << 53
            && (1..=limits::MAX_DIALOG_PRESENCE_FPS).contains(&self.fps.len())
            && self
                .fps
                .iter()
                .all(|f| tmgr_spawn_auth::is_hex_lower(f, 64));
        ok.then_some(())
            .ok_or_else(|| "invalid interactive dialog presence challenge".into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogPresenceProof {
    pub device_fp: String,
    pub sig: String,
}

impl DialogPresenceProof {
    pub fn validate(&self) -> Result<(), String> {
        let ok = tmgr_spawn_auth::is_hex_lower(&self.device_fp, 64)
            && (1..=limits::MAX_DIALOG_PRESENCE_SIG).contains(&self.sig.len())
            && self
                .sig
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
        ok.then_some(())
            .ok_or_else(|| "invalid dialog presence proof".into())
    }
}

pub fn validate_dialog_presence_proof(
    presence: Option<&DialogPresenceProof>,
    option_index: Option<u8>,
) -> Result<(), String> {
    match presence {
        None => Ok(()),
        Some(_) if option_index.is_none() => Err("a presence proof needs an option_index".into()),
        Some(p) => p.validate(),
    }
}

pub fn valid_dialog_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn validate_resolve_dialog(
    dialog_id: &str,
    option_index: Option<u8>,
    cancel: Option<bool>,
) -> Result<(), String> {
    if !valid_dialog_id(dialog_id) {
        return Err("invalid dialog_id".into());
    }
    match (option_index, cancel) {
        (Some(i), None) if (i as usize) < limits::MAX_DIALOG_OPTIONS => Ok(()),
        (None, Some(true)) => Ok(()),
        _ => Err("resolve_dialog requires either a valid option_index or cancel=true".into()),
    }
}

impl InteractiveDialog {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_dialog_id(&self.dialog_id) {
            return Err("invalid interactive dialog id".into());
        }
        if self.title.is_empty() || self.title.len() > limits::MAX_DIALOG_TITLE {
            return Err("invalid interactive dialog title length".into());
        }
        if self.title.chars().any(char::is_control) {
            return Err("interactive dialog title contains control characters".into());
        }
        if let Some(body) = &self.body {
            if body.is_empty() || body.len() > limits::MAX_DIALOG_BODY {
                return Err("invalid interactive dialog body length".into());
            }
            if body.chars().any(|c| c.is_control() && c != '\n') {
                return Err("interactive dialog body contains control characters".into());
            }
        }
        if let Some(warning) = &self.warning {
            if warning.is_empty() || warning.len() > limits::MAX_DIALOG_WARNING {
                return Err("invalid interactive dialog warning length".into());
            }
            if warning.chars().any(|c| c.is_control() && c != '\n') {
                return Err("interactive dialog warning contains control characters".into());
            }
        }
        if self.question.is_empty() || self.question.len() > limits::MAX_DIALOG_QUESTION {
            return Err("invalid interactive dialog question length".into());
        }
        if self.question.chars().any(char::is_control) {
            return Err("interactive dialog question contains control characters".into());
        }
        if self.options.is_empty() || self.options.len() > limits::MAX_DIALOG_OPTIONS {
            return Err("invalid interactive dialog options count".into());
        }
        let mut selected_count = 0usize;
        for (i, opt) in self.options.iter().enumerate() {
            if opt.index as usize != i {
                return Err("interactive dialog option index must be sequential".into());
            }
            if opt.key.is_empty() || opt.key.len() > limits::MAX_DIALOG_OPTION_KEY {
                return Err("invalid interactive dialog option key length".into());
            }
            if opt.key.chars().any(char::is_control) {
                return Err("interactive dialog option key contains control characters".into());
            }
            if opt.label.is_empty() || opt.label.len() > limits::MAX_DIALOG_OPTION_LABEL {
                return Err("invalid interactive dialog option label length".into());
            }
            if opt.label.chars().any(char::is_control) {
                return Err("interactive dialog option label contains control characters".into());
            }
            if opt.selected {
                selected_count += 1;
            }
        }
        if selected_count > 1 {
            return Err("interactive dialog cannot have multiple selected options".into());
        }
        if let Some(p) = &self.presence {
            if !self.dangerous {
                return Err("interactive dialog presence needs a dangerous prompt".into());
            }
            p.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveDialogParams {
    pub room: RoomRef,
    pub dialog_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_index: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<DialogPresenceProof>,
}

impl ResolveDialogParams {
    pub fn validate(&self) -> Result<(), String> {
        self.room.validate()?;
        if self.room.kind != RoomKind::Session {
            return Err("resolve_dialog requires a session room".into());
        }
        validate_resolve_dialog(&self.dialog_id, self.option_index, self.cancel)?;
        validate_dialog_presence_proof(self.presence.as_ref(), self.option_index)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterruptParams {
    pub room: RoomRef,
}

impl InterruptParams {
    pub fn validate(&self) -> Result<(), String> {
        self.room.validate()?;
        if self.room.kind != RoomKind::Session {
            return Err("interrupt requires a session room".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleOp {
    Resume,
    Restart,
    Fork,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LifecycleParams {
    pub room: RoomRef,
    pub op: LifecycleOp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_sandbox: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bypass: Option<bool>,
}

impl LifecycleParams {
    pub fn validate(&self) -> Result<(), String> {
        self.room.validate()?;
        if self.room.kind != RoomKind::Session {
            return Err("lifecycle requires a session room".into());
        }
        if self.op == LifecycleOp::Fork && (self.no_sandbox.is_some() || self.bypass.is_some()) {
            return Err("unexpected no_sandbox or bypass field for fork".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomInfo {
    pub room: RoomRef,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort_options: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<ChatMessage>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unrestricted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention: Option<MentionTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_draft: Option<TerminalDraft>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<OpenQuestion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_dialog: Option<InteractiveDialog>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_capture_blocked"
    )]
    pub capture_blocked: Option<CaptureBlocked>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_hit: Option<crate::api::LimitHit>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub switch_bypass: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_sandbox: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bypass: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager_running: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_handoff_from"
    )]
    pub handoff_from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartManagerReq {
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartManagerRes {
    pub session_id: String,
    pub name: String,
    pub agent: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owner_message_only: bool,
}

fn lenient_capture_blocked<'de, D>(d: D) -> Result<Option<CaptureBlocked>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<serde_json::Value>::deserialize(d)?.and_then(|v| serde_json::from_value(v).ok()))
}

fn lenient_handoff_from<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<serde_json::Value>::deserialize(d)?
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|s| valid_token(s)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureAgent {
    Claude,
    Codex,
    Agy,
    Opencode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureState {
    Unset,
    Denied,
    Granted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureBlocked {
    pub agent: CaptureAgent,
    pub state: CaptureState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryParams {
    pub room: RoomRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendParams {
    pub room: RoomRef,
    pub body_md: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention: Option<MentionReq>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobPutParams {
    pub v: u32,
    pub sha256: String,
    pub size: u64,
    pub part: u32,
    pub parts: u32,
    pub data: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobPutResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub have: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complete: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobGetParams {
    pub v: u32,
    pub sha256: String,
    #[serde(default)]
    pub part: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobGetResult {
    pub size: u64,
    pub part: u32,
    pub parts: u32,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedParams {
    pub room: RoomRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelParams {
    pub room: RoomRef,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelaySelf {
    pub id: String,
    pub device_id: String,
    pub fp: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchParams {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPush {
    pub message: ChatMessage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityState {
    Working,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatActivity {
    pub v: u32,
    pub room: RoomRef,
    pub state: ActivityState,
    pub current: Option<String>,
    pub used: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<ToolCall>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    #[serde(default)]
    pub n: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub running: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub error: bool,
}

pub fn new_message_id() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    message_id_at(now, rand10())
}

fn rand10() -> [u8; 10] {
    let mut r = [0u8; 10];
    getrandom::fill(&mut r).expect("system random source");
    r
}

pub fn message_id_at(ms: u64, random: [u8; 10]) -> String {
    let mut s = format!("m_{:012x}", ms & 0xffff_ffff_ffff);
    for b in random {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn valid_message_id(s: &str) -> bool {
    s.strip_prefix("m_")
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn valid_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= limits::MAX_ID
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

fn valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

impl RoomRef {
    pub fn manager(machine: &str) -> RoomRef {
        RoomRef {
            kind: RoomKind::Manager,
            machine: machine.into(),
            session: None,
        }
    }

    pub fn session(machine: &str, session: &str) -> RoomRef {
        RoomRef {
            kind: RoomKind::Session,
            machine: machine.into(),
            session: Some(session.into()),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !valid_token(&self.machine) {
            return Err("room.machine must be 1 to 64 characters of A-Za-z0-9._-".into());
        }
        match (self.kind, self.session.as_deref()) {
            (RoomKind::Manager, None) => Ok(()),
            (RoomKind::Manager, Some(_)) => Err("a manager room has no session".into()),
            (RoomKind::Session, Some(s)) if valid_token(s) => Ok(()),
            (RoomKind::Session, _) => Err("a session room needs a valid session id".into()),
        }
    }
}

impl ChatMessage {
    pub fn validate(&self) -> Result<(), String> {
        if self.v != CHAT_V {
            return Err(format!("unsupported chat version {}", self.v));
        }
        if !valid_message_id(&self.id) {
            return Err("invalid message id".into());
        }
        self.room.validate()?;
        if !valid_token(&self.author.id) {
            return Err("invalid author id".into());
        }
        for t in [
            &self.author.machine,
            &self.author.device,
            &self.author.agent,
        ]
        .into_iter()
        .flatten()
        {
            if !valid_token(t) {
                return Err("invalid author machine, device or agent".into());
            }
        }
        if self.body_md.len() > limits::MAX_BODY {
            return Err("body_md is too large".into());
        }
        if self.attachments.len() > limits::MAX_ATTACHMENTS {
            return Err("too many attachments".into());
        }
        for a in &self.attachments {
            if a.name.is_empty()
                || a.name.len() > limits::MAX_NAME
                || a.name.contains(['/', '\\', '\0'])
            {
                return Err("invalid attachment name".into());
            }
            if a.mime.is_empty() || a.mime.len() > limits::MAX_NAME {
                return Err("invalid attachment mime".into());
            }
            if !valid_sha256(&a.sha256) {
                return Err("attachment sha256 must be 64 lowercase hex characters".into());
            }
        }
        if self
            .reply_to
            .as_deref()
            .is_some_and(|r| !valid_message_id(r))
        {
            return Err("invalid reply_to".into());
        }
        if let Some(meta) = &self.session_meta {
            meta.validate()?;
        }
        if let Some(m) = &self.mention {
            m.target.validate()?;
            if !valid_message_id(&m.id) {
                return Err("invalid mention id".into());
            }
        }
        if let Some(p) = &self.poll {
            p.validate()?;
            if self.kind != MessageKind::Text {
                return Err("a poll is only valid on a text message".into());
            }
            if !p.questions.is_empty() && self.author.kind != AuthorKind::Manager {
                return Err("a poll card must be authored by the manager".into());
            }
        }
        if let Some(d) = &self.dialog_ref {
            d.validate()?;
            if self.kind != MessageKind::Text {
                return Err("a dialog_ref is only valid on a text message".into());
            }
            if self.author.kind != AuthorKind::Manager {
                return Err("a dialog_ref must be authored by the manager".into());
            }
        }
        if let Some(secret) = &self.secret_drop {
            secret.validate(self)?;
        }
        if let Some(artifact) = &self.artifact {
            artifact.validate(self)?;
        }
        match (&self.kind, &self.decision) {
            (MessageKind::Decision, None) => {
                Err("a decision message needs decision.card_id".into())
            }
            (_, Some(d)) if !valid_token(&d.card_id) => Err("invalid decision card id".into()),
            (MessageKind::Decision, Some(d)) => {
                d.spawn.as_ref().map_or(Ok(()), SpawnCard::validate)
            }
            (_, Some(d)) if d.spawn.is_some() => Err("spawn is only valid on a decision".into()),
            _ => Ok(()),
        }
    }

    pub fn renders_as_system(&self) -> bool {
        matches!(self.kind, MessageKind::System | MessageKind::Other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const SCHEMA: &str = include_str!("../schema/chat-message.v1.json");

    #[test]
    fn lifecycle_params_need_a_session_room_and_a_known_op() {
        let ok: LifecycleParams = serde_json::from_value(json!({
            "room": {"kind": "session", "machine": "mx_7f3a", "session": "s_abcdefghij"},
            "op": "restart"
        }))
        .unwrap();
        assert_eq!(ok.op, LifecycleOp::Restart);
        ok.validate().unwrap();
        let manager = LifecycleParams {
            room: RoomRef::manager("mx_7f3a"),
            ..ok.clone()
        };
        assert!(manager.validate().is_err());
        assert!(serde_json::from_value::<LifecycleParams>(json!({
            "room": {"kind": "session", "machine": "mx_7f3a", "session": "s_abcdefghij"},
            "op": "close"
        }))
        .is_err());
    }

    fn examples() -> Vec<Value> {
        vec![
            json!({
                "v": 1, "id": "m_0190a1b2c3d4aabbccddeeff00112233",
                "room": {"kind": "manager", "machine": "mx_7f3a"},
                "author": {"kind": "owner", "id": "owner", "device": "d_iphone1"},
                "ts_ms": 1795000000000u64, "kind": "text",
                "body_md": "Status of **TM-12**?"
            }),
            json!({
                "v": 1, "id": "m_0190a1b2c3d5aabbccddeeff00112233",
                "room": {"kind": "session", "machine": "mx_7f3a", "session": "s_abcdefghij"},
                "author": {"kind": "session", "id": "s_abcdefghij", "machine": "mx_7f3a", "agent": "codex"},
                "ts_ms": 1795000000100u64, "kind": "text", "body_md": "Done, tests green.",
                "session_meta": {"context_pct": 42, "context_tokens": 84000, "agent": "codex", "model": "gpt-5-codex"},
                "reply_to": "m_0190a1b2c3d4aabbccddeeff00112233",
                "attachments": [{"name": "diff.patch", "mime": "text/x-diff", "size": 120,
                    "sha256": "a".repeat(64)}]
            }),
            json!({
                "v": 1, "id": "m_0190a1b2c3d6aabbccddeeff00112233",
                "room": {"kind": "manager", "machine": "mx_7f3a"},
                "author": {"kind": "manager", "id": "s_manager01", "machine": "mx_7f3a", "agent": "claude-code"},
                "ts_ms": 1795000000200u64, "kind": "decision", "body_md": "Which database?",
                "decision": {"card_id": "c_0190a1b2c3d4aabbccddeeff00112233"}
            }),
            json!({
                "v": 1, "id": "m_0190a1b2c3d7aabbccddeeff00112233",
                "room": {"kind": "manager", "machine": "mx_7f3a"},
                "author": {"kind": "system", "id": "runner"},
                "ts_ms": 1795000000300u64, "kind": "system", "body_md": "Session s_abcdefghij exited",
                "future_field": {"x": 1}
            }),
            json!({
                "v": 1, "id": "m_0190a1b2c3d8aabbccddeeff00112233",
                "room": {"kind": "session", "machine": "mx_7f3a", "session": "s_abcdefghij"},
                "author": {"kind": "system", "id": "runner"},
                "ts_ms": 1795000000400u64, "kind": "system", "body_md": "sent",
                "reply_to": "m_0190a1b2c3d4aabbccddeeff00112233",
                "mention": {"id": "m_0190a1b2c3d4aabbccddeeff00112233",
                    "target": {"kind": "session", "machine": "mx_7f3a", "session": "s_target0001"},
                    "target_title": "build-fix", "state": "sent", "hop": 1}
            }),
            json!({
                "v": 1, "id": "m_0190a1b2c3d9aabbccddeeff00112233",
                "room": {"kind": "manager", "machine": "mx_7f3a"},
                "author": {"kind": "manager", "id": "s_manager01", "machine": "mx_7f3a", "agent": "claude-code"},
                "ts_ms": 1795000000500u64, "kind": "text", "body_md": "Question in s_abcdefghij: Which DB?",
                "poll": {"card_id": "poll_0123456789abcdef0123456789abcdef", "session": "s_abcdefghij",
                    "questions": [{"header": "DB", "question": "Which DB?", "multi_select": true,
                        "options": [{"label": "Postgres", "description": "Relational", "recommended": true},
                            {"label": "SQLite", "description": ""}]}],
                    "can_answer": false, "why_not": "Answer in terminal"}
            }),
            json!({
                "v": 1, "id": "m_0190a1b2c3daaabbccddeeff00112233",
                "room": {"kind": "manager", "machine": "mx_7f3a"},
                "author": {"kind": "system", "id": "runner"},
                "ts_ms": 1795000000600u64, "kind": "text", "body_md": "Answered: Postgres",
                "poll": {"card_id": "poll_0123456789abcdef0123456789abcdef", "session": "s_abcdefghij",
                    "closed": "answered", "picked": "Postgres"}
            }),
        ]
    }

    #[test]
    fn the_examples_round_trip_and_validate() {
        for e in examples() {
            let m: ChatMessage = serde_json::from_value(e.clone()).unwrap();
            m.validate().unwrap();
            let back = serde_json::to_value(&m).unwrap();
            let mut expected = e.clone();
            expected.as_object_mut().unwrap().remove("future_field");
            assert_eq!(back, expected);
        }
    }

    #[test]
    fn the_schema_lists_the_same_fields_as_the_type() {
        let schema: Value = serde_json::from_str(SCHEMA).unwrap();
        let mut required: Vec<&str> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        required.sort();
        assert_eq!(
            required,
            ["author", "body_md", "id", "kind", "room", "ts_ms", "v"]
        );
        let mut props: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
        props.sort();
        assert_eq!(
            props,
            [
                "artifact",
                "attachments",
                "author",
                "body_md",
                "decision",
                "dialog_ref",
                "id",
                "kind",
                "mention",
                "poll",
                "reply_to",
                "room",
                "secret_drop",
                "session_meta",
                "ts_ms",
                "user_turn",
                "v"
            ]
        );
        for e in examples() {
            let m: ChatMessage = serde_json::from_value(e).unwrap();
            let v = serde_json::to_value(&m).unwrap();
            for k in v.as_object().unwrap().keys() {
                assert!(
                    schema["properties"].get(k).is_some(),
                    "{k} missing in schema"
                );
            }
        }
    }

    #[test]
    fn an_unknown_kind_renders_as_system_and_unknown_rooms_are_refused() {
        let mut e = examples().remove(0);
        e["kind"] = json!("poll");
        let m: ChatMessage = serde_json::from_value(e.clone()).unwrap();
        assert!(m.renders_as_system());
        e["room"]["kind"] = json!("group");
        assert!(serde_json::from_value::<ChatMessage>(e).is_err());
    }

    #[test]
    fn invalid_messages_are_refused() {
        let base: ChatMessage = serde_json::from_value(examples().remove(0)).unwrap();
        let mut m = base.clone();
        m.room.session = Some("s_x".into());
        assert!(m.validate().is_err());
        let mut m = base.clone();
        m.room = RoomRef {
            kind: RoomKind::Session,
            machine: "mx".into(),
            session: None,
        };
        assert!(m.validate().is_err());
        let mut m = base.clone();
        m.kind = MessageKind::Decision;
        assert!(m.validate().is_err());
        let mut m = base.clone();
        m.body_md = "x".repeat(limits::MAX_BODY + 1);
        assert!(m.validate().is_err());
        let mut m = base.clone();
        m.room.machine = "../etc".into();
        assert!(m.validate().is_err());
        let mut m = base;
        m.attachments.push(Attachment {
            name: "a/b".into(),
            mime: "text/plain".into(),
            size: 1,
            sha256: "a".repeat(64),
        });
        assert!(m.validate().is_err());
    }

    #[test]
    fn invalid_session_meta_is_refused() {
        let base: ChatMessage = serde_json::from_value(examples().remove(1)).unwrap();
        let bad = [
            SessionMeta {
                context_pct: Some(101),
                ..SessionMeta::default()
            },
            SessionMeta {
                agent: Some("../x".into()),
                ..SessionMeta::default()
            },
            SessionMeta {
                model: Some(String::new()),
                ..SessionMeta::default()
            },
            SessionMeta {
                model: Some("a b".into()),
                ..SessionMeta::default()
            },
            SessionMeta {
                model: Some("m".repeat(limits::MAX_MODEL + 1)),
                ..SessionMeta::default()
            },
            SessionMeta {
                effort: Some("unknown".into()),
                ..SessionMeta::default()
            },
        ];
        for meta in bad {
            let mut m = base.clone();
            m.session_meta = Some(meta);
            assert!(m.validate().is_err());
        }
        let mut m = base;
        m.session_meta = Some(SessionMeta {
            model: Some("claude-opus-4-1[1m]".into()),
            ..SessionMeta::default()
        });
        m.validate().unwrap();
    }

    #[test]
    fn message_ids_sort_by_time_and_validate() {
        let a = message_id_at(1, [0; 10]);
        let b = message_id_at(2, [0xff; 10]);
        assert!(a < b);
        assert!(valid_message_id(&a) && valid_message_id(&new_message_id()));
        assert!(!valid_message_id("c_0190a1b2c3d4aabbccddeeff00112233"));
    }
    fn spawn_card() -> Value {
        json!({
            "summary": "claude-code in ~/x",
            "request": "{\"v\":1}",
            "nonce": "ab".repeat(16),
            "exp_ms": 1795000900000u64,
            "target_id": "d_runner1",
            "target_fp": "cd".repeat(32)
        })
    }

    fn spawn_message(spawn: Value) -> Value {
        let mut e = examples().remove(2);
        e["decision"]["spawn"] = spawn;
        e
    }

    #[test]
    fn a_spawn_card_round_trips_and_validates() {
        let e = spawn_message(spawn_card());
        let m: ChatMessage = serde_json::from_value(e.clone()).unwrap();
        m.validate().unwrap();
        assert_eq!(
            m.decision.as_ref().unwrap().spawn.as_ref().unwrap().exp_ms,
            1795000900000
        );
        assert_eq!(serde_json::to_value(&m).unwrap(), e);
    }

    fn permit_card() -> Value {
        json!({
            "session": "s_abcdefghij", "runner_id": "mx_7f3a", "runner_fp": "ab".repeat(32),
            "nonce": "cd".repeat(16), "exp_ms": 1795000120000u64, "req_sha256": "ef".repeat(32),
            "reissue": 1, "agent": "claude-code", "tool": "Bash", "text": "ls",
            "danger": ["deletes files"], "always_label": "Always allow ls", "desktop_ok": true
        })
    }

    #[test]
    fn a_permit_card_round_trips_on_a_decision() {
        let mut e = examples().remove(2);
        e["decision"]["permit"] = permit_card();
        e["decision"]["closed"] = json!("answered on Mac");
        let m: ChatMessage = serde_json::from_value(e.clone()).unwrap();
        m.validate().unwrap();
        let d = m.decision.as_ref().unwrap();
        assert_eq!(d.permit.as_ref().unwrap().reissue, 1);
        assert_eq!(d.closed.as_deref(), Some("answered on Mac"));
        assert_eq!(serde_json::to_value(&m).unwrap(), e);
    }

    #[test]
    fn an_old_decision_has_no_permit_or_closed_and_serializes_without_them() {
        let m: ChatMessage = serde_json::from_value(examples().remove(2)).unwrap();
        let d = m.decision.as_ref().unwrap();
        assert!(d.permit.is_none() && d.closed.is_none());
        let s = serde_json::to_string(&m).unwrap();
        assert!(!s.contains("permit") && !s.contains("closed"));
    }

    #[test]
    fn a_permit_card_without_desktop_ok_means_false() {
        let mut c = permit_card();
        c.as_object_mut().unwrap().remove("desktop_ok");
        let p: PermitCardMsg = serde_json::from_value(c).unwrap();
        assert!(!p.desktop_ok);
    }

    #[test]
    fn presence_fps_are_optional_and_omitted_when_empty() {
        let p: PermitCardMsg = serde_json::from_value(permit_card()).unwrap();
        assert!(p.presence_fps.is_empty());
        assert!(serde_json::to_value(&p)
            .unwrap()
            .get("presence_fps")
            .is_none());
        let mut c = permit_card();
        c["presence_fps"] = serde_json::json!(["ab"]);
        let p: PermitCardMsg = serde_json::from_value(c).unwrap();
        assert_eq!(p.presence_fps, ["ab"]);
    }

    #[test]
    fn a_permit_card_without_danger_omits_it() {
        let mut c = permit_card();
        c.as_object_mut().unwrap().remove("danger");
        let p: PermitCardMsg = serde_json::from_value(c).unwrap();
        assert!(p.danger.is_empty());
        assert!(serde_json::to_value(&p).unwrap().get("danger").is_none());
    }

    #[test]
    fn a_decision_without_spawn_serializes_without_the_field() {
        let m: ChatMessage = serde_json::from_value(examples().remove(2)).unwrap();
        assert!(m.decision.as_ref().unwrap().spawn.is_none());
        assert!(!serde_json::to_string(&m).unwrap().contains("spawn"));
    }

    #[test]
    fn a_malformed_spawn_card_is_refused() {
        let mutate = |f: &dyn Fn(&mut Value)| {
            let mut c = spawn_card();
            f(&mut c);
            let m: ChatMessage = serde_json::from_value(spawn_message(c)).unwrap();
            m.validate()
        };
        assert!(mutate(&|c| c["nonce"] = json!("AB".repeat(16))).is_err());
        assert!(mutate(&|c| c["nonce"] = json!("ab")).is_err());
        assert!(mutate(&|c| c["target_fp"] = json!("CD".repeat(32))).is_err());
        assert!(mutate(&|c| c["target_fp"] = json!("cd")).is_err());
        assert!(mutate(&|c| c["request"] = json!("")).is_err());
        assert!(mutate(&|c| c["request"] = json!("x".repeat(16 * 1024 + 1))).is_err());
        assert!(mutate(&|c| c["summary"] = json!("x".repeat(2049))).is_err());
        assert!(mutate(&|c| c["target_id"] = json!("bad id")).is_err());
        assert!(mutate(&|_| ()).is_ok());
        assert!(mutate(&|c| c["request"] = json!("x".repeat(16 * 1024))).is_ok());
    }

    #[test]
    fn a_spawn_card_may_carry_the_proposer_and_the_prompt_and_limits_them() {
        let mut c = spawn_card();
        c["proposed_by"] = json!("top manager on laptop");
        c["prompt"] = json!("go");
        let e = spawn_message(c.clone());
        let m: ChatMessage = serde_json::from_value(e.clone()).unwrap();
        m.validate().unwrap();
        assert_eq!(serde_json::to_value(&m).unwrap(), e);
        let mut long = c.clone();
        long["prompt"] = json!("x".repeat(1001));
        let m: ChatMessage = serde_json::from_value(spawn_message(long)).unwrap();
        assert!(m.validate().is_err());
        let mut long = c;
        long["proposed_by"] = json!("x".repeat(257));
        let m: ChatMessage = serde_json::from_value(spawn_message(long)).unwrap();
        assert!(m.validate().is_err());
    }

    #[test]
    fn spawn_is_only_valid_on_a_decision_message() {
        let mut e = spawn_message(spawn_card());
        e["kind"] = json!("text");
        let m: ChatMessage = serde_json::from_value(e).unwrap();
        assert!(m.validate().is_err());
    }

    #[test]
    fn an_unknown_mention_state_decodes_to_other() {
        let r: MentionRef = serde_json::from_value(json!({
            "id": "m_0190a1b2c3d4aabbccddeeff00112233",
            "target": {"kind": "session", "machine": "mx", "session": "s1"},
            "target_title": "t", "state": "from_the_future", "hop": 1
        }))
        .unwrap();
        assert_eq!(r.state, MentionState::Other);
    }

    #[test]
    fn mention_fields_are_omitted_when_absent() {
        let p: SendParams = serde_json::from_value(json!({
            "room": {"kind": "session", "machine": "mx", "session": "s1"}, "body_md": "x"
        }))
        .unwrap();
        assert!(p.mention.is_none());
        assert!(serde_json::to_value(&p).unwrap().get("mention").is_none());
        let req: MentionReq = serde_json::from_value(json!({
            "target": {"kind": "session", "machine": "mx", "session": "s2"}
        }))
        .unwrap();
        assert!(!req.confirmed_risky);
    }

    fn poll_msg() -> ChatMessage {
        serde_json::from_value(examples().remove(5)).unwrap()
    }

    fn pick(idx: u8, choices: &[u8], other: Option<&str>) -> PollPick {
        PollPick {
            question_idx: idx,
            choices: choices.to_vec(),
            other: other.map(Into::into),
        }
    }

    fn answer(answers: Vec<PollPick>) -> PollAnswer {
        PollAnswer {
            v: 1,
            card_id: "poll_0123456789abcdef0123456789abcdef".into(),
            answers,
        }
    }

    #[test]
    fn a_message_without_a_poll_serializes_unchanged() {
        for e in &examples()[..5] {
            let m: ChatMessage = serde_json::from_value(e.clone()).unwrap();
            assert!(m.poll.is_none());
            assert!(serde_json::to_value(&m).unwrap().get("poll").is_none());
        }
    }

    #[test]
    fn poll_defaults_fill_in_when_absent() {
        let m: PollMsg = serde_json::from_value(json!({
            "card_id": "poll_a", "session": "s_a",
            "questions": [{"header": "", "question": "q", "options": [{"label": "a"}]}]
        }))
        .unwrap();
        assert!(m.can_answer);
        assert!(!m.questions[0].multi_select);
        assert_eq!(m.questions[0].options[0].description, "");
        assert!(!m.questions[0].options[0].recommended);
        let back = serde_json::to_value(&m).unwrap();
        assert!(back.get("can_answer").is_none());
    }

    #[test]
    fn a_poll_needs_a_text_message_and_a_manager_author() {
        let m = poll_msg();
        m.validate().unwrap();
        let mut bad = m.clone();
        bad.kind = MessageKind::Decision;
        bad.decision = Some(DecisionRef {
            card_id: "c".into(),
            spawn: None,
            permit: None,
            closed: None,
        });
        assert!(bad.validate().is_err());
        let mut bad = m.clone();
        bad.kind = MessageKind::System;
        assert!(bad.validate().is_err());
        let mut bad = m.clone();
        bad.author.kind = AuthorKind::Session;
        assert!(bad.validate().is_err());
        let mut bad = m;
        bad.author.kind = AuthorKind::Owner;
        assert!(bad.validate().is_err());
    }

    fn dialog_msg() -> ChatMessage {
        let mut m = poll_msg();
        m.poll = None;
        m.body_md = "Permission in s_abcdefghij".into();
        m.dialog_ref = Some(DialogRef {
            session: "s_abcdefghij".into(),
            dialog_id: "0123456789abcdef".into(),
        });
        m
    }

    #[test]
    fn a_dialog_ref_round_trips_and_validates() {
        let m = dialog_msg();
        m.validate().unwrap();
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(
            v["dialog_ref"],
            json!({"session": "s_abcdefghij", "dialog_id": "0123456789abcdef"})
        );
        let back: ChatMessage = serde_json::from_value(v).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn a_message_without_a_dialog_ref_parses_and_serializes_unchanged() {
        for e in &examples() {
            let m: ChatMessage = serde_json::from_value(e.clone()).unwrap();
            assert!(m.dialog_ref.is_none());
            assert!(serde_json::to_value(&m)
                .unwrap()
                .get("dialog_ref")
                .is_none());
        }
    }

    #[test]
    fn a_bad_dialog_ref_is_refused() {
        for (session, id) in [
            ("", "0123456789abcdef"),
            ("s a", "0123456789abcdef"),
            ("s/../x", "0123456789abcdef"),
            ("s_abcdefghij", "0123456789ABCDEF"),
            ("s_abcdefghij", "0123456789abcde"),
            ("s_abcdefghij", "0123456789abcdef0"),
            ("s_abcdefghij", "0123456789abcdeg"),
        ] {
            let mut m = dialog_msg();
            m.dialog_ref = Some(DialogRef {
                session: session.into(),
                dialog_id: id.into(),
            });
            assert!(m.validate().is_err(), "{session} {id}");
        }
        let mut m = dialog_msg();
        m.dialog_ref.as_mut().unwrap().session = "s".repeat(65);
        assert!(m.validate().is_err());
    }

    #[test]
    fn a_dialog_ref_needs_a_text_message_and_a_manager_author() {
        let mut bad = dialog_msg();
        bad.kind = MessageKind::System;
        assert!(bad.validate().is_err());
        let mut bad = dialog_msg();
        bad.author.kind = AuthorKind::Owner;
        assert!(bad.validate().is_err());
        let mut bad = dialog_msg();
        bad.author.kind = AuthorKind::Session;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn a_close_validates_and_must_not_carry_questions() {
        let close: ChatMessage = serde_json::from_value(examples().remove(6)).unwrap();
        close.validate().unwrap();
        let mut bad = close.clone();
        bad.poll.as_mut().unwrap().questions = poll_msg().poll.unwrap().questions;
        assert!(bad.validate().is_err());
        let mut bad = close.clone();
        bad.kind = MessageKind::System;
        assert!(bad.validate().is_err());
        let mut bad = close;
        bad.poll.as_mut().unwrap().closed = Some("x".repeat(limits::MAX_POLL_CLOSED + 1));
        assert!(bad.validate().is_err());
    }

    #[test]
    fn poll_limits_are_enforced() {
        type Edit = Box<dyn Fn(&mut PollMsg)>;
        let edits: Vec<(&str, Edit)> = vec![
            ("bad card id", Box::new(|p| p.card_id = "a b".into())),
            ("bad session", Box::new(|p| p.session = "".into())),
            ("no questions", Box::new(|p| p.questions.clear())),
            (
                "five questions",
                Box::new(|p| p.questions = vec![p.questions[0].clone(); 5]),
            ),
            (
                "long header",
                Box::new(|p| p.questions[0].header = "h".repeat(limits::MAX_POLL_HEADER + 1)),
            ),
            (
                "empty question",
                Box::new(|p| p.questions[0].question.clear()),
            ),
            (
                "long question",
                Box::new(|p| p.questions[0].question = "q".repeat(limits::MAX_POLL_QUESTION + 1)),
            ),
            ("no options", Box::new(|p| p.questions[0].options.clear())),
            (
                "nine options",
                Box::new(|p| p.questions[0].options = vec![p.questions[0].options[0].clone(); 9]),
            ),
            (
                "empty label",
                Box::new(|p| p.questions[0].options[0].label.clear()),
            ),
            (
                "long label",
                Box::new(|p| {
                    p.questions[0].options[0].label = "l".repeat(limits::MAX_POLL_LABEL + 1)
                }),
            ),
            (
                "long description",
                Box::new(|p| {
                    p.questions[0].options[0].description =
                        "d".repeat(limits::MAX_POLL_DESCRIPTION + 1)
                }),
            ),
            (
                "picked without closed",
                Box::new(|p| p.picked = Some("x".into())),
            ),
            (
                "long why_not",
                Box::new(|p| p.why_not = Some("w".repeat(limits::MAX_POLL_CLOSED + 1))),
            ),
        ];
        for (name, edit) in edits {
            let mut m = poll_msg();
            edit(m.poll.as_mut().unwrap());
            assert!(m.validate().is_err(), "{name}");
        }
        let mut ok = poll_msg();
        let q = ok.poll.as_ref().unwrap().questions[0].clone();
        let p = ok.poll.as_mut().unwrap();
        p.questions = vec![q; limits::MAX_POLL_QUESTIONS];
        p.questions[0].options = vec![p.questions[0].options[0].clone(); limits::MAX_POLL_OPTIONS];
        p.questions[0].header = "h".repeat(limits::MAX_POLL_HEADER);
        ok.validate().unwrap();
    }

    #[test]
    fn a_poll_answer_round_trips_and_validates() {
        let a = answer(vec![pick(0, &[1, 2], None), pick(1, &[], Some("my own"))]);
        a.validate().unwrap();
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(
            v,
            json!({"v": 1, "card_id": "poll_0123456789abcdef0123456789abcdef", "answers": [
                {"question_idx": 0, "choices": [1, 2]},
                {"question_idx": 1, "choices": [], "other": "my own"}]})
        );
        assert_eq!(serde_json::from_value::<PollAnswer>(v).unwrap(), a);
    }

    #[test]
    fn invalid_poll_answers_are_refused() {
        let ok = || answer(vec![pick(0, &[0], None)]);
        let mut a = ok();
        a.v = 2;
        assert!(a.validate().is_err());
        let mut a = ok();
        a.card_id = "bad id".into();
        assert!(a.validate().is_err());
        assert!(answer(vec![]).validate().is_err());
        assert!(answer(vec![pick(0, &[0], None); 5]).validate().is_err());
        assert!(answer(vec![pick(0, &[0, 0], None)]).validate().is_err());
        assert!(answer(vec![pick(0, &[0, 1, 2, 3, 4, 5, 6, 7, 8], None)])
            .validate()
            .is_err());
        assert!(answer(vec![pick(0, &[], None)]).validate().is_err());
        assert!(answer(vec![pick(0, &[], Some(""))]).validate().is_err());
        let long = "x".repeat(limits::MAX_POLL_OTHER + 1);
        assert!(answer(vec![pick(0, &[], Some(&long))]).validate().is_err());
        assert!(answer(vec![pick(0, &[], Some("a\nb"))]).validate().is_err());
        assert!(answer(vec![pick(0, &[0], Some("a\u{1b}b"))])
            .validate()
            .is_err());
        let max = "x".repeat(limits::MAX_POLL_OTHER);
        answer(vec![pick(0, &[], Some(&max))]).validate().unwrap();
        answer(vec![pick(0, &[0, 1, 2, 3, 4, 5, 6, 7], None); 4])
            .validate()
            .unwrap();
    }

    #[test]
    fn the_local_poll_answer_method_and_result_keep_their_wire_shape() {
        assert_eq!(method::POLL_ANSWER, "chat.poll_answer");
        assert_eq!(
            serde_json::to_value(PollAnswerResult { accepted: true }).unwrap(),
            serde_json::json!({"accepted": true})
        );
    }

    #[test]
    fn secret_card_contains_only_safe_metadata_and_rejects_plaintext_fields() {
        let mut card: ChatMessage =
            serde_json::from_str(include_str!("../tests/fixtures/secret_drop_card_v1.json"))
                .unwrap();
        card.validate().unwrap();
        let raw = serde_json::to_string(&card).unwrap();
        assert!(!raw.contains("onetime.aow.space"));
        card.body_md = "secret value".into();
        assert!(card.validate().is_err());
        card.body_md = "One-time secret".into();
        card.author.device = Some("d_phone".into());
        assert!(card.validate().is_err());
        card.author.device = None;
        card.author.machine = None;
        assert!(card.validate().is_err());

        let mut raw_val: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/secret_drop_card_v1.json"))
                .unwrap();
        raw_val["secret_drop"]["url"] = serde_json::json!(
            "https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV"
        );
        assert!(serde_json::from_value::<ChatMessage>(raw_val).is_err());
    }

    #[test]
    fn secret_cap_accepts_only_exact_pinned_one_time_url() {
        let mut cap = SecretCap {
            v: 1,
            card_id: "m_0190a1b2c3d4aabbccddeeff00112233".into(),
            room: RoomRef::manager("mx_1234567890abcdef"),
            url: "https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV".into(),
            expires_at_ms: 1795003500000,
        };
        cap.validate().unwrap();
        cap.url = cap.url.replace("onetime.aow.space", "attacker.example");
        assert!(cap.validate().is_err());
        cap.url =
            "https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV?x".into();
        assert!(cap.validate().is_err());
        cap.url = "https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV".into();
        cap.room = RoomRef::session("mx_1234567890abcdef", "s_abcdefghij");
        assert!(cap.validate().is_err());
    }

    #[test]
    fn terminal_draft_validation_enforces_bounds_fingerprint_and_invariants() {
        let valid = TerminalDraft {
            text: "fix the test".into(),
            fingerprint: "0123456789abcdef".into(),
            truncated: false,
            clearable: true,
        };
        valid.validate().unwrap();

        let mut bad = valid.clone();
        bad.text = String::new();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.text = "a".repeat(limits::MAX_TERMINAL_DRAFT + 1);
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.text = "hello\x07world".into();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.fingerprint = "0123456789ABCDEF".into();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.truncated = true;
        bad.clearable = true;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn open_question_validation_enforces_id_bounds_and_control_chars() {
        let valid = OpenQuestion {
            id: "0123456789ab".into(),
            text: "Should I update the docs?".into(),
            asked_s: 1_700_000_000,
            context: "Line 1\nLine 2".into(),
        };
        valid.validate().unwrap();

        let mut bad = valid.clone();
        bad.id = "0123456789AB".into();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.id = "short".into();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.text = String::new();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.text = "a".repeat(limits::MAX_QUESTION_TEXT + 1);
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.text = "bad\nline".into();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.context = "c".repeat(limits::MAX_QUESTION_CONTEXT + 1);
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.context = "bad\x07bell".into();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn room_info_deserializes_without_questions_field() {
        let raw = serde_json::json!({
            "room": { "kind": "session", "machine": "m_0123456789abcdef", "session": "s_abcdefghij" },
            "title": "dev"
        });
        let info: RoomInfo = serde_json::from_value(raw).unwrap();
        assert!(info.questions.is_empty());
        assert!(info.active_dialog.is_none());
        assert!(serde_json::to_value(&info)
            .unwrap()
            .get("questions")
            .is_none());
        assert!(serde_json::to_value(&info)
            .unwrap()
            .get("active_dialog")
            .is_none());
    }

    #[test]
    fn room_info_capture_blocked_round_trips_snake_case() {
        let raw = json!({
            "room": { "kind": "session", "machine": "m_0123456789abcdef", "session": "s_abcdefghij" },
            "title": "dev",
            "capture_blocked": { "agent": "opencode", "state": "denied" }
        });
        let info: RoomInfo = serde_json::from_value(raw).unwrap();
        let blocked = info.capture_blocked.unwrap();
        assert_eq!(blocked.agent, CaptureAgent::Opencode);
        assert_eq!(blocked.state, CaptureState::Denied);
        let back = serde_json::to_value(&info).unwrap();
        assert_eq!(
            back["capture_blocked"],
            json!({ "agent": "opencode", "state": "denied" })
        );
        let plain: RoomInfo = serde_json::from_value(json!({
            "room": { "kind": "session", "machine": "m_0123456789abcdef", "session": "s_abcdefghij" },
            "title": "dev"
        }))
        .unwrap();
        assert!(serde_json::to_value(&plain)
            .unwrap()
            .get("capture_blocked")
            .is_none());
    }

    #[test]
    fn room_info_unknown_capture_agent_or_state_is_dropped() {
        for bad in [
            json!({ "agent": "gemini", "state": "unset" }),
            json!({ "agent": "claude", "state": "maybe" }),
        ] {
            let info: RoomInfo = serde_json::from_value(json!({
                "room": { "kind": "session", "machine": "m_0123456789abcdef", "session": "s_abcdefghij" },
                "title": "dev",
                "capture_blocked": bad
            }))
            .unwrap();
            assert_eq!(info.capture_blocked, None);
        }
    }

    #[test]
    fn interactive_dialog_validation_and_resolve_params() {
        let valid = InteractiveDialog {
            dialog_id: "0123456789abcdef".into(),
            title: "Bash command · from the general-purpose agent".into(),
            body: Some("rm -rf ./tmp/x".into()),
            warning: Some("Dangerous rm operation".into()),
            question: "Do you want to proceed?".into(),
            options: vec![
                InteractiveDialogOption {
                    index: 0,
                    key: "1".into(),
                    label: "Yes".into(),
                    selected: true,
                },
                InteractiveDialogOption {
                    index: 1,
                    key: "2".into(),
                    label: "No".into(),
                    selected: false,
                },
            ],
            cancelable: true,
            dangerous: true,
            presence: None,
        };
        valid.validate().unwrap();

        let mut bad = valid.clone();
        bad.dialog_id = "0123456789ABCDEF".into();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.title = String::new();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.title = "a".repeat(limits::MAX_DIALOG_TITLE + 1);
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.body = Some("b".repeat(limits::MAX_DIALOG_BODY + 1));
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.body = Some("bad\x07bell".into());
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.warning = Some("w".repeat(limits::MAX_DIALOG_WARNING + 1));
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.question = "bad\nnewline".into();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.options.clear();
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.options[1].index = 2;
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.options[1].selected = true;
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.options[0].key = "k".repeat(limits::MAX_DIALOG_OPTION_KEY + 1);
        assert!(bad.validate().is_err());

        let mut bad = valid.clone();
        bad.options[0].label = String::new();
        assert!(bad.validate().is_err());

        let challenge = DialogPresence {
            runner_id: "mx_0123456789abcdef".into(),
            runner_fp: "a".repeat(64),
            nonce: "b".repeat(32),
            exp_ms: 1_800_000_000_000,
            fps: vec!["c".repeat(64)],
        };
        let mut with_presence = valid.clone();
        with_presence.presence = Some(challenge.clone());
        with_presence.validate().unwrap();
        let wire = serde_json::to_value(&with_presence).unwrap();
        assert_eq!(wire["presence"]["nonce"], "b".repeat(32));
        assert!(serde_json::to_value(&valid)
            .unwrap()
            .get("presence")
            .is_none());

        let mut bad = with_presence.clone();
        bad.dangerous = false;
        assert!(bad.validate().is_err());
        for broken in [
            DialogPresence {
                runner_fp: "A".repeat(64),
                ..challenge.clone()
            },
            DialogPresence {
                nonce: "b".repeat(31),
                ..challenge.clone()
            },
            DialogPresence {
                nonce: "g".repeat(32),
                ..challenge.clone()
            },
            DialogPresence {
                runner_id: "r:0123".into(),
                ..challenge.clone()
            },
            DialogPresence {
                exp_ms: 0,
                ..challenge.clone()
            },
            DialogPresence {
                exp_ms: 1 << 53,
                ..challenge.clone()
            },
            DialogPresence {
                fps: vec![],
                ..challenge.clone()
            },
            DialogPresence {
                fps: vec!["c".repeat(63)],
                ..challenge.clone()
            },
            DialogPresence {
                fps: vec!["c".repeat(64); limits::MAX_DIALOG_PRESENCE_FPS + 1],
                ..challenge.clone()
            },
        ] {
            let mut bad = valid.clone();
            bad.presence = Some(broken.clone());
            assert!(bad.validate().is_err(), "{broken:?}");
        }

        let session_room = RoomRef::session("mx_0123456789abcdef", "s_abcdefghij");
        let manager_room = RoomRef::manager("mx_0123456789abcdef");

        ResolveDialogParams {
            room: session_room.clone(),
            dialog_id: "0123456789abcdef".into(),
            option_index: Some(0),
            cancel: None,
            presence: None,
        }
        .validate()
        .unwrap();

        ResolveDialogParams {
            room: session_room.clone(),
            dialog_id: "0123456789abcdef".into(),
            option_index: None,
            cancel: Some(true),
            presence: None,
        }
        .validate()
        .unwrap();

        assert!(ResolveDialogParams {
            room: manager_room,
            dialog_id: "0123456789abcdef".into(),
            option_index: Some(0),
            cancel: None,
            presence: None,
        }
        .validate()
        .is_err());

        assert!(ResolveDialogParams {
            room: session_room.clone(),
            dialog_id: "0123456789abcdef".into(),
            option_index: Some(0),
            cancel: Some(false),
            presence: None,
        }
        .validate()
        .is_err());

        let proof = DialogPresenceProof {
            device_fp: "d".repeat(64),
            sig: "MEUCIQ+/abc=".into(),
        };
        ResolveDialogParams {
            room: session_room.clone(),
            dialog_id: "0123456789abcdef".into(),
            option_index: Some(1),
            cancel: None,
            presence: Some(proof.clone()),
        }
        .validate()
        .unwrap();
        for (option_index, cancel, presence) in [
            (None, Some(true), proof.clone()),
            (
                Some(1),
                None,
                DialogPresenceProof {
                    device_fp: "D".repeat(64),
                    ..proof.clone()
                },
            ),
            (
                Some(1),
                None,
                DialogPresenceProof {
                    sig: String::new(),
                    ..proof.clone()
                },
            ),
            (
                Some(1),
                None,
                DialogPresenceProof {
                    sig: "a:b".into(),
                    ..proof.clone()
                },
            ),
            (
                Some(1),
                None,
                DialogPresenceProof {
                    sig: "a".repeat(limits::MAX_DIALOG_PRESENCE_SIG + 1),
                    ..proof.clone()
                },
            ),
        ] {
            assert!(ResolveDialogParams {
                room: session_room.clone(),
                dialog_id: "0123456789abcdef".into(),
                option_index,
                cancel,
                presence: Some(presence),
            }
            .validate()
            .is_err());
        }

        assert!(ResolveDialogParams {
            room: session_room.clone(),
            dialog_id: "0123456789abcdef".into(),
            option_index: None,
            cancel: Some(false),
            presence: None,
        }
        .validate()
        .is_err());

        assert!(ResolveDialogParams {
            room: session_room,
            dialog_id: "0123456789abcdef".into(),
            option_index: Some(limits::MAX_DIALOG_OPTIONS as u8),
            cancel: None,
            presence: None,
        }
        .validate()
        .is_err());
    }
}
