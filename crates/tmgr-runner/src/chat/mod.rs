mod activity;
pub(crate) mod agy;
pub mod artifacts;
pub mod attach;
pub mod blobs;
pub mod mention;
mod mention_io;
pub(crate) mod opencode;
pub mod queue;
pub mod relay;
pub mod store;
pub mod tail;

pub use activity::ActivityRx;
pub use queue::Submit;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::Store;
use tmgr_chat_relay::engine::ReceiptState;
use tmgr_ipc::api::{SessionInfo, StateKind};
use tmgr_ipc::chat::{
    message_id_at, valid_message_id, Attachment, Author, AuthorKind, ChatActivity, ChatMessage,
    ChatPush, MentionRef, MessageKind, RelaySelf, RoomInfo, RoomRef, SecretCap, SecretContentKind,
    SecretDrop, CHAT_V,
};

use crate::attach::AskPoll;
use crate::mgr_rpc::relay::RpcClient;

const MACHINE_FILE: &str = "machine.id";
const SUBSCRIBER_QUEUE: usize = 256;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn valid_machine_id(s: &str) -> bool {
    s.strip_prefix("mx_")
        .is_some_and(|r| r.len() == 16 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

fn random_machine_id() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("system random source");
    format!(
        "mx_{}",
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    )
}

pub fn machine_id(runner_dir: &Path) -> io::Result<String> {
    let path = runner_dir.join(MACHINE_FILE);
    loop {
        match fs::read_to_string(&path) {
            Ok(text) => {
                let id = text.trim();
                return if valid_machine_id(id) {
                    Ok(id.to_string())
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "machine.id is malformed",
                    ))
                };
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let id = random_machine_id();
        let tmp = runner_dir.join(format!("{MACHINE_FILE}.{}.tmp", std::process::id()));
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        f.write_all(id.as_bytes())?;
        f.sync_all()?;
        drop(f);
        let linked = fs::hard_link(&tmp, &path);
        let _ = fs::remove_file(&tmp);
        match linked {
            Ok(()) => return Ok(id),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

pub const REJECT_INVALID: &str = "invalid message";
pub const REJECT_REVOKE_PENDING: &str = "revoke_pending";
pub const REJECT_NO_SESSION: &str = "the session was not found on this machine";
pub const REJECT_WRONG_MACHINE: &str = "room is not owned by this machine";
pub const RELAY_CLIENT: &str = "relay";
pub const RELAY_MOBILE_CLIENT: &str = "relay-mobile";

pub fn is_relay_client(client: &str) -> bool {
    client == RELAY_CLIENT || client == RELAY_MOBILE_CLIENT
}

pub const FRESH_PAST_MS: u64 = 10 * 60 * 1000;
pub const FRESH_FUTURE_MS: u64 = 5 * 60 * 1000;

pub struct Incoming {
    pub room: RoomRef,
    pub id: String,
    pub ts_ms: u64,
    pub body_md: String,
    pub reply_to: Option<String>,
    pub attachments: Vec<Attachment>,
    pub device: Option<String>,
    pub owner_device: bool,
    pub client: String,
}

pub fn busy_code(why: &str) -> &'static str {
    match why {
        "blocked on a dialog" => "dialog",
        "input box has unsent text" => "draft",
        "previous input settling" => "settling",
        "input still queued" | "input queue full" => "input",
        "agent takes no input mid-turn" => "midturn",
        _ => "prompt",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    Delivered,
    Typed(String),
    Busy(Option<&'static str>),
    Refused(&'static str),
    Gone(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestError {
    Invalid(String),
    Storage(String),
    NotFound(String),
    Conflict(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ingested {
    pub message: ChatMessage,
    pub delivered: bool,
    pub duplicate: bool,
}

const SENT_TTL: Duration = Duration::from_secs(600);
const SENT_MAX: usize = 32;

pub(crate) fn normalize(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect();
    clean
        .trim()
        .split('\n')
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn reply_lines(text: &str) -> Vec<String> {
    const MARKS: &[char] = &['*', '_', '`'];
    let mut lines: Vec<String> = text
        .replace('\r', "")
        .split('\n')
        .map(|l| {
            l.replace("**", "")
                .replace("__", "")
                .split_whitespace()
                .map(|w| w.trim_matches(MARKS))
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|l| !l.is_empty())
        .collect();
    if lines
        .last()
        .is_some_and(|l| l.to_lowercase().starts_with("notify:"))
    {
        lines.pop();
    }
    lines
}

const EXTRA_LINE_MAX: usize = 60;
const EXTRA_LINE_MIN_BASE: usize = 40;

pub(crate) fn same_reply(a: &str, b: &str) -> bool {
    let (la, lb) = (reply_lines(a), reply_lines(b));
    if la.is_empty() || lb.is_empty() {
        return normalize(a) == normalize(b);
    }
    let (short, long) = if la.len() <= lb.len() {
        (&la, &lb)
    } else {
        (&lb, &la)
    };
    if short == long {
        return true;
    }
    let base: usize = short.iter().map(|l| l.chars().count()).sum();
    if base < EXTRA_LINE_MIN_BASE || long.len() != short.len() + 1 {
        return false;
    }
    let extra = if long[1..] == short[..] {
        &long[0]
    } else if long[..short.len()] == short[..] {
        &long[short.len()]
    } else {
        return false;
    };
    extra.chars().count() <= EXTRA_LINE_MAX
}

pub type OrderedActivity = (u64, u64, ChatActivity);
pub type OrderedChatPush = (ChatPush, Option<OrderedActivity>);

pub struct ChatSub {
    pub rx: Receiver<OrderedChatPush>,
    pub activity: Option<ActivityRx>,
}

pub struct Chat {
    machine: String,
    store: Option<Store>,
    write: Mutex<()>,
    subs: Mutex<Vec<SyncSender<ChatPush>>>,
    ordered_subs: Mutex<Vec<SyncSender<OrderedChatPush>>>,
    activity_subs: Mutex<Vec<Arc<activity::Slot>>>,
    activity_latest: Mutex<Vec<(u64, ChatActivity)>>,
    activity_consent: Arc<std::sync::atomic::AtomicU64>,
    activity_seq: std::sync::atomic::AtomicU64,
    claude_read: AtomicBool,
    seq: AtomicU16,
    tails: Mutex<HashMap<String, tail::Tail>>,
    agy_tails: Mutex<HashMap<String, agy::AgyEntry>>,
    opencode_tails: Mutex<HashMap<String, opencode::OpenTail>>,
    sent: Mutex<VecDeque<(String, String, Instant)>>,
    queue: Mutex<queue::Queue>,
    rpc_client: Mutex<Option<Arc<RpcClient>>>,
    relay_device: Mutex<Option<(String, String)>>,
    mentions: Mutex<mention::Mentions>,
    followers: Mutex<crate::mention_remote::Followers>,
    persist_lock: Mutex<()>,
    relay_owners: Mutex<Option<OwnersFn>>,
    receipt_sink: Mutex<Option<ReceiptFn>>,
    switch_result_sink: Mutex<Option<SwitchResultFn>>,
    artifact_res_sink: Mutex<Option<ArtifactResFn>>,
    session_ctrl_res_sink: Mutex<Option<SessionCtrlResFn>>,
    folder_res_sink: Mutex<Option<FolderResFn>>,
    fs_res_sink: Mutex<Option<FsResFn>>,
    #[cfg(test)]
    fs_audits: Mutex<Vec<String>>,
    pty_res_sink: Mutex<Option<PtyResFn>>,
    pty_direct_seal: Mutex<Option<PtyDirectSealFn>>,
    pty_direct_recv: Mutex<Option<PtyDirectRecvFn>>,
    rooms_wake: Arc<relay::pump::RoomsWake>,
    consent: Mutex<Option<(tmgr_usage::consent::LogConsent, Instant)>>,
    capture_warned: Mutex<HashSet<String>>,
    receipts_sent: Mutex<VecDeque<(String, ReceiptState)>>,
    blobs: Option<Arc<blobs::BlobStore>>,
    attach_target: Mutex<Option<AttachTargetFn>>,
    secret_sender: Mutex<Option<SecretSendFn>>,
    questions: crate::questions::Store,
    question_users: Mutex<HashMap<String, (String, String)>>,
}

pub type AttachTargetFn = Arc<dyn Fn(&RoomRef) -> Option<attach::Target> + Send + Sync>;
pub type SecretSendFn =
    Arc<dyn Fn(&ChatMessage, &SecretCap) -> Result<usize, String> + Send + Sync>;

pub type OwnersFn = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub device: String,
    pub id: String,
    pub state: ReceiptState,
    pub reason: Option<String>,
}

pub type ReceiptFn = Arc<dyn Fn(Receipt) -> bool + Send + Sync>;
pub type SwitchResultFn =
    Arc<dyn Fn(&str, &str, &serde_json::Value) -> Result<(), String> + Send + Sync>;
pub type ArtifactResFn =
    Arc<dyn Fn(&str, &str, &serde_json::Value) -> Result<(), String> + Send + Sync>;
pub type SessionCtrlResFn =
    Arc<dyn Fn(&str, &str, &serde_json::Value) -> Result<(), String> + Send + Sync>;
pub type FolderResFn =
    Arc<dyn Fn(&str, &str, &serde_json::Value) -> Result<(), String> + Send + Sync>;
pub type FsResFn = Arc<dyn Fn(&str, &str, &serde_json::Value) -> Result<(), String> + Send + Sync>;

pub type PtyResFn = Arc<dyn Fn(&str, &str, &serde_json::Value) -> Result<(), String> + Send + Sync>;
pub type PtyDirectSealFn =
    Arc<dyn Fn(&str, &str, &serde_json::Value) -> Result<String, String> + Send + Sync>;
pub type PtyDirectRecvFn =
    Arc<dyn Fn(&str, &str, &str, String) -> Result<(), String> + Send + Sync>;

const RECEIPTS_REMEMBERED: usize = 512;
const NOT_DELIVERED: &str = "Not delivered: ";

impl Chat {
    pub fn open(runner_dir: &Path) -> Chat {
        let machine = machine_id(runner_dir).unwrap_or_else(|e| {
            crate::daemon::log(&format!(
                "chat: machine id unavailable ({e}); using a temporary one"
            ));
            random_machine_id()
        });
        let store = Store::open(runner_dir)
            .map_err(|e| crate::daemon::log(&format!("chat: store unavailable: {e}")))
            .ok();
        let queue = queue::Queue::open(store.as_ref().map(Store::dir));
        let chat = Chat {
            machine,
            store,
            write: Mutex::new(()),
            subs: Mutex::new(Vec::new()),
            ordered_subs: Mutex::new(Vec::new()),
            activity_subs: Mutex::new(Vec::new()),
            activity_latest: Mutex::new(Vec::new()),
            activity_consent: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            activity_seq: std::sync::atomic::AtomicU64::new(0),
            claude_read: AtomicBool::new(false),
            seq: AtomicU16::new(0),
            tails: Mutex::new(HashMap::new()),
            agy_tails: Mutex::new(HashMap::new()),
            opencode_tails: Mutex::new(HashMap::new()),
            sent: Mutex::new(VecDeque::new()),
            queue: Mutex::new(queue),
            rpc_client: Mutex::new(None),
            relay_device: Mutex::new(None),
            mentions: mention_io::new_mentions(),
            followers: Mutex::default(),
            persist_lock: Mutex::new(()),
            relay_owners: Mutex::new(None),
            receipt_sink: Mutex::new(None),
            switch_result_sink: Mutex::new(None),
            artifact_res_sink: Mutex::new(None),
            session_ctrl_res_sink: Mutex::new(None),
            folder_res_sink: Mutex::new(None),
            fs_res_sink: Mutex::new(None),
            #[cfg(test)]
            fs_audits: Mutex::new(Vec::new()),
            pty_res_sink: Mutex::new(None),
            pty_direct_seal: Mutex::new(None),
            pty_direct_recv: Mutex::new(None),
            rooms_wake: Arc::new(relay::pump::RoomsWake::new()),
            consent: Mutex::new(None),
            capture_warned: Mutex::default(),
            receipts_sent: Mutex::new(VecDeque::new()),
            blobs: blobs::BlobStore::open(runner_dir)
                .map(Arc::new)
                .map_err(|e| crate::daemon::log(&format!("chat: blob store unavailable: {e}")))
                .ok(),
            attach_target: Mutex::new(None),
            secret_sender: Mutex::new(None),
            questions: crate::questions::Store::new(runner_dir),
            question_users: Mutex::new(HashMap::new()),
        };
        chat.expire_open_mentions();
        chat
    }

    pub fn machine(&self) -> &str {
        &self.machine
    }

    pub fn questions_store(&self) -> &crate::questions::Store {
        &self.questions
    }

    pub fn open_questions(&self, session_id: &str) -> Vec<tmgr_ipc::chat::OpenQuestion> {
        crate::questions::project_open_questions(self.questions.open_for_session(session_id))
    }

    pub(crate) fn clear_denied_question_users(
        &self,
        claude: bool,
        codex: bool,
        agy: bool,
        opencode: bool,
    ) {
        lock(&self.question_users).retain(|_, (profile, _)| match profile.as_str() {
            "claude-code" => claude,
            "codex" => codex,
            "agy" => agy,
            "opencode" => opencode,
            _ => false,
        });
    }

    pub(crate) fn prune_question_users(&self, live_ids: &[&str]) {
        lock(&self.question_users).retain(|id, _| live_ids.contains(&id.as_str()));
    }

    pub(crate) fn record_question_user(&self, session_id: &str, profile: &str, text: &str) {
        let clipped = crate::questions::rules::clip_head(text, crate::questions::tail::USER_CAP);
        lock(&self.question_users).insert(session_id.to_string(), (profile.to_string(), clipped));
    }

    pub(crate) fn last_question_user(&self, session_id: &str) -> String {
        lock(&self.question_users)
            .get(session_id)
            .map(|(_, text)| text.clone())
            .unwrap_or_default()
    }

    pub(crate) fn record_question_batch(
        &self,
        session_id: &str,
        turns: &[crate::questions::TurnInput],
        checkpoint: Option<(&Path, u64)>,
        now_s: u64,
    ) -> std::io::Result<bool> {
        if !tmgr_ipc::proto::valid_session_id(session_id) {
            return Ok(false);
        }
        self.questions
            .record_batch(session_id, turns, checkpoint, now_s)
    }

    pub fn set_secret_sender(&self, sender: Option<SecretSendFn>) {
        *lock(&self.secret_sender) = sender;
    }

    pub fn secret_ready(&self) -> bool {
        lock(&self.secret_sender).is_some()
            && lock(&self.relay_owners)
                .as_ref()
                .is_some_and(|owners| !owners().is_empty())
    }

    pub fn publish_secret(
        &self,
        url: String,
        content_kind: SecretContentKind,
        expires_at_ms: u64,
    ) -> Result<(String, usize), String> {
        let room = self.manager_room();
        let ts_ms = now_ms();
        if expires_at_ms <= ts_ms || expires_at_ms > ts_ms.saturating_add(3_600_000) {
            return Err("invalid secret expiry".into());
        }
        let sender = lock(&self.secret_sender)
            .clone()
            .ok_or_else(|| "chat relay is unavailable".to_string())?;
        let id = self.mint_id();
        let body = match content_kind {
            SecretContentKind::Text => "One-time secret",
            SecretContentKind::File => "One-time file",
        };
        let expected_path = match content_kind {
            SecretContentKind::Text => "https://onetime.aow.space/v/#",
            SecretContentKind::File => "https://onetime.aow.space/f/#",
        };
        if !url.starts_with(expected_path) {
            return Err("secret content kind does not match the one-time link".into());
        }
        let card = ChatMessage {
            v: CHAT_V,
            id: id.clone(),
            room: room.clone(),
            author: Author {
                kind: AuthorKind::System,
                id: "runner".into(),
                machine: Some(room.machine.clone()),
                device: None,
                agent: None,
            },
            ts_ms,
            kind: MessageKind::Text,
            body_md: body.into(),
            attachments: Vec::new(),
            reply_to: None,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention: None,
            poll: None,
            secret_drop: Some(SecretDrop {
                v: 1,
                content_kind,
                expires_at_ms,
                cap_sha256: tmgr_ipc::api::sha256_hex(url.as_bytes()),
            }),
            artifact: None,
            dialog_ref: None,
        };
        let cap = SecretCap {
            v: 1,
            card_id: id.clone(),
            room,
            url,
            expires_at_ms,
        };
        cap.validate()?;
        card.secret_drop.as_ref().unwrap().validate(&card)?;
        // Recipients durably quarantine the sealed capability first; the
        // safe card is published only after every capability was accepted.
        let targets = sender(&card, &cap)?;
        self.append(card)?;
        Ok((id, targets))
    }

    pub fn set_rpc_client(&self, client: Option<Arc<RpcClient>>) {
        *lock(&self.rpc_client) = client;
    }

    pub fn rpc_client(&self) -> Option<Arc<RpcClient>> {
        lock(&self.rpc_client).clone()
    }

    pub fn set_relay_device(&self, device: Option<(String, String)>) {
        *lock(&self.relay_device) = device;
    }

    pub fn relay_device(&self) -> Option<(String, String)> {
        lock(&self.relay_device).clone()
    }

    pub fn set_relay_owners(&self, owners: Option<OwnersFn>) {
        *lock(&self.relay_owners) = owners;
    }

    pub fn relay_owners(&self) -> Vec<String> {
        lock(&self.relay_owners)
            .as_ref()
            .map(|f| f())
            .unwrap_or_default()
    }

    pub fn set_switch_result_sink(&self, sink: Option<SwitchResultFn>) {
        *lock(&self.switch_result_sink) = sink;
    }

    pub fn send_switch_result(
        &self,
        device: &str,
        fp: &str,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        let sink = lock(&self.switch_result_sink)
            .clone()
            .ok_or("chat relay is unavailable")?;
        sink(device, fp, payload)
    }

    pub fn set_artifact_res_sink(&self, sink: Option<ArtifactResFn>) {
        *lock(&self.artifact_res_sink) = sink;
    }

    pub fn send_artifact_res(
        &self,
        device: &str,
        fp: &str,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        let sink = lock(&self.artifact_res_sink)
            .clone()
            .ok_or("chat relay is unavailable")?;
        sink(device, fp, payload)
    }

    pub fn set_session_ctrl_res_sink(&self, sink: Option<SessionCtrlResFn>) {
        *lock(&self.session_ctrl_res_sink) = sink;
    }

    pub fn send_session_ctrl_res(
        &self,
        device: &str,
        fp: &str,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        let sink = lock(&self.session_ctrl_res_sink)
            .clone()
            .ok_or("chat relay is unavailable")?;
        sink(device, fp, payload)
    }

    pub fn set_folder_res_sink(&self, sink: Option<FolderResFn>) {
        *lock(&self.folder_res_sink) = sink;
    }

    pub fn send_folder_res(
        &self,
        device: &str,
        fp: &str,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        let sink = lock(&self.folder_res_sink)
            .clone()
            .ok_or("chat relay is unavailable")?;
        sink(device, fp, payload)
    }

    pub fn set_fs_res_sink(&self, sink: Option<FsResFn>) {
        *lock(&self.fs_res_sink) = sink;
    }

    pub fn send_fs_res(
        &self,
        device: &str,
        fp: &str,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        let sink = lock(&self.fs_res_sink)
            .clone()
            .ok_or("chat relay is unavailable")?;
        sink(device, fp, payload)
    }

    #[cfg(test)]
    pub(crate) fn record_fs_audit(&self, line: String) {
        lock(&self.fs_audits).push(line);
    }

    #[cfg(test)]
    pub(crate) fn fs_audits(&self) -> Vec<String> {
        lock(&self.fs_audits).clone()
    }

    pub fn set_pty_res_sink(&self, sink: Option<PtyResFn>) {
        *lock(&self.pty_res_sink) = sink;
    }

    pub fn send_pty_res(
        &self,
        device: &str,
        fp: &str,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        let sink = lock(&self.pty_res_sink)
            .clone()
            .ok_or("chat relay is unavailable")?;
        sink(device, fp, payload)
    }

    pub fn set_pty_direct_hooks(
        &self,
        seal: Option<PtyDirectSealFn>,
        recv: Option<PtyDirectRecvFn>,
    ) {
        *lock(&self.pty_direct_seal) = seal;
        *lock(&self.pty_direct_recv) = recv;
    }

    pub fn seal_pty_res_direct(
        &self,
        device: &str,
        fp: &str,
        payload: &serde_json::Value,
    ) -> Result<String, String> {
        let hook = lock(&self.pty_direct_seal)
            .clone()
            .ok_or("chat relay direct sealing is unavailable")?;
        hook(device, fp, payload)
    }

    pub fn receive_direct_ephemeral(
        &self,
        from_device: &str,
        expected_fp: &str,
        expected_stream_id: &str,
        body: String,
    ) -> Result<(), String> {
        let hook = lock(&self.pty_direct_recv)
            .clone()
            .ok_or("chat relay direct receive is unavailable")?;
        hook(from_device, expected_fp, expected_stream_id, body)
    }

    pub fn rooms_wake(&self) -> Arc<relay::pump::RoomsWake> {
        self.rooms_wake.clone()
    }

    pub fn wake_rooms_sync(&self) {
        self.rooms_wake.notify();
    }

    pub(crate) fn consent_snapshot(&self) -> Option<tmgr_usage::consent::LogConsent> {
        lock(&self.consent).map(|(c, _)| c)
    }

    pub(crate) fn refresh_consent(&self, env: &tmgr_usage::paths::Env, now: Instant) {
        let stale = lock(&self.consent)
            .is_none_or(|(_, at)| now.saturating_duration_since(at) >= tail::CONSENT_TTL);
        if stale {
            let c = tmgr_usage::consent::consent_read_only(env).unwrap_or_default();
            self.set_consent_snapshot(c, now);
        }
    }

    fn set_consent_snapshot(&self, c: tmgr_usage::consent::LogConsent, now: Instant) {
        let changed = {
            let mut cur = lock(&self.consent);
            let changed = cur.map(|(old, _)| old) != Some(c);
            *cur = Some((c, now));
            changed
        };
        if changed {
            self.wake_rooms_sync();
        }
    }

    pub fn blobs(&self) -> Option<&Arc<blobs::BlobStore>> {
        self.blobs.as_ref()
    }

    pub fn set_attach_target(&self, f: Option<AttachTargetFn>) {
        *lock(&self.attach_target) = f;
    }

    pub fn turn_body(
        &self,
        room: &RoomRef,
        body: &str,
        atts: &[Attachment],
        reply_to: Option<&str>,
    ) -> String {
        let turn = if atts.is_empty() {
            body.to_owned()
        } else {
            let f = lock(&self.attach_target).clone();
            let target = f.and_then(|f| f(room));
            attach::turn_text(body, atts, self.blobs.as_deref(), target.as_ref())
        };
        let Some(id) = reply_to.filter(|id| valid_message_id(id)) else {
            return turn;
        };
        // A reply reference is scoped to its room. Never search other rooms for a matching id.
        let original = self
            .store()
            .ok()
            .and_then(|store| store.get(room, id).ok().flatten());
        let Some(original) = original.filter(|msg| msg.kind == MessageKind::Text) else {
            return turn;
        };
        with_reply_context(&original, body, &turn)
    }

    pub fn set_receipt_sink(&self, sink: Option<ReceiptFn>) {
        *lock(&self.receipt_sink) = sink;
    }

    #[cfg(test)]
    pub(crate) fn capture_receipts(&self) -> Arc<Mutex<Vec<Receipt>>> {
        let got = Arc::new(Mutex::new(Vec::new()));
        let log = got.clone();
        self.set_receipt_sink(Some(Arc::new(move |r| {
            lock(&log).push(r);
            true
        })));
        got
    }

    pub(super) fn receipt(
        &self,
        client: &str,
        device: Option<&str>,
        id: &str,
        state: ReceiptState,
        reason: Option<&str>,
    ) {
        let (true, Some(device)) = (is_relay_client(client), device) else {
            return;
        };
        let Some(sink) = lock(&self.receipt_sink).clone() else {
            return;
        };
        let mut sent = lock(&self.receipts_sent);
        if sent.iter().any(|(i, s)| i == id && *s == state) {
            return;
        }
        let accepted = sink(Receipt {
            device: device.to_owned(),
            id: id.to_owned(),
            state,
            reason: reason.map(|r| r.strip_prefix(NOT_DELIVERED).unwrap_or(r).to_owned()),
        });
        if !accepted {
            return;
        }
        if sent.len() >= RECEIPTS_REMEMBERED {
            sent.pop_front();
        }
        sent.push_back((id.to_owned(), state));
    }

    // A phone already shows "sent"; it needs a receipt only once a message waited.
    pub(super) fn delivered_now(&self, client: &str, device: Option<&str>, id: &str) {
        if client != RELAY_MOBILE_CLIENT {
            self.receipt(client, device, id, ReceiptState::Delivered, None);
        }
    }

    pub fn reject_relay(&self, device: &str, id: &str, reason: &str) {
        self.receipt(
            "relay",
            Some(device),
            id,
            ReceiptState::Failed,
            Some(reason),
        );
    }

    pub fn relay_self(&self) -> Option<RelaySelf> {
        lock(&self.relay_device)
            .clone()
            .map(|(device_id, fp)| RelaySelf {
                id: self.machine.clone(),
                device_id,
                fp,
            })
    }

    pub fn manager_room(&self) -> RoomRef {
        RoomRef::manager(&self.machine)
    }

    pub fn session_room(&self, session: &str) -> RoomRef {
        RoomRef::session(&self.machine, session)
    }

    fn store(&self) -> Result<&Store, String> {
        self.store
            .as_ref()
            .ok_or_else(|| "the chat store is unavailable".to_string())
    }

    fn own(&self, room: &RoomRef) -> Result<(), String> {
        room.validate()?;
        if room.machine != self.machine {
            return Err("the room belongs to another machine".into());
        }
        Ok(())
    }

    pub fn mint_id(&self) -> String {
        let mut r = [0u8; 10];
        getrandom::fill(&mut r).expect("system random source");
        let n = self.seq.fetch_add(1, Ordering::SeqCst).to_be_bytes();
        r[..2].copy_from_slice(&n);
        message_id_at(now_ms(), r)
    }

    pub fn post(
        &self,
        room: RoomRef,
        author: Author,
        body_md: String,
        reply_to: Option<String>,
        attachments: Vec<Attachment>,
    ) -> Result<ChatMessage, String> {
        self.own(&room)?;
        let msg = ChatMessage {
            secret_drop: None,
            artifact: None,
            dialog_ref: None,
            poll: None,
            v: CHAT_V,
            id: self.mint_id(),
            room,
            author,
            ts_ms: now_ms(),
            kind: MessageKind::Text,
            body_md,
            attachments,
            reply_to,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention: None,
        };
        self.append(msg)
    }

    pub fn post_mention(
        &self,
        room: RoomRef,
        body_md: String,
        reply_to: Option<String>,
        attachments: Vec<Attachment>,
        make: impl FnOnce(&str) -> MentionRef,
    ) -> Result<ChatMessage, String> {
        self.own(&room)?;
        let id = self.mint_id();
        let mention = Some(make(&id));
        self.append(ChatMessage {
            secret_drop: None,
            artifact: None,
            dialog_ref: None,
            poll: None,
            v: CHAT_V,
            id,
            room,
            author: Chat::owner(),
            ts_ms: now_ms(),
            kind: MessageKind::Text,
            body_md,
            attachments,
            reply_to,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention,
        })
    }

    pub fn append(&self, msg: ChatMessage) -> Result<ChatMessage, String> {
        self.append_with_activity(msg, None)
    }

    pub(crate) fn append_with_activity(
        &self,
        msg: ChatMessage,
        pre_activity: Option<OrderedActivity>,
    ) -> Result<ChatMessage, String> {
        self.own(&msg.room)?;
        {
            let _g = lock(&self.write);
            self.store()?.append(&msg)?;
        }
        self.publish(&msg, pre_activity);
        self.mention_observe_manager_row(&msg);
        Ok(msg)
    }

    fn publish(&self, msg: &ChatMessage, pre_activity: Option<OrderedActivity>) {
        let push = ChatPush {
            message: msg.clone(),
        };
        lock(&self.subs).retain(|s| s.try_send(push.clone()).is_ok());
        lock(&self.ordered_subs)
            .retain(|s| s.try_send((push.clone(), pre_activity.clone())).is_ok());
    }

    fn note_for(&self, room: &RoomRef, text: &str, reply_to: &str) {
        let mut msg = system_message(room, self.mint_id(), now_ms(), text);
        msg.reply_to = valid_message_id(reply_to).then(|| reply_to.to_owned());
        if let Err(e) = self.append(msg) {
            crate::daemon::log(&format!("chat: note not stored: {e}"));
        }
    }

    pub fn reply_system(
        &self,
        room: &RoomRef,
        reply_to: Option<&str>,
        text: &str,
    ) -> Result<ChatMessage, String> {
        let mut msg = system_message(room, self.mint_id(), now_ms(), text);
        msg.reply_to = reply_to.map(String::from);
        self.append(msg)
    }

    pub fn system_once(
        &self,
        room: &RoomRef,
        id: &str,
        ts_ms: u64,
        text: &str,
    ) -> Result<bool, String> {
        if !valid_message_id(id) {
            return Err("invalid message id".into());
        }
        self.own(room)?;
        let store = self.store()?;
        let msg = system_message(room, id.into(), ts_ms, text);
        {
            let _g = lock(&self.write);
            if store.get(room, id)?.is_some() {
                return Ok(false);
            }
            store.append(&msg)?;
        }
        self.publish(&msg, None);
        Ok(true)
    }

    pub fn ingest(
        &self,
        m: Incoming,
        now_ms: u64,
        known_session: impl Fn(&str) -> bool,
        deliver: impl FnOnce(&str) -> Delivery,
    ) -> Result<Ingested, IngestError> {
        self.ingest_with(m, None, now_ms, known_session, deliver)
    }

    pub fn ingest_with(
        &self,
        m: Incoming,
        mention: Option<MentionRef>,
        now_ms: u64,
        known_session: impl Fn(&str) -> bool,
        deliver: impl FnOnce(&str) -> Delivery,
    ) -> Result<Ingested, IngestError> {
        use IngestError::{Conflict, Invalid, NotFound, Storage};
        if !valid_message_id(&m.id) {
            return Err(Invalid("invalid message id".into()));
        }
        self.own(&m.room).map_err(Invalid)?;
        let store = self.store().map_err(Storage)?;
        let exists = match m.room.session.as_deref() {
            None => true,
            Some(s) => known_session(s) || store.exists(&m.room),
        };
        if !exists {
            return Err(NotFound("no such room".into()));
        }
        let (client, device, owner_device) = (m.client, m.device.clone(), m.owner_device);
        let msg = ChatMessage {
            secret_drop: None,
            artifact: None,
            dialog_ref: None,
            poll: None,
            v: CHAT_V,
            id: m.id,
            room: m.room,
            author: Author {
                kind: AuthorKind::Owner,
                id: "owner".into(),
                machine: None,
                device: m.device,
                agent: None,
            },
            ts_ms: m.ts_ms,
            kind: MessageKind::Text,
            body_md: m.body_md,
            attachments: m.attachments,
            reply_to: m.reply_to,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention,
        };
        msg.validate().map_err(Invalid)?;
        let routed = msg.mention.is_some();
        let mut redelivered = false;
        {
            let _g = lock(&self.write);
            match store.get(&msg.room, &msg.id).map_err(Storage)? {
                Some(old) if same_content(&old, &msg) => {
                    if routed || !fresh(msg.ts_ms, now_ms) || self.is_pending(&msg.room, &msg.id) {
                        return Ok(Ingested {
                            message: old,
                            delivered: false,
                            duplicate: true,
                        });
                    }
                    redelivered = true;
                }
                Some(_) => return Err(Conflict("that message id holds different content".into())),
                None => store.append(&msg).map_err(Storage)?,
            }
        }
        if !redelivered {
            self.publish(&msg, None);
        }
        if routed {
            return Ok(Ingested {
                message: msg,
                delivered: false,
                duplicate: false,
            });
        }
        if msg.ts_ms < now_ms && now_ms - msg.ts_ms > FRESH_PAST_MS {
            self.finish_id(&msg.id);
            self.note_for(&msg.room, "Not delivered: older than 10 minutes.", &msg.id);
            self.receipt(
                &client,
                device.as_deref(),
                &msg.id,
                ReceiptState::Failed,
                Some("older than 10 minutes."),
            );
            return Ok(Ingested {
                message: msg,
                delivered: false,
                duplicate: false,
            });
        }
        if msg.ts_ms > now_ms + FRESH_FUTURE_MS {
            self.finish_id(&msg.id);
            self.note_for(
                &msg.room,
                "Not delivered: its time is too far ahead of this machine's clock.",
                &msg.id,
            );
            self.receipt(
                &client,
                device.as_deref(),
                &msg.id,
                ReceiptState::Failed,
                Some("its time is too far ahead of this machine's clock."),
            );
            return Ok(Ingested {
                message: msg,
                delivered: false,
                duplicate: false,
            });
        }
        let mut deliver = Some(deliver);
        let turn = self.turn_body(
            &msg.room,
            &msg.body_md,
            &msg.attachments,
            msg.reply_to.as_deref(),
        );
        let outcome = self
            .submit_inner(
                &msg.room,
                &msg.id,
                &turn,
                &client,
                device.as_deref(),
                owner_device,
                now_ms,
                queue::DEFAULT_TTL_MS,
                true,
                |it| deliver.take().map_or(Delivery::Busy(None), |d| d(it.body)),
                |_, _| {},
            )
            .map_err(Storage)?;
        self.note_undelivered(&msg.room, &msg.id, &outcome);
        let delivered = outcome == Submit::Delivered;
        Ok(Ingested {
            message: msg,
            delivered,
            duplicate: false,
        })
    }

    pub(crate) fn remember_sent(&self, session: &str, body: &str) {
        let mut sent = lock(&self.sent);
        let now = Instant::now();
        sent.retain(|(_, _, at)| now.duration_since(*at) < SENT_TTL);
        if sent.len() >= SENT_MAX {
            sent.pop_front();
        }
        sent.push_back((session.to_string(), normalize(body), now));
    }

    pub(super) fn take_sent(&self, session: &str, text: &str) -> bool {
        let text = normalize(text);
        let mut sent = lock(&self.sent);
        let now = Instant::now();
        sent.retain(|(_, _, at)| now.duration_since(*at) < SENT_TTL);
        match sent.iter().position(|(s, t, _)| s == session && *t == text) {
            Some(i) => {
                sent.remove(i);
                true
            }
            None => false,
        }
    }

    pub fn owner() -> Author {
        Author {
            kind: AuthorKind::Owner,
            id: "owner".into(),
            machine: None,
            device: None,
            agent: None,
        }
    }

    pub fn subscribe(&self) -> Receiver<ChatPush> {
        let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_QUEUE);
        lock(&self.subs).push(tx);
        rx
    }

    pub(crate) fn subscribe_ordered(&self) -> Receiver<OrderedChatPush> {
        let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_QUEUE);
        lock(&self.ordered_subs).push(tx);
        rx
    }

    pub fn subscribe_activity(&self) -> ActivityRx {
        let slot = Arc::new(activity::Slot::new(self.activity_consent.clone()));
        let mut subs = lock(&self.activity_subs);
        subs.retain(|s| Arc::strong_count(s) > 1);
        for (seq, event) in lock(&self.activity_latest).iter() {
            slot.put(*seq, event);
        }
        subs.push(slot.clone());
        ActivityRx(slot)
    }

    pub(crate) fn set_activity_consent(&self, on: bool) {
        let mut cur = self.activity_consent.load(Ordering::SeqCst);
        while (cur & 1 == 1) != on {
            match self.activity_consent.compare_exchange(
                cur,
                cur.wrapping_add(1),
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break,
                Err(next) => cur = next,
            }
        }
        if !on {
            let subs = lock(&self.activity_subs);
            lock(&self.activity_latest).clear();
            for s in subs.iter() {
                s.clear();
            }
        }
    }

    pub(crate) fn set_claude_read(&self, on: bool) {
        self.claude_read.store(on, Ordering::SeqCst);
    }

    pub(crate) fn claude_read(&self) -> bool {
        self.claude_read.load(Ordering::SeqCst)
    }

    pub(crate) fn asking_poll(&self, session: &str) -> Option<AskPoll> {
        if !self.claude_read() {
            return None;
        }
        lock(&self.tails).get(session)?.asking_poll().cloned()
    }

    pub(crate) fn retire_activity(&self, room: &RoomRef) {
        let subs = lock(&self.activity_subs);
        lock(&self.activity_latest).retain(|(_, event)| &event.room != room);
        for s in subs.iter() {
            s.forget(room);
            s.put_blank_idle(room);
        }
    }

    #[cfg(test)]
    pub(crate) fn activity_subscribers(&self) -> usize {
        lock(&self.activity_subs).len()
    }

    pub(crate) fn publish_activity(&self, event: &ChatActivity) -> Option<(u64, u64)> {
        if self.activity_consent.load(Ordering::SeqCst) & 1 == 0 {
            return None;
        }
        let mut subs = lock(&self.activity_subs);
        let epoch = self.activity_consent.load(Ordering::SeqCst);
        if epoch & 1 == 0 {
            return None;
        }
        let seq = self.activity_seq.fetch_add(1, Ordering::SeqCst) + 1;
        subs.retain(|s| Arc::strong_count(s) > 1);
        {
            let mut latest = lock(&self.activity_latest);
            latest.retain(|(_, e)| e.room != event.room);
            if event.state == tmgr_ipc::chat::ActivityState::Working {
                if latest.len() >= 256 {
                    latest.remove(0);
                }
                latest.push((seq, event.clone()));
            }
        }
        for s in subs.iter() {
            s.put(seq, event);
        }
        Some((epoch, seq))
    }

    pub fn history(
        &self,
        room: &RoomRef,
        before: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Vec<ChatMessage>, String> {
        self.own(room)?;
        self.store()?.history(room, before, limit)
    }

    pub fn message(&self, room: &RoomRef, id: &str) -> Result<Option<ChatMessage>, String> {
        self.own(room)?;
        self.store()?.get(room, id)
    }

    pub fn after(&self, room: &RoomRef, id: &str) -> Result<Option<Vec<ChatMessage>>, String> {
        self.own(room)?;
        self.store()?.after(room, id)
    }

    pub fn search(
        &self,
        query: &str,
        room: Option<&RoomRef>,
        limit: Option<u32>,
    ) -> Result<Vec<ChatMessage>, String> {
        if let Some(r) = room {
            self.own(r)?;
        }
        self.store()?.search(query, room, limit)
    }

    pub(crate) fn set_observed_effort(&self, session: &str, effort: Option<&str>) -> bool {
        let mut tails = lock(&self.tails);
        let Some(tail) = tails.get_mut(session) else {
            return false;
        };
        let next = effort.map(str::to_owned);
        if tail.meta.effort == next {
            return false;
        }
        tail.meta.effort = next;
        true
    }

    #[cfg(test)]
    pub(crate) fn seed_tail_meta_for_test(&self, session: &str, model: &str, effort: Option<&str>) {
        let mut tail = tail::Tail::placeholder();
        tail.meta.model = Some(model.to_owned());
        tail.meta.effort = effort.map(str::to_owned);
        lock(&self.tails).insert(session.to_owned(), tail);
    }

    pub fn rooms(&self, sessions: &[SessionInfo], unrestricted: Option<&str>) -> Vec<RoomInfo> {
        let last = |room: &RoomRef| self.store.as_ref().and_then(|s| s.last(room));
        let manager = self.manager_room();
        let live = sessions
            .iter()
            .find(|s| s.manager && s.state.kind != StateKind::Exited);
        let (live_meta, live_asking) = live
            .and_then(|s| {
                lock(&self.tails)
                    .get(&s.id)
                    .map(|t| (t.meta.clone(), t.asking()))
            })
            .unzip();
        let mut out = vec![RoomInfo {
            last: last(&manager),
            room: manager,
            title: "Manager".into(),
            agent: None,
            state: live.map(|s| state_name(s.state.kind, live_asking == Some(true)).into()),
            context_pct: live_meta.as_ref().and_then(|m| m.context_pct),
            context_tokens: live_meta.and_then(|m| m.context_tokens),
            model: None,
            effort: None,
            effort_options: None,
            unrestricted: unrestricted.is_some(),
            mention: None,
            terminal_draft: None,
            questions: Vec::new(),
            artifact_count: None,
            active_dialog: None,
            capture_blocked: None,
            limit_hit: None,
            switch_bypass: false,
            no_sandbox: false,
            bypass: false,
            manager_running: Some(live.is_some()),
            handoff_from: None,
        }];
        let live_id = live.map(|s| s.id.as_str());
        let mut sessions: Vec<&SessionInfo> = sessions
            .iter()
            .filter(|s| live_id != Some(s.id.as_str()))
            .collect();
        sessions.sort_by(|a, b| {
            a.created_ms
                .cmp(&b.created_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        for s in sessions {
            let room = self.session_room(&s.id);
            if room.validate().is_err() {
                continue;
            }
            let (meta, asking) = lock(&self.tails)
                .get(&s.id)
                .map(|t| (t.meta.clone(), t.asking()))
                .unzip();
            out.push(RoomInfo {
                last: last(&room),
                room,
                title: s.name.clone(),
                agent: s.profile.clone(),
                state: Some(state_name(s.state.kind, asking == Some(true)).into()),
                context_pct: meta.as_ref().and_then(|m| m.context_pct),
                context_tokens: meta.as_ref().and_then(|m| m.context_tokens),
                model: meta
                    .as_ref()
                    .and_then(|m| m.model.clone())
                    .or_else(|| crate::daemon::argv_model(&s.argv).map(str::to_owned)),
                effort: meta.and_then(|m| m.effort),
                effort_options: None,
                unrestricted: unrestricted == Some(s.id.as_str()),
                mention: None,
                terminal_draft: None,
                questions: Vec::new(),
                artifact_count: None,
                active_dialog: None,
                capture_blocked: None,
                limit_hit: s.limit.as_ref().and_then(|hit| {
                    let line: String = hit
                        .line
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(200)
                        .collect();
                    let line = line.trim().to_owned();
                    (!line.is_empty()).then_some(tmgr_ipc::api::LimitHit {
                        line,
                        at_ms: hit.at_ms,
                    })
                }),
                switch_bypass: s.permission_mode.as_deref() == Some("bypass") || s.no_sandbox,
                no_sandbox: s.no_sandbox,
                bypass: s.permission_mode.as_deref() == Some("bypass"),
                manager_running: None,
                handoff_from: s
                    .handoff_from
                    .clone()
                    .filter(|p| tmgr_ipc::chat::valid_token(p) && p != &s.id),
            });
        }
        out
    }
}

fn reply_author(author: &Author) -> &'static str {
    match author.kind {
        AuthorKind::Owner => "Owner",
        AuthorKind::Manager => "Manager",
        AuthorKind::Session => "Agent",
        AuthorKind::System => "System",
    }
}

pub(crate) fn with_reply_context(original: &ChatMessage, body: &str, turn: &str) -> String {
    let author = reply_author(&original.author);
    // A leading quote may be a mobile selection or unrelated user text. Always
    // include the referenced message, but keep the excerpt shorter when the
    // composer has already supplied a quote.
    let excerpt_limit = if body.trim_start().starts_with('>') {
        240
    } else {
        2048
    };
    let excerpt: String = original
        .body_md
        .char_indices()
        .take_while(|(i, ch)| i + ch.len_utf8() <= excerpt_limit)
        .map(|(_, ch)| ch)
        .collect();
    if excerpt.trim().is_empty() {
        return turn.to_owned();
    }
    let quote = excerpt
        .lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("Replying to an earlier {author} message:\n{quote}\n\n{turn}")
}

fn state_name(kind: StateKind, asking: bool) -> &'static str {
    match kind {
        StateKind::Starting => "starting",
        StateKind::Working | StateKind::Waiting if asking => "asking",
        StateKind::Working => "working",
        StateKind::Waiting => "waiting",
        StateKind::Blocked => "blocked",
        StateKind::Exited => "exited",
    }
}

impl crate::manager::ChatPort for std::sync::Arc<Chat> {
    fn post(&self, mut msg: ChatMessage) -> Result<ChatMessage, String> {
        msg.mention = None;
        self.append(msg)
    }

    fn history(&self, room: &RoomRef, limit: u32) -> Result<Vec<ChatMessage>, String> {
        Chat::history(self, room, None, Some(limit))
    }

    fn message(&self, room: &RoomRef, id: &str) -> Result<Option<ChatMessage>, String> {
        Chat::message(self, room, id)
    }

    fn after(&self, room: &RoomRef, id: &str) -> Result<Option<Vec<ChatMessage>>, String> {
        Chat::after(self, room, id)
    }
}

fn fresh(ts_ms: u64, now_ms: u64) -> bool {
    !(ts_ms < now_ms && now_ms - ts_ms > FRESH_PAST_MS) && ts_ms <= now_ms + FRESH_FUTURE_MS
}

fn same_content(a: &ChatMessage, b: &ChatMessage) -> bool {
    let mut a = a.clone();
    a.mention = b.mention.clone();
    a == *b
}

fn system_message(room: &RoomRef, id: String, ts_ms: u64, text: &str) -> ChatMessage {
    ChatMessage {
        secret_drop: None,
        artifact: None,
        dialog_ref: None,
        poll: None,
        v: CHAT_V,
        id,
        room: room.clone(),
        author: Author {
            kind: AuthorKind::System,
            id: "runner".into(),
            machine: None,
            device: None,
            agent: None,
        },
        ts_ms,
        kind: MessageKind::System,
        body_md: text.into(),
        attachments: Vec::new(),
        reply_to: None,
        decision: None,
        session_meta: None,
        user_turn: false,
        mention: None,
    }
}

pub fn prompt_bytes(body: &str) -> Vec<u8> {
    let clean: String = body
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect();
    format!("\x1b[200~{clean}\x1b[201~\r").into_bytes()
}

#[cfg(test)]
mod tests {
    #[test]
    fn same_reply_ignores_emphasis_wrapping_and_a_notify_line_but_not_real_differences() {
        let base = "All three sessions are idle right now and nothing waits for approval.";
        assert!(same_reply(&format!("**{base}**\r\n\nNotify: no"), base));
        assert!(same_reply(
            base,
            &format!("{base}\n\nMirrored into the UI room.")
        ));
        assert!(!same_reply(base, &format!("{base}\n{}", "x".repeat(80))));
        assert!(!same_reply(
            "foo_bar baz qux quux corge grault garply",
            "foobar baz qux quux corge grault garply"
        ));
        assert!(!same_reply("Notify: yes", "Notify: no"));
        assert!(!same_reply("***", "```"));
        assert!(same_reply("***", "***"));
    }

    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn every_gate_refusal_maps_to_its_own_code() {
        assert_eq!(busy_code("agent takes no input mid-turn"), "midturn");
        assert_eq!(busy_code("previous input settling"), "settling");
        assert_eq!(busy_code("blocked on a dialog"), "dialog");
        assert_eq!(busy_code("input box has unsent text"), "draft");
        assert_eq!(busy_code("input still queued"), "input");
        assert_eq!(busy_code("input queue full"), "input");
        assert_eq!(busy_code("something new"), "prompt");
    }

    fn client_for(dir: &Path) -> std::sync::Arc<crate::mgr_rpc::relay::RpcClient> {
        use crate::mgr_rpc::relay::{MachinesCache, RpcClient, RpcInbox};
        std::sync::Arc::new(RpcClient::new(
            std::sync::Arc::new(RpcInbox::new()),
            std::sync::Arc::new(MachinesCache::new(dir)),
            std::sync::Arc::new(|_, _, _, _| Ok(())),
            std::sync::Arc::new(|| 0),
        ))
    }

    #[test]
    fn an_open_question_shows_as_asking_only_for_a_live_turn() {
        for (kind, asking, want) in [
            (StateKind::Starting, true, "starting"),
            (StateKind::Working, true, "asking"),
            (StateKind::Waiting, true, "asking"),
            (StateKind::Blocked, true, "blocked"),
            (StateKind::Exited, true, "exited"),
            (StateKind::Working, false, "working"),
            (StateKind::Waiting, false, "waiting"),
        ] {
            assert_eq!(state_name(kind, asking), want, "{kind:?} asking={asking}");
        }
    }

    #[test]
    fn the_rpc_client_slot_starts_empty_and_can_be_set_and_cleared() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(t.path());
        assert!(chat.rpc_client().is_none());
        let c = client_for(t.path());
        chat.set_rpc_client(Some(c.clone()));
        assert!(std::sync::Arc::ptr_eq(&chat.rpc_client().unwrap(), &c));
        chat.set_rpc_client(None);
        assert!(chat.rpc_client().is_none());
    }

    #[test]
    fn secret_card_persists_only_generic_metadata_after_cap_send() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(t.path());
        let url = "https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV";
        let sent = Arc::new(Mutex::new(0));
        let observed = sent.clone();
        chat.set_secret_sender(Some(Arc::new(move |card, cap| {
            assert_eq!(card.id, cap.card_id);
            assert_eq!(card.room, cap.room);
            assert_eq!(
                card.author.machine.as_deref(),
                Some(card.room.machine.as_str())
            );
            assert_eq!(card.body_md, "One-time secret");
            assert_eq!(
                card.secret_drop.as_ref().unwrap().cap_sha256,
                tmgr_ipc::api::sha256_hex(cap.url.as_bytes())
            );
            assert!(!serde_json::to_string(card).unwrap().contains(&cap.url));
            *lock(&observed) += 1;
            Ok(2)
        })));
        let (id, count) = chat
            .publish_secret(url.into(), SecretContentKind::Text, now_ms() + 3_500_000)
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(*lock(&sent), 1);
        let stored = fs::read_to_string(t.path().join("chat/manager.jsonl")).unwrap();
        assert!(stored.contains(&id));
        assert!(stored.contains("One-time secret"));
        assert!(!stored.contains(url));
    }

    #[test]
    fn failed_secret_cap_send_leaves_no_local_card() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(t.path());
        chat.set_secret_sender(Some(Arc::new(|_, _| Err("delivery failed".into()))));
        let url = "https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV";
        assert!(chat
            .publish_secret(url.into(), SecretContentKind::Text, now_ms() + 3_500_000)
            .is_err());
        assert!(!t.path().join("chat/manager.jsonl").exists());
    }

    #[test]
    fn secret_kind_cannot_disagree_with_url_path() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(t.path());
        chat.set_secret_sender(Some(Arc::new(|_, _| panic!("must reject before relay"))));
        let file_url = "https://onetime.aow.space/f/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV";
        assert!(chat
            .publish_secret(
                file_url.into(),
                SecretContentKind::Text,
                now_ms() + 3_500_000
            )
            .is_err());
    }

    #[test]
    fn relay_self_is_none_until_published_and_carries_the_machine_id() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(t.path());
        assert!(chat.relay_self().is_none());
        chat.set_relay_device(Some(("dev".into(), "fp".into())));
        let me = chat.relay_self().unwrap();
        assert_eq!(me.id, chat.machine());
        assert_eq!((me.device_id.as_str(), me.fp.as_str()), ("dev", "fp"));
        chat.set_relay_device(None);
        assert!(chat.relay_self().is_none());
    }

    #[test]
    fn the_machine_id_is_created_once_private_and_stable() {
        let t = tempfile::tempdir().unwrap();
        let a = machine_id(t.path()).unwrap();
        assert!(valid_machine_id(&a), "{a}");
        assert_eq!(machine_id(t.path()).unwrap(), a);
        let mode = fs::metadata(t.path().join("machine.id"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let other = tempfile::tempdir().unwrap();
        assert_ne!(machine_id(other.path()).unwrap(), a);
        assert_eq!(fs::read_dir(t.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_malformed_machine_id_is_an_error_not_a_silent_rewrite() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("machine.id"), "my-laptop").unwrap();
        assert!(machine_id(t.path()).is_err());
        assert_eq!(
            fs::read_to_string(t.path().join("machine.id")).unwrap(),
            "my-laptop"
        );
    }

    #[test]
    fn a_restarted_chat_keeps_its_machine_and_history() {
        let t = tempfile::tempdir().unwrap();
        let a = Chat::open(t.path());
        let room = a.manager_room();
        a.post(room.clone(), Chat::owner(), "hello".into(), None, vec![])
            .unwrap();
        let b = Chat::open(t.path());
        assert_eq!(b.machine(), a.machine());
        assert_eq!(b.history(&room, None, None).unwrap()[0].body_md, "hello");
    }

    fn session_info(id: &str) -> SessionInfo {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "argv": [], "cwd": "/w", "profile": "claude-code",
            "state": {"kind": "waiting", "since_ms": 1, "detail": null, "exit_code": null},
            "created_ms": 5, "cols": 80, "rows": 24, "shim_pid": 1, "child_pid": 2
        }))
        .unwrap()
    }

    #[test]
    fn the_live_manager_session_has_no_room_of_its_own_and_lends_its_state_to_the_manager_room() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let mut live = session_info("s_aaaaaaaaaa");
        live.manager = true;
        let other = session_info("s_bbbbbbbbbb");
        let rooms = c.rooms(&[live.clone(), other.clone()], Some("s_aaaaaaaaaa"));
        let sessions: Vec<_> = rooms
            .iter()
            .filter_map(|r| r.room.session.clone())
            .collect();
        assert_eq!(sessions, ["s_bbbbbbbbbb"]);
        assert_eq!(rooms[0].state.as_deref(), Some("waiting"));
        assert!(rooms[0].unrestricted);
        live.state.kind = StateKind::Exited;
        let rooms = c.rooms(&[live, other], None);
        assert_eq!(rooms.len(), 3);
        assert_eq!(rooms[0].state, None);
    }

    #[test]
    fn only_the_unrestricted_managers_rooms_carry_the_flag() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let sessions = [session_info("s_aaaaaaaaaa"), session_info("s_bbbbbbbbbb")];
        let flags = |rooms: Vec<RoomInfo>| rooms.iter().map(|r| r.unrestricted).collect::<Vec<_>>();
        assert_eq!(flags(c.rooms(&sessions, None)), [false, false, false]);
        assert_eq!(
            flags(c.rooms(&sessions, Some("s_bbbbbbbbbb"))),
            [true, false, true]
        );
        let plain = serde_json::to_value(&c.rooms(&sessions, None)[0]).unwrap();
        assert!(plain.get("unrestricted").is_none());
    }

    #[test]
    fn rooms_of_another_machine_are_refused() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let foreign = RoomRef::manager("mx_ffffffffffffffff");
        assert!(c
            .post(foreign.clone(), Chat::owner(), "x".into(), None, vec![])
            .is_err());
        assert!(c.history(&foreign, None, None).is_err());
    }

    #[test]
    fn minted_ids_sort_in_creation_order_and_subscribers_get_every_message() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let rx = c.subscribe();
        let room = c.session_room("s_abcdefghij");
        let ids: Vec<String> = (0..50)
            .map(|i| {
                c.post(room.clone(), Chat::owner(), format!("m{i}"), None, vec![])
                    .unwrap()
                    .id
            })
            .collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        let pushed: Vec<String> = rx.try_iter().map(|p| p.message.id).collect();
        assert_eq!(pushed, ids);
    }

    #[test]
    fn a_slow_activity_subscriber_is_never_evicted_and_the_latest_event_per_room_wins() {
        let (_t, c) = chat();
        c.set_activity_consent(true);
        let rx = c.subscribe_activity();
        let rooms = [c.manager_room(), c.session_room("s_abcdefghij")];
        for i in 0..5000 {
            for room in &rooms {
                c.publish_activity(&ChatActivity {
                    v: 1,
                    room: room.clone(),
                    state: tmgr_ipc::chat::ActivityState::Working,
                    current: Some(format!("Bash: step {i}")),
                    used: Vec::new(),
                    calls: Vec::new(),
                });
            }
        }
        assert_eq!(lock(&c.activity_subs).len(), 1);
        let got = rx.take(Duration::ZERO);
        assert_eq!(got.len(), 2);
        assert!(got
            .iter()
            .all(|e| e.current.as_deref() == Some("Bash: step 4999")));
        assert!(rx.take(Duration::ZERO).is_empty());
        drop(rx);
        c.publish_activity(&got[0]);
        assert!(lock(&c.activity_subs).is_empty());
    }

    fn activity_in(room: &RoomRef, current: &str) -> ChatActivity {
        ChatActivity {
            v: 1,
            room: room.clone(),
            state: tmgr_ipc::chat::ActivityState::Working,
            current: Some(current.into()),
            used: Vec::new(),
            calls: Vec::new(),
        }
    }

    #[test]
    fn a_late_activity_subscriber_receives_the_latest_working_state() {
        let (_t, c) = chat();
        c.set_activity_consent(true);
        let room = c.session_room("s_abcdefghij");
        c.publish_activity(&activity_in(&room, "Bash: ls"));
        c.publish_activity(&activity_in(&room, "Bash: cargo test"));
        let rx = c.subscribe_activity();
        let got = rx.take(Duration::ZERO);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].room, room);
        assert_eq!(got[0].current.as_deref(), Some("Bash: cargo test"));
    }

    #[test]
    fn a_late_activity_subscriber_does_not_receive_finished_idle_activity() {
        let (_t, c) = chat();
        c.set_activity_consent(true);
        let room = c.session_room("s_abcdefghij");
        c.publish_activity(&activity_in(&room, "Bash: ls"));
        c.publish_activity(&ChatActivity {
            v: 1,
            room: room.clone(),
            state: tmgr_ipc::chat::ActivityState::Idle,
            current: None,
            used: vec!["Bash: ls".into()],
            calls: Vec::new(),
        });
        assert!(c.subscribe_activity().take(Duration::ZERO).is_empty());
    }

    #[test]
    fn a_late_subscriber_does_not_receive_activity_after_consent_is_revoked() {
        let (_t, c) = chat();
        c.set_activity_consent(true);
        c.publish_activity(&activity_in(&c.manager_room(), "Bash: ls"));
        c.set_activity_consent(false);
        c.set_activity_consent(true);
        assert!(c.subscribe_activity().take(Duration::ZERO).is_empty());
    }

    #[test]
    fn a_late_subscriber_does_not_receive_a_retired_room() {
        let (_t, c) = chat();
        c.set_activity_consent(true);
        let room = c.session_room("s_abcdefghij");
        c.publish_activity(&activity_in(&room, "Bash: ls"));
        c.retire_activity(&room);
        assert!(c.subscribe_activity().take(Duration::ZERO).is_empty());
    }

    #[test]
    fn a_late_subscriber_snapshot_is_bounded_to_the_newest_256_rooms() {
        let (_t, c) = chat();
        c.set_activity_consent(true);
        for i in 0..300 {
            c.publish_activity(&activity_in(
                &c.session_room(&format!("s_{i:010}")),
                "Bash: ls",
            ));
        }
        let got = c.subscribe_activity().take(Duration::ZERO);
        assert_eq!(got.len(), 256);
        assert_eq!(got[0].room, c.session_room("s_0000000044"));
    }

    #[test]
    fn revoked_consent_drops_queued_activity_and_silences_publishing_until_it_returns() {
        let (_t, c) = chat();
        let room = c.manager_room();
        c.set_activity_consent(true);
        let rx = c.subscribe_activity();
        c.publish_activity(&activity_in(&room, "Bash: ls"));
        c.set_activity_consent(false);
        c.publish_activity(&activity_in(&room, "Bash: rm"));
        assert!(rx.take(Duration::ZERO).is_empty());
        c.set_activity_consent(true);
        c.publish_activity(&activity_in(&room, "Bash: cargo"));
        let got = rx.take(Duration::ZERO);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].current.as_deref(), Some("Bash: cargo"));
    }

    #[test]
    fn an_event_queued_before_revocation_is_not_handed_out_after_it() {
        let (_t, c) = chat();
        c.set_activity_consent(true);
        let rx = c.subscribe_activity();
        c.publish_activity(&activity_in(&c.manager_room(), "Bash: ls"));
        c.activity_consent.fetch_add(1, Ordering::SeqCst);
        assert!(rx.take(Duration::ZERO).is_empty());
    }

    #[test]
    fn subscribing_prunes_dead_slots_without_any_event() {
        let (_t, c) = chat();
        for _ in 0..1000 {
            drop(c.subscribe_activity());
        }
        assert!(c.activity_subscribers() <= 1);
    }

    #[test]
    fn past_the_room_limit_the_oldest_room_is_evicted_and_the_newest_kept() {
        let (_t, c) = chat();
        c.set_activity_consent(true);
        let rx = c.subscribe_activity();
        let room = |i: usize| c.session_room(&format!("s_{i:010}"));
        for i in 0..300 {
            c.publish_activity(&activity_in(&room(i), "Bash: ls"));
        }
        c.publish_activity(&activity_in(&room(299), "Bash: cargo"));
        let got = rx.take(Duration::ZERO);
        assert_eq!(got.len(), 256);
        assert_eq!(got[0].room, room(44));
        assert_eq!(got[255].room, room(299));
        assert_eq!(got[255].current.as_deref(), Some("Bash: cargo"));
    }

    #[test]
    fn a_dropped_subscriber_is_forgotten() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        drop(c.subscribe());
        c.post(c.manager_room(), Chat::owner(), "x".into(), None, vec![])
            .unwrap();
        assert!(lock(&c.subs).is_empty());
    }

    #[test]
    fn prompt_bytes_wrap_the_body_in_a_paste_and_drop_escapes() {
        let b = prompt_bytes("a\nb\x1b[201~c\x07");
        assert_eq!(b, b"\x1b[200~a\nb[201~c\x1b[201~\r");
    }

    const NOW: u64 = 1_800_000_000_000;

    fn incoming(room: RoomRef, n: u64, ts: u64, body: &str) -> Incoming {
        Incoming {
            room,
            id: message_id_at(n, [7; 10]),
            ts_ms: ts,
            body_md: body.into(),
            reply_to: None,
            attachments: Vec::new(),
            device: Some("d_phone1".into()),
            owner_device: false,
            client: "relay".into(),
        }
    }

    fn chat() -> (tempfile::TempDir, Chat) {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        (t, c)
    }

    fn texts(c: &Chat, room: &RoomRef) -> Vec<(AuthorKind, String)> {
        c.history(room, None, None)
            .unwrap()
            .into_iter()
            .map(|m| (m.author.kind, m.body_md))
            .collect()
    }

    fn no_session(_: &str) -> bool {
        false
    }

    #[test]
    fn a_fresh_ingest_is_stored_with_the_device_and_delivered_once() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let calls = std::cell::Cell::new(0);
        let deliver = |body: &str| {
            assert_eq!(body, "run it");
            calls.set(calls.get() + 1);
            Delivery::Delivered
        };
        let r = c
            .ingest(
                incoming(room.clone(), 1, NOW - 1000, "run it"),
                NOW,
                no_session,
                deliver,
            )
            .unwrap();
        assert!(r.delivered && !r.duplicate);
        assert_eq!(r.message.author.kind, AuthorKind::Owner);
        assert_eq!(r.message.author.device.as_deref(), Some("d_phone1"));
        assert_eq!(r.message.ts_ms, NOW - 1000);
        assert_eq!(calls.get(), 1);
        assert_eq!(
            texts(&c, &room),
            [(AuthorKind::Owner, "run it".to_string())]
        );
    }

    #[test]
    fn a_reply_from_the_phone_reaches_the_agent_with_its_original_context() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let original = c
            .post(
                room.clone(),
                Chat::owner(),
                "Which cards?".into(),
                None,
                vec![],
            )
            .unwrap();
        let mut reply = incoming(room.clone(), 1, NOW, "These four, please");
        reply.reply_to = Some(original.id.clone());
        let result = c
            .ingest(reply, NOW, no_session, |body| {
                assert_eq!(
                    body,
                    "Replying to an earlier Owner message:\n> Which cards?\n\nThese four, please"
                );
                Delivery::Delivered
            })
            .unwrap();
        assert_eq!(result.message.body_md, "These four, please");
        assert_eq!(
            result.message.reply_to.as_deref(),
            Some(original.id.as_str())
        );
        assert_eq!(texts(&c, &room).last().unwrap().1, "These four, please");
    }

    #[test]
    fn a_queued_reply_keeps_context_after_the_runner_reopens() {
        let (t, c) = chat();
        let room = c.manager_room();
        let original = c
            .post(
                room.clone(),
                Chat::owner(),
                "Prior answer".into(),
                None,
                vec![],
            )
            .unwrap();
        let mut reply = incoming(room.clone(), 1, NOW, "Follow up");
        reply.reply_to = Some(original.id);
        c.ingest(reply, NOW, no_session, |_| Delivery::Busy(None))
            .unwrap();
        drop(c);
        let reopened = Chat::open(t.path());
        assert_eq!(
            drain_all(&reopened, NOW + 1),
            ["Replying to an earlier Owner message:\n> Prior answer\n\nFollow up"]
        );
    }

    #[test]
    fn reply_context_is_limited_to_the_room_and_bounded() {
        let (_t, c) = chat();
        let manager = c.manager_room();
        let session = c.session_room("s_other");
        let original = c
            .post(
                manager.clone(),
                Chat::owner(),
                "private text".into(),
                None,
                vec![],
            )
            .unwrap();
        assert_eq!(
            c.turn_body(&session, "new message", &[], Some(&original.id)),
            "new message"
        );
        assert_eq!(
            c.turn_body(&manager, "new message", &[], Some("invalid")),
            "new message"
        );
        let long = c
            .post(
                manager.clone(),
                Chat::owner(),
                "🦀".repeat(2000),
                None,
                vec![],
            )
            .unwrap();
        let turn = c.turn_body(&manager, "new message", &[], Some(&long.id));
        assert_eq!(turn.matches('🦀').count(), 512);
        assert!(turn.ends_with("\n\nnew message"));
    }

    #[test]
    fn a_selected_quote_keeps_bounded_original_context() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let original = c
            .post(
                room.clone(),
                Chat::owner(),
                "Long original answer with a useful phrase".into(),
                None,
                vec![],
            )
            .unwrap();
        let body = "> useful phrase\n\nPlease expand this";
        let turn = c.turn_body(&room, body, &[], Some(&original.id));
        assert_eq!(
            turn,
            format!("Replying to an earlier Owner message:\n> Long original answer with a useful phrase\n\n{body}")
        );
    }

    #[test]
    fn an_unrelated_leading_quote_does_not_hide_the_referenced_message() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let original = c
            .post(
                room.clone(),
                Chat::owner(),
                "Actual answer about four cards".into(),
                None,
                vec![],
            )
            .unwrap();
        let body = "> A different quote\n\nWhich cards?";
        let turn = c.turn_body(&room, body, &[], Some(&original.id));
        assert!(turn.contains("> Actual answer about four cards"));
        assert!(turn.ends_with(body));
    }

    #[test]
    fn a_reply_keeps_attachment_text_with_the_new_message() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let original = c
            .post(
                room.clone(),
                Chat::owner(),
                "See image".into(),
                None,
                vec![],
            )
            .unwrap();
        let attachment = Attachment {
            name: "screenshot.png".into(),
            mime: "image/png".into(),
            size: 1,
            sha256: "a".repeat(64),
        };
        let turn = c.turn_body(&room, "What is this?", &[attachment], Some(&original.id));
        assert!(turn.starts_with("Replying to an earlier Owner message:\n> See image"));
        assert!(turn.contains("What is this?\n\nAttached files:"));
        assert!(turn.contains("screenshot.png"));
    }

    #[test]
    fn a_fresh_ingest_without_a_target_is_stored_with_the_real_reason() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let r = c
            .ingest(
                incoming(room.clone(), 1, NOW, "hi"),
                NOW,
                no_session,
                |_| Delivery::Gone("no manager is running".into()),
            )
            .unwrap();
        assert!(!r.delivered);
        assert_eq!(
            texts(&c, &room)[1],
            (
                AuthorKind::System,
                "Not delivered: no manager is running.".to_string()
            )
        );
        assert!(c.queued_ids(&room).is_empty());
    }

    #[test]
    fn a_stale_or_future_message_is_stored_with_a_note_and_never_delivered() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let never = |_: &str| -> Delivery { panic!("must not deliver") };
        let r = c
            .ingest(
                incoming(room.clone(), 1, NOW - FRESH_PAST_MS - 1, "old"),
                NOW,
                no_session,
                never,
            )
            .unwrap();
        assert!(!r.delivered);
        let r = c
            .ingest(
                incoming(room.clone(), 2, NOW + FRESH_FUTURE_MS + 1, "future"),
                NOW,
                no_session,
                never,
            )
            .unwrap();
        assert!(!r.delivered);
        let h = texts(&c, &room);
        assert_eq!(h.len(), 4);
        assert_eq!(
            h[1],
            (
                AuthorKind::System,
                "Not delivered: older than 10 minutes.".to_string()
            )
        );
        assert_eq!(h[3].0, AuthorKind::System);
        let edge = c
            .ingest(
                incoming(room.clone(), 3, NOW - FRESH_PAST_MS, "edge"),
                NOW,
                no_session,
                |_| Delivery::Delivered,
            )
            .unwrap();
        assert!(edge.delivered);
        let edge = c
            .ingest(
                incoming(room, 4, NOW + FRESH_FUTURE_MS, "edge2"),
                NOW,
                no_session,
                |_| Delivery::Delivered,
            )
            .unwrap();
        assert!(edge.delivered);
    }

    #[test]
    fn a_busy_target_queues_the_message_without_a_note_until_drain_delivers_it() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let r = c
            .ingest(
                incoming(room.clone(), 1, NOW, "hello"),
                NOW,
                no_session,
                |_| Delivery::Busy(None),
            )
            .unwrap();
        assert!(!r.delivered);
        assert_eq!(c.queued_ids(&room), std::slice::from_ref(&r.message.id));
        assert_eq!(texts(&c, &room).len(), 1);
        let got = std::cell::RefCell::new(Vec::new());
        c.drain_queue(NOW + 1, |_, body, client, _, _| {
            got.borrow_mut()
                .push((body.to_string(), client.to_string()));
            Delivery::Delivered
        });
        assert_eq!(*got.borrow(), [("hello".to_string(), "relay".to_string())]);
        assert!(c.queued_ids(&room).is_empty());
        assert_eq!(texts(&c, &room).len(), 1);
    }

    #[test]
    fn both_relay_clients_take_the_untrusted_relay_delivery_path_and_both_get_receipts() {
        assert!(is_relay_client(RELAY_CLIENT));
        assert!(is_relay_client(RELAY_MOBILE_CLIENT));
        assert!(!is_relay_client("remote"));
        assert!(!is_relay_client("desktop"));
        let (_t, c) = chat();
        let got = std::sync::Arc::new(std::sync::Mutex::new(0));
        let g = got.clone();
        c.set_receipt_sink(Some(std::sync::Arc::new(move |_| {
            *g.lock().unwrap() += 1;
            true
        })));
        c.receipt(
            RELAY_MOBILE_CLIENT,
            Some("d1"),
            "m_00000000000000000000000000000001",
            ReceiptState::Queued,
            None,
        );
        assert_eq!(*got.lock().unwrap(), 1);
    }

    #[test]
    fn a_duplicate_id_is_not_queued_twice() {
        let (_t, c) = chat();
        let room = c.manager_room();
        for _ in 0..2 {
            c.ingest(
                incoming(room.clone(), 1, NOW, "hello"),
                NOW,
                no_session,
                |_| Delivery::Busy(None),
            )
            .unwrap();
        }
        assert_eq!(c.queued_ids(&room).len(), 1);
    }

    #[test]
    fn a_full_queue_notes_it_and_a_gone_target_notes_its_reason_never_busy() {
        let (_t, c) = chat();
        let room = c.manager_room();
        for n in 1..=21 {
            c.ingest(incoming(room.clone(), n, NOW, "x"), NOW, no_session, |_| {
                Delivery::Busy(None)
            })
            .unwrap();
        }
        let h = texts(&c, &room);
        assert_eq!(
            h.last().unwrap().1,
            "Not delivered: the queue for this session is full (20 messages)."
        );
        assert!(h.iter().all(|(_, t)| !t.contains("busy")));
    }

    fn receipts_of(r: &Arc<Mutex<Vec<Receipt>>>) -> Vec<(String, ReceiptState, Option<String>)> {
        lock(r)
            .iter()
            .map(|r| (r.id.clone(), r.state, r.reason.clone()))
            .collect()
    }

    #[test]
    fn ingest_sends_a_receipt_per_outcome_including_the_time_refusals() {
        let (_t, c) = chat();
        let r = c.capture_receipts();
        let room = c.manager_room();
        let mut want = Vec::new();
        for (n, ts, deliver, state, reason) in [
            (
                1,
                NOW - FRESH_PAST_MS - 1,
                Delivery::Delivered,
                ReceiptState::Failed,
                Some("older than 10 minutes."),
            ),
            (
                2,
                NOW + FRESH_FUTURE_MS + 1,
                Delivery::Delivered,
                ReceiptState::Failed,
                Some("its time is too far ahead of this machine's clock."),
            ),
            (3, NOW, Delivery::Delivered, ReceiptState::Delivered, None),
            (
                5,
                NOW,
                Delivery::Gone("no manager is running".into()),
                ReceiptState::Failed,
                Some("no manager is running."),
            ),
            (4, NOW, Delivery::Busy(None), ReceiptState::Queued, None),
        ] {
            let inc = incoming(room.clone(), n, ts, "hello");
            want.push((inc.id.clone(), state, reason.map(str::to_owned)));
            c.ingest(inc, NOW, no_session, |_| deliver).unwrap();
        }
        assert_eq!(receipts_of(&r), want);
    }

    #[test]
    fn a_duplicate_ingest_sends_no_second_receipt() {
        let (_t, c) = chat();
        let r = c.capture_receipts();
        let room = c.manager_room();
        for _ in 0..2 {
            c.ingest(
                incoming(room.clone(), 1, NOW, "hi"),
                NOW,
                no_session,
                |_| Delivery::Delivered,
            )
            .unwrap();
        }
        assert_eq!(receipts_of(&r).len(), 1);
    }

    fn from_phone(room: RoomRef, n: u64) -> Incoming {
        Incoming {
            client: RELAY_MOBILE_CLIENT.into(),
            ..incoming(room, n, NOW, "hello")
        }
    }

    #[test]
    fn a_phone_gets_queued_delivered_and_failed_receipts_but_none_for_an_instant_delivery() {
        let (_t, c) = chat();
        let r = c.capture_receipts();
        let room = c.manager_room();
        let now = from_phone(room.clone(), 1);
        let late = from_phone(room.clone(), 2);
        let gone = from_phone(room.clone(), 3);
        let (late_id, gone_id) = (late.id.clone(), gone.id.clone());
        c.ingest(now, NOW, no_session, |_| Delivery::Delivered)
            .unwrap();
        c.ingest(late, NOW, no_session, |_| Delivery::Busy(Some("draft")))
            .unwrap();
        c.drain_queue(NOW + 1, |_, _, _, _, _| Delivery::Delivered);
        c.ingest(gone, NOW, no_session, |_| {
            Delivery::Gone("no manager is running".into())
        })
        .unwrap();
        assert_eq!(
            receipts_of(&r),
            [
                (late_id.clone(), ReceiptState::Queued, Some("draft".into())),
                (late_id, ReceiptState::Delivered, None),
                (
                    gone_id,
                    ReceiptState::Failed,
                    Some("no manager is running.".into())
                ),
            ]
        );
    }

    #[test]
    fn a_desktop_still_gets_a_receipt_for_an_instant_delivery() {
        let (_t, c) = chat();
        let r = c.capture_receipts();
        let inc = incoming(c.manager_room(), 1, NOW, "hello");
        let id = inc.id.clone();
        c.ingest(inc, NOW, no_session, |_| Delivery::Delivered)
            .unwrap();
        assert_eq!(receipts_of(&r), [(id, ReceiptState::Delivered, None)]);
    }

    #[test]
    fn a_queued_burst_of_20_from_a_phone_costs_at_most_two_receipts_per_message() {
        let (_t, c) = chat();
        let r = c.capture_receipts();
        let room = c.manager_room();
        for n in 1..=20 {
            c.ingest(from_phone(room.clone(), n), NOW, no_session, |_| {
                Delivery::Busy(None)
            })
            .unwrap();
        }
        while !c.queued_ids(&room).is_empty() {
            c.drain_queue(NOW + 1, |_, _, _, _, _| Delivery::Delivered);
        }
        let got = receipts_of(&r);
        assert_eq!(got.len(), 40);
        assert_eq!(
            got.iter()
                .filter(|(_, s, _)| *s == ReceiptState::Queued)
                .count(),
            20
        );
    }

    fn note_replies(c: &Chat, room: &RoomRef) -> Vec<Option<String>> {
        c.history(room, None, None)
            .unwrap()
            .into_iter()
            .filter(|m| m.author.kind == AuthorKind::System)
            .map(|m| m.reply_to)
            .collect()
    }

    #[test]
    fn not_delivered_notes_from_ingest_point_at_the_owner_message() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let mut want = Vec::new();
        for (n, ts, deliver) in [
            (1, NOW - FRESH_PAST_MS - 1, Delivery::Delivered),
            (2, NOW + FRESH_FUTURE_MS + 1, Delivery::Delivered),
            (3, NOW, Delivery::Refused("Not delivered: nope.")),
            (4, NOW, Delivery::Gone("no manager is running".into())),
        ] {
            let inc = incoming(room.clone(), n, ts, "hello");
            want.push(Some(inc.id.clone()));
            c.ingest(inc, NOW, no_session, |_| deliver).unwrap();
        }
        assert_eq!(note_replies(&c, &room), want);
    }

    #[test]
    fn a_refused_delivery_stores_the_message_and_posts_the_reason() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let r = c
            .ingest(
                incoming(room.clone(), 1, NOW, "hello"),
                NOW,
                no_session,
                |_| Delivery::Refused("Not delivered: nope."),
            )
            .unwrap();
        assert!(!r.delivered);
        let h = texts(&c, &room);
        assert_eq!(h[0].1, "hello");
        assert_eq!(
            h[1],
            (AuthorKind::System, "Not delivered: nope.".to_string())
        );
    }

    #[test]
    fn a_typed_delivery_remembers_what_was_typed_not_the_stored_body() {
        let (_t, c) = chat();
        let session = "s_abcdefghij";
        let room = c.session_room(session);
        let r = c
            .ingest(
                incoming(room.clone(), 1, NOW, "hello"),
                NOW,
                |_| true,
                |_| Delivery::Typed("[marker]\n\nhello".into()),
            )
            .unwrap();
        assert!(r.delivered);
        assert_eq!(r.message.body_md, "hello");
        assert!(!c.take_sent(session, "hello"));
        assert!(c.take_sent(session, "[marker]\n\nhello\n"));
    }

    #[test]
    fn the_same_id_and_content_is_a_no_op_and_different_content_conflicts() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let first = c
            .ingest(
                incoming(room.clone(), 1, NOW, "same"),
                NOW,
                no_session,
                |_| Delivery::Delivered,
            )
            .unwrap();
        let rx = c.subscribe();
        let again = c
            .ingest(
                incoming(room.clone(), 1, NOW, "same"),
                NOW,
                no_session,
                |_| -> Delivery { panic!("no second delivery") },
            )
            .unwrap();
        assert!(again.duplicate && !again.delivered);
        assert_eq!(again.message, first.message);
        assert!(rx.try_recv().is_err());
        let e = c
            .ingest(
                incoming(room.clone(), 1, NOW, "other"),
                NOW,
                no_session,
                |_| Delivery::Delivered,
            )
            .unwrap_err();
        assert!(matches!(e, IngestError::Conflict(_)));
        let e = c
            .ingest(
                incoming(room.clone(), 1, NOW - 1, "same"),
                NOW,
                no_session,
                |_| Delivery::Delivered,
            )
            .unwrap_err();
        assert!(matches!(e, IngestError::Conflict(_)));
        assert_eq!(texts(&c, &room), [(AuthorKind::Owner, "same".to_string())]);
    }

    #[test]
    fn a_duplicate_of_a_stale_message_adds_no_second_note() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let old = NOW - FRESH_PAST_MS - 5;
        c.ingest(
            incoming(room.clone(), 1, old, "old"),
            NOW,
            no_session,
            |_| Delivery::Delivered,
        )
        .unwrap();
        c.ingest(
            incoming(room.clone(), 1, old, "old"),
            NOW,
            no_session,
            |_| Delivery::Delivered,
        )
        .unwrap();
        assert_eq!(texts(&c, &room).len(), 2);
    }

    #[test]
    fn bad_ids_foreign_machines_and_unknown_rooms_are_refused() {
        let (_t, c) = chat();
        let mut m = incoming(c.manager_room(), 1, NOW, "x");
        m.id = "b_0123456789abcdef0123456789abcdef".into();
        assert!(matches!(
            c.ingest(m, NOW, no_session, |_| Delivery::Delivered),
            Err(IngestError::Invalid(_))
        ));
        let foreign = RoomRef::manager("mx_ffffffffffffffff");
        let m = incoming(foreign, 1, NOW, "x");
        assert!(matches!(
            c.ingest(m, NOW, no_session, |_| Delivery::Delivered),
            Err(IngestError::Invalid(_))
        ));
        let mut m = incoming(c.manager_room(), 1, NOW, "x");
        m.device = Some("bad device".into());
        assert!(matches!(
            c.ingest(m, NOW, no_session, |_| Delivery::Delivered),
            Err(IngestError::Invalid(_))
        ));
        let ghost = c.session_room("s_abcdefghij");
        let m = incoming(ghost.clone(), 1, NOW, "x");
        assert!(matches!(
            c.ingest(m, NOW, no_session, |_| Delivery::Delivered),
            Err(IngestError::NotFound(_))
        ));
        assert!(c.history(&ghost, None, None).unwrap().is_empty());
    }

    #[test]
    fn an_unavailable_store_is_a_storage_error_not_an_invalid_message() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("not-a-dir");
        fs::write(&file, b"x").unwrap();
        let c = Chat::open(&file);
        let m = incoming(c.manager_room(), 1, NOW, "x");
        assert!(matches!(
            c.ingest(m, NOW, no_session, |_| Delivery::Delivered),
            Err(IngestError::Storage(_))
        ));
    }

    #[test]
    fn a_receipt_the_sink_could_not_take_is_offered_again_until_it_is_accepted() {
        let (_t, c) = chat();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        let accept = Arc::new(AtomicBool::new(false));
        let gate = accept.clone();
        c.set_receipt_sink(Some(Arc::new(move |r| {
            lock(&log).push(r.id);
            gate.load(Ordering::SeqCst)
        })));
        let send = || c.receipt("relay", Some("d_phone1"), "m1", ReceiptState::Queued, None);
        send();
        accept.store(true, Ordering::SeqCst);
        send();
        send();
        assert_eq!(lock(&calls).len(), 2);
    }

    #[test]
    fn rejecting_a_relay_message_sends_one_failed_receipt_with_a_fixed_reason() {
        let (_t, c) = chat();
        let r = c.capture_receipts();
        c.reject_relay("d_phone1", "m1", REJECT_INVALID);
        c.reject_relay("d_phone1", "m1", REJECT_INVALID);
        assert_eq!(
            *lock(&r),
            [Receipt {
                device: "d_phone1".into(),
                id: "m1".into(),
                state: ReceiptState::Failed,
                reason: Some("invalid message".into()),
            }]
        );
    }

    #[test]
    fn a_session_room_exists_when_the_session_is_known_or_the_store_has_it() {
        let (_t, c) = chat();
        let room = c.session_room("s_abcdefghij");
        let known = |s: &str| s == "s_abcdefghij";
        c.ingest(incoming(room.clone(), 1, NOW, "a"), NOW, known, |_| {
            Delivery::Delivered
        })
        .unwrap();
        let r = c
            .ingest(incoming(room.clone(), 2, NOW, "b"), NOW, no_session, |_| {
                Delivery::Delivered
            })
            .unwrap();
        assert!(!r.duplicate);
        assert_eq!(texts(&c, &room).len(), 2);
    }

    #[test]
    fn system_once_writes_a_message_once_and_history_shows_it() {
        let (_t, c) = chat();
        let room = c.manager_room();
        let id = message_id_at(7, [3; 10]);
        assert!(c.system_once(&room, &id, NOW, "handed off").unwrap());
        assert!(!c.system_once(&room, &id, NOW, "handed off").unwrap());
        let all = c.history(&room, None, None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, id);
        assert_eq!(all[0].kind, MessageKind::System);
        assert_eq!(all[0].body_md, "handed off");
    }

    #[test]
    fn concurrent_system_once_calls_write_one_message() {
        use std::sync::{Arc, Barrier};
        let t = tempfile::tempdir().unwrap();
        let c = Arc::new(Chat::open(t.path()));
        let room = c.manager_room();
        let id = message_id_at(9, [4; 10]);
        let gate = Arc::new(Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (c, room, gate, id) = (c.clone(), room.clone(), gate.clone(), id.clone());
                std::thread::spawn(move || {
                    gate.wait();
                    c.system_once(&room, &id, NOW, "once").unwrap()
                })
            })
            .collect();
        let wrote = handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|w| *w)
            .count();
        assert_eq!(wrote, 1);
        assert_eq!(c.history(&room, None, None).unwrap().len(), 1);
    }

    #[test]
    fn system_once_refuses_a_malformed_id() {
        let (_t, c) = chat();
        let room = c.manager_room();
        assert!(c.system_once(&room, "m_short", NOW, "x").is_err());
        assert!(c.history(&room, None, None).unwrap().is_empty());
    }

    #[test]
    fn ingest_with_a_mention_stores_it_and_never_calls_deliver_and_a_plain_ingest_stores_none() {
        let t = tempfile::tempdir().unwrap();
        let chat = Chat::open(t.path());
        let room = chat.session_room("s_abcdefghij");
        let ts = now_ms();
        let incoming = |id: &str| Incoming {
            room: room.clone(),
            id: id.into(),
            ts_ms: ts,
            body_md: "hi".into(),
            reply_to: None,
            attachments: Vec::new(),
            device: None,
            owner_device: false,
            client: "relay".into(),
        };
        let id = chat.mint_id();
        let r = MentionRef {
            id: id.clone(),
            target: chat.session_room("s_target0001"),
            target_title: "t".into(),
            state: tmgr_ipc::chat::MentionState::Queued,
            hop: 1,
            reason: None,
        };
        let out = chat
            .ingest_with(
                incoming(&id),
                Some(r.clone()),
                now_ms(),
                |_| true,
                |_| panic!("a mention is never delivered to its origin"),
            )
            .unwrap();
        assert_eq!(out.message.mention, Some(r.clone()));
        assert!(!out.delivered && !out.duplicate);
        let again = chat
            .ingest_with(
                incoming(&id),
                Some(r),
                now_ms(),
                |_| true,
                |_| panic!("a duplicate never routes"),
            )
            .unwrap();
        assert!(again.duplicate);
        let plain = chat.mint_id();
        let out = chat
            .ingest(
                incoming(&plain),
                now_ms(),
                |_| true,
                |_| Delivery::Delivered,
            )
            .unwrap();
        assert!(out.message.mention.is_none() && out.delivered);
    }

    #[test]
    fn the_manager_chat_port_drops_a_mention_the_caller_set() {
        use crate::manager::ChatPort;
        let t = tempfile::tempdir().unwrap();
        let chat = std::sync::Arc::new(Chat::open(t.path()));
        let mut m = system_message(&chat.manager_room(), chat.mint_id(), now_ms(), "x");
        m.mention = Some(MentionRef {
            id: chat.mint_id(),
            target: chat.manager_room(),
            target_title: "x".into(),
            state: tmgr_ipc::chat::MentionState::Answered,
            hop: 1,
            reason: None,
        });
        assert!(ChatPort::post(&chat, m).unwrap().mention.is_none());
    }
    fn restart_ids(room: &RoomRef, range: std::ops::RangeInclusive<u64>) -> Vec<String> {
        range
            .map(|n| incoming(room.clone(), n, NOW, "x").id)
            .collect()
    }

    fn ingest_busy(c: &Chat, room: &RoomRef, n: u64) -> Result<Ingested, IngestError> {
        c.ingest(
            incoming(room.clone(), n, NOW, &format!("m{n}")),
            NOW,
            no_session,
            |_| Delivery::Busy(None),
        )
    }

    fn drain_all(c: &Chat, now: u64) -> Vec<String> {
        let got = std::cell::RefCell::new(Vec::new());
        c.drain_queue(now, |_, body, _, _, _| {
            got.borrow_mut().push(body.to_string());
            Delivery::Delivered
        });
        got.into_inner()
    }

    fn six_with_the_first_delivered(c: &Chat, room: &RoomRef) {
        c.ingest(
            incoming(room.clone(), 1, NOW, "m1"),
            NOW,
            no_session,
            |_| Delivery::Delivered,
        )
        .unwrap();
        for n in 2..=6 {
            ingest_busy(c, room, n).unwrap();
        }
    }

    #[test]
    fn queued_relay_messages_survive_a_runner_restart_and_are_typed_once_in_order() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        six_with_the_first_delivered(&c, &room);
        assert_eq!(c.queued_ids(&room), restart_ids(&room, 2..=6));
        drop(c);
        let c = Chat::open(t.path());
        assert_eq!(c.queued_ids(&room), restart_ids(&room, 2..=6));
        assert_eq!(drain_all(&c, NOW + 1), ["m2\n\nm3\n\nm4\n\nm5\n\nm6"]);
        assert!(drain_all(&c, NOW + 2).is_empty());
        drop(c);
        let c = Chat::open(t.path());
        assert!(c.queued_ids(&room).is_empty());
    }

    #[test]
    fn a_relay_redelivery_after_a_restart_neither_requeues_nor_retypes() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        six_with_the_first_delivered(&c, &room);
        drop(c);
        let c = Chat::open(t.path());
        for n in 1..=6 {
            let r = c
                .ingest(
                    incoming(room.clone(), n, NOW, &format!("m{n}")),
                    NOW + 1,
                    no_session,
                    |_| -> Delivery { panic!("redelivery must not type") },
                )
                .unwrap();
            assert!(r.duplicate && !r.delivered);
        }
        assert_eq!(c.queued_ids(&room), restart_ids(&room, 2..=6));
    }

    #[test]
    fn a_queued_message_typed_before_a_crash_is_not_typed_again_on_redelivery() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        six_with_the_first_delivered(&c, &room);
        assert_eq!(drain_all(&c, NOW + 1), ["m2\n\nm3\n\nm4\n\nm5\n\nm6"]);
        drop(c);
        let c = Chat::open(t.path());
        for n in 1..=6 {
            let r = c
                .ingest(
                    incoming(room.clone(), n, NOW, &format!("m{n}")),
                    NOW + 2,
                    no_session,
                    |_| -> Delivery { panic!("redelivery must not type") },
                )
                .unwrap();
            assert!(r.duplicate && !r.delivered);
        }
        assert!(c.queued_ids(&room).is_empty());
        assert!(drain_all(&c, NOW + 3).is_empty());
    }

    #[test]
    fn a_batch_typed_before_a_restart_is_neither_retyped_nor_requeued_on_redelivery() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        for n in 1..=5 {
            ingest_busy(&c, &room, n).unwrap();
        }
        let calls = std::cell::RefCell::new(0);
        c.drain_queue(NOW + 1, |_, _, _, _, _| {
            *calls.borrow_mut() += 1;
            Delivery::Typed("typed".into())
        });
        assert_eq!(*calls.borrow(), 1);
        drop(c);
        let c = Chat::open(t.path());
        assert!(c.queued_ids(&room).is_empty());
        for n in 1..=5 {
            let r = c
                .ingest(
                    incoming(room.clone(), n, NOW, &format!("m{n}")),
                    NOW + 2,
                    no_session,
                    |_| -> Delivery { panic!("redelivery must not type") },
                )
                .unwrap();
            assert!(r.duplicate && !r.delivered);
        }
        assert!(c.queued_ids(&room).is_empty());
        assert!(drain_all(&c, NOW + 3).is_empty());
    }

    #[test]
    fn a_message_stored_but_never_queued_before_a_crash_is_queued_once_on_redelivery() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        ingest_busy(&c, &room, 1).unwrap();
        drop(c);
        fs::remove_file(t.path().join("chat").join("queue.json")).unwrap();
        let c = Chat::open(t.path());
        assert!(c.queued_ids(&room).is_empty());
        for _ in 0..2 {
            let r = ingest_busy(&c, &room, 1).unwrap();
            assert!(!r.delivered);
        }
        assert_eq!(c.queued_ids(&room), restart_ids(&room, 1..=1));
        assert_eq!(drain_all(&c, NOW + 1), ["m1"]);
    }

    #[test]
    fn a_stale_stored_message_is_not_requeued_on_redelivery() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        ingest_busy(&c, &room, 1).unwrap();
        drop(c);
        fs::remove_file(t.path().join("chat").join("queue.json")).unwrap();
        let c = Chat::open(t.path());
        let r = c
            .ingest(
                incoming(room.clone(), 1, NOW, "m1"),
                NOW + FRESH_PAST_MS + 1,
                no_session,
                |_| Delivery::Busy(None),
            )
            .unwrap();
        assert!(r.duplicate);
        assert!(c.queued_ids(&room).is_empty());
    }

    #[test]
    fn mention_routed_queue_entries_are_not_restored_as_plain_input() {
        use mention::{Spec, Via, QUEUE_TTL_MS};
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        let id = c.mint_id();
        c.mention_open(Spec {
            id: id.clone(),
            origin: room.clone(),
            origin_session: None,
            target: room.clone(),
            title: "t".into(),
            hop: 1,
            question: "q".into(),
            via: Via::Local {
                client: "desktop".into(),
            },
            confirmed_risky: false,
        });
        c.submit_with(
            &room,
            &id,
            "q",
            "desktop",
            None,
            false,
            NOW,
            QUEUE_TTL_MS,
            |_| Delivery::Busy(None),
            |_, _| {},
        );
        ingest_busy(&c, &room, 1).unwrap();
        assert_eq!(c.queued_ids(&room).len(), 2);
        drop(c);
        let c = Chat::open(t.path());
        assert_eq!(c.queued_ids(&room), restart_ids(&room, 1..=1));
    }

    #[test]
    fn a_restored_owner_device_message_waits_for_the_owner_list_then_keeps_its_flag() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        let mut m = incoming(room.clone(), 1, NOW, "m1");
        m.owner_device = true;
        c.ingest(m, NOW, no_session, |_| Delivery::Busy(None))
            .unwrap();
        drop(c);
        let c = Chat::open(t.path());
        let seen = std::cell::RefCell::new(Vec::new());
        let drain = |now: u64| {
            c.drain_queue(now, |_, _, _, _, owner| {
                seen.borrow_mut().push(owner);
                Delivery::Delivered
            });
        };
        drain(NOW + 1);
        assert!(seen.borrow().is_empty());
        assert_eq!(c.queued_ids(&room).len(), 1);
        c.set_relay_owners(Some(Arc::new(|| vec!["d_phone1".to_owned()])));
        drain(NOW + 2);
        assert_eq!(*seen.borrow(), [true]);
        assert!(c.queued_ids(&room).is_empty());
    }

    #[test]
    fn the_queue_file_is_private() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        ingest_busy(&c, &c.manager_room(), 1).unwrap();
        let mode = |p: std::path::PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(t.path().join("chat")), 0o700);
        assert_eq!(mode(t.path().join("chat").join("queue.json")), 0o600);
    }

    #[test]
    fn a_queue_that_cannot_be_saved_fails_the_ingest_so_the_relay_retries() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let room = c.manager_room();
        let path = t.path().join("chat").join("queue.json");
        fs::create_dir(&path).unwrap();
        let err = ingest_busy(&c, &room, 1).unwrap_err();
        assert!(matches!(err, IngestError::Storage(_)), "{err:?}");
        assert!(c.queued_ids(&room).is_empty());
        fs::remove_dir(&path).unwrap();
        let r = ingest_busy(&c, &room, 1).unwrap();
        assert!(!r.delivered);
        assert_eq!(c.queued_ids(&room), restart_ids(&room, 1..=1));
    }

    #[test]
    fn rooms_reports_manager_running_state() {
        let t = tempfile::tempdir().unwrap();
        let c = Chat::open(t.path());
        let rooms = c.rooms(&[], None);
        assert_eq!(rooms[0].room.kind, tmgr_ipc::chat::RoomKind::Manager);
        assert_eq!(rooms[0].manager_running, Some(false));

        let mut mgr = session_info("s_aaaaaaaaaa");
        mgr.manager = true;
        let sess = session_info("s_bbbbbbbbbb");
        let rooms = c.rooms(&[mgr.clone(), sess.clone()], None);
        assert_eq!(rooms[0].manager_running, Some(true));
        assert_eq!(rooms[1].manager_running, None);

        mgr.state.kind = StateKind::Exited;
        let rooms = c.rooms(&[mgr, sess], None);
        assert_eq!(rooms[0].manager_running, Some(false));
    }
}
