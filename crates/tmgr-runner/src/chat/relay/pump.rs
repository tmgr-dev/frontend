use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;
use tmgr_chat_relay::api::Request;
use tmgr_chat_relay::engine::blob::BlobPart;
use tmgr_chat_relay::engine::{
    retry_after_secs, ArtifactReqSink, ChatSink, EngineConfig, FolderReqSink, FsReqSink, KeyStore,
    PermitOkSink, PollSink, PtyReqSink, RelayEngine, RoomScope, SessionCtrlReqSink, Slot,
    SpawnKeySink, SpawnOkSink, SwitchOkSink, Transport,
};
use tmgr_ipc::chat::{
    AuthorKind, ChatMessage, ChatPush, MessageKind, RoomInfo, RoomKind, RoomRef, SecretCap,
};

use crate::mgr_rpc::relay::{RpcInbox, RpcSend};

use super::activity::{run_activity, Clock, Leases};
use super::rooms_sync::{host_label, OwnerSink, RoomsSync, Snapshot};
use super::store::RelayDir;
use crate::chat::blobs::BlobStore;
use crate::chat::{ActivityRx, Incoming, IngestError, Ingested, Receipt, ReceiptFn, SecretSendFn};

const LABEL: &str = "Runner";
const CADENCE: Duration = Duration::from_secs(5);
const CADENCE_LIVE: Duration = Duration::from_secs(1);
const CADENCE_PTY: Duration = Duration::from_millis(200);
const CADENCE_WS_SYNC: Duration = Duration::from_secs(30);
const LIVE_GRACE: Duration = Duration::from_secs(120);
const BACKOFF_START: Duration = Duration::from_secs(5);
const BACKOFF_CAP: Duration = Duration::from_secs(300);
const POLL_BACKOFF_CAP: Duration = Duration::from_secs(30);
const WAIT_SETUP: Duration = Duration::from_secs(5);
const WAIT_BROKEN: Duration = Duration::from_secs(60);
const OUT_QUEUE: usize = 1024;
const SEND_ATTEMPTS: u32 = 5;
const RECV_TICK: Duration = Duration::from_secs(1);
const ROOMS_EVERY: Duration = Duration::from_secs(5);
const ROOMS_MIN_WAKE_GAP: Duration = Duration::from_millis(500);
const SLEEP_TICK: Duration = Duration::from_millis(250);

/// Persistent dirty-flag wake signal for `run_rooms_sync` with a minimum gap
/// so bursts of mutations coalesce without losing the trailing update.
pub struct RoomsWake {
    state: Mutex<(bool, Option<Instant>)>,
    cv: Condvar,
}

impl RoomsWake {
    pub fn new() -> Self {
        Self {
            state: Mutex::new((false, None)),
            cv: Condvar::new(),
        }
    }

    pub fn notify(&self) {
        let mut g = self.state.lock().unwrap_or_else(|p| p.into_inner());
        g.0 = true;
        self.cv.notify_all();
    }

    pub fn mark_tick(&self) {
        let mut g = self.state.lock().unwrap_or_else(|p| p.into_inner());
        g.0 = false;
        g.1 = Some(Instant::now());
    }

    pub fn wait_next(&self, max_wait: Duration, stop: &dyn Fn() -> bool) {
        let deadline = Instant::now() + max_wait;
        let mut g = self.state.lock().unwrap_or_else(|p| p.into_inner());
        while !stop() {
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            if g.0 {
                let earliest = g.1.map(|t| t + ROOMS_MIN_WAKE_GAP).unwrap_or(now);
                if now >= earliest {
                    return;
                }
                let wait = earliest.saturating_duration_since(now).min(SLEEP_TICK);
                let (next, _) = self
                    .cv
                    .wait_timeout(g, wait)
                    .unwrap_or_else(|p| p.into_inner());
                g = next;
                continue;
            }
            let wait = deadline.saturating_duration_since(now).min(SLEEP_TICK);
            let (next, _) = self
                .cv
                .wait_timeout(g, wait)
                .unwrap_or_else(|p| p.into_inner());
            g = next;
        }
    }
}

impl Default for RoomsWake {
    fn default() -> Self {
        Self::new()
    }
}
const RECIPIENT_FULL: &str = "the recipient's relay queue is full";
const PERMANENT: [&str; 3] = [
    "there are no other trusted devices",
    "this device is not a trusted member",
    "the target is not a trusted owner device",
];

pub type IngestFn =
    Box<dyn Fn(Incoming, Option<RoomRef>) -> Result<Ingested, IngestError> + Send + Sync>;
pub type TransportFactory = Arc<dyn Fn(&str) -> Result<Box<dyn Transport>, String> + Send + Sync>;

pub trait Relay: Send + Sync {
    fn poll(&self) -> Result<(), String>;
    fn send(&self, msg: &ChatMessage) -> Result<(), String>;
    fn send_receipt(&self, receipt: &Receipt) -> Result<(), String>;
}

pub enum Out {
    Chat(Box<ChatMessage>),
    Receipt(Receipt),
}

impl From<ChatMessage> for Out {
    fn from(m: ChatMessage) -> Self {
        Out::Chat(Box::new(m))
    }
}

pub fn receipt_queue(queue: SyncSender<Out>) -> ReceiptFn {
    Arc::new(move |r| match queue.try_send(Out::Receipt(r)) {
        Ok(()) => true,
        Err(TrySendError::Full(_)) => {
            crate::daemon::log("chat relay: outbound queue full, receipt not sent");
            false
        }
        Err(TrySendError::Disconnected(_)) => false,
    })
}

impl<T: Transport, K: KeyStore, S: ChatSink> Relay for RelayEngine<T, K, S> {
    fn poll(&self) -> Result<(), String> {
        self.poll_once().map(|_| ())
    }

    fn send(&self, msg: &ChatMessage) -> Result<(), String> {
        self.send_chat(msg, wants_push(msg))
    }

    fn send_receipt(&self, r: &Receipt) -> Result<(), String> {
        RelayEngine::send_receipt(self, &r.device, &r.id, r.state, r.reason.as_deref())
    }
}

fn wants_push(msg: &ChatMessage) -> bool {
    matches!(msg.author.kind, AuthorKind::Manager | AuthorKind::Session)
        && msg.kind == MessageKind::Decision
}

pub type GiveUpFn = Box<dyn Fn(&str, &str, &str) + Send + Sync>;
pub type SharedGiveUpFn = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

pub struct RelaySink {
    machine: String,
    ingest: IngestFn,
    give_up: Option<GiveUpFn>,
    blobs: Option<Arc<BlobStore>>,
}

impl RelaySink {
    pub fn new(machine: String, ingest: IngestFn) -> Self {
        Self {
            machine,
            ingest,
            give_up: None,
            blobs: None,
        }
    }

    pub fn with_blobs(mut self, blobs: Arc<BlobStore>) -> Self {
        self.blobs = Some(blobs);
        self
    }

    pub fn with_give_up(mut self, give_up: GiveUpFn) -> Self {
        self.give_up = Some(give_up);
        self
    }
}

impl ChatSink for RelaySink {
    fn accepts_owner_input(&self, from_kind: Option<&str>) -> bool {
        matches!(from_kind, Some("desktop" | "mobile" | "terminal"))
    }

    fn deliver(
        &self,
        from_device: &str,
        from_kind: Option<&str>,
        msg: ChatMessage,
    ) -> Result<(), String> {
        if msg.author.kind != AuthorKind::Owner {
            self.dropped("not owner input for this machine");
            return Ok(());
        }
        if msg.room.machine != self.machine {
            if !self.machine.is_empty() {
                self.dropped_foreign_owner_chat(from_device, from_kind, &msg.id, &msg.room);
            } else {
                self.dropped("not owner input for this machine");
            }
            return Ok(());
        }
        if !self.accepts_owner_input(from_kind) {
            self.dropped("sender is not a pinned desktop, phone or terminal");
            if let Some(give_up) = &self.give_up {
                give_up(from_device, &msg.id, crate::chat::REJECT_REVOKE_PENDING);
            }
            return Ok(());
        }
        let id = msg.id.clone();
        let desktop = matches!(from_kind, Some("desktop" | "terminal"));
        let target = msg.mention.map(|m| m.target);
        let incoming = Incoming {
            room: msg.room,
            id: msg.id,
            ts_ms: msg.ts_ms,
            body_md: msg.body_md,
            reply_to: msg.reply_to,
            attachments: msg.attachments,
            device: Some(from_device.to_owned()),
            owner_device: true,
            client: if desktop {
                crate::chat::RELAY_CLIENT
            } else {
                crate::chat::RELAY_MOBILE_CLIENT
            }
            .into(),
        };
        match (self.ingest)(incoming, target) {
            Ok(_) => Ok(()),
            Err(IngestError::NotFound(e)) => {
                crate::daemon::log(&format!("chat relay: message not stored: {e}"));
                if let (true, Some(give_up)) = (desktop, &self.give_up) {
                    give_up(from_device, &id, crate::chat::REJECT_NO_SESSION);
                }
                Ok(())
            }
            Err(IngestError::Conflict(e)) => {
                crate::daemon::log(&format!("chat relay: message not stored: {e}"));
                if let (true, Some(give_up)) = (desktop, &self.give_up) {
                    give_up(from_device, &id, &e);
                }
                Ok(())
            }
            Err(IngestError::Storage(_)) => Err(STORE_FAILED.into()),
            Err(IngestError::Invalid(_)) => {
                crate::daemon::log("chat relay: message dropped (invalid)");
                if let (true, Some(give_up)) = (desktop, &self.give_up) {
                    give_up(from_device, &id, crate::chat::REJECT_INVALID);
                }
                Ok(())
            }
        }
    }

    fn deliver_blob(&self, from_device: &str, part: BlobPart) -> Result<(), String> {
        let Some(blobs) = &self.blobs else {
            self.dropped("files are not supported here");
            return Ok(());
        };
        blobs.deliver_relay(from_device, &part)
    }

    fn dropped(&self, reason: &'static str) {
        crate::daemon::log(&format!("chat relay: dropped a message ({reason})"));
    }

    fn dropped_foreign_owner_chat(
        &self,
        from_device: &str,
        from_kind: Option<&str>,
        msg_id: &str,
        room: &RoomRef,
    ) {
        let room_label = match (room.kind, room.session.as_deref()) {
            (RoomKind::Session, Some(s)) => format!("session:{s}"),
            (RoomKind::Session, None) => "session".to_owned(),
            (RoomKind::Manager, _) => "manager".to_owned(),
        };
        crate::daemon::log(&format!(
            "chat relay: dropped owner message id={msg_id} room={room_label} target_machine={} local_machine={}",
            room.machine, self.machine
        ));
        if !self.machine.is_empty() && matches!(from_kind, Some("desktop" | "terminal")) {
            if let Some(give_up) = &self.give_up {
                give_up(from_device, msg_id, crate::chat::REJECT_WRONG_MACHINE);
            }
        }
    }

    fn skipped_full(&self, device_id: &str, kind: &str) {
        let short: String = device_id.chars().take(8).collect();
        crate::daemon::log(&format!(
            "chat relay: skipped {kind} {short}: its relay queue is full"
        ));
    }
}

struct DynTransport(Box<dyn Transport>);

impl Transport for DynTransport {
    fn call(&self, req: &Request, device_token: Option<&str>) -> Result<String, String> {
        self.0.call(req, device_token)
    }

    fn ensure_push(&self, device_token: &str) {
        self.0.ensure_push(device_token);
    }

    fn push_connected(&self) -> bool {
        self.0.push_connected()
    }

    fn take_pushed_inbox(&self) -> Option<tmgr_chat_relay::api::Inbox> {
        self.0.take_pushed_inbox()
    }

    fn take_needs_drain(&self) -> bool {
        self.0.take_needs_drain()
    }

    fn wait_push(&self, timeout: Duration, stop: &dyn Fn() -> bool) -> Option<bool> {
        self.0.wait_push(timeout, stop)
    }

    fn supports_ephemeral(&self) -> bool {
        self.0.supports_ephemeral()
    }

    fn try_send_ephemeral(&self, to: &str, body: &str) -> bool {
        self.0.try_send_ephemeral(to, body)
    }

    fn take_ephemeral(&self) -> Option<tmgr_chat_relay::api::EphemeralFrame> {
        self.0.take_ephemeral()
    }
}

fn retry_hint(e: &str) -> Option<u64> {
    retry_after_secs(e).or_else(|| serde_json::from_str::<Value>(e).ok()?["retry_after"].as_u64())
}

fn wait_for(backoff: Duration, err: &str) -> Duration {
    let hinted = Duration::from_secs(retry_hint(err).unwrap_or(0).min(BACKOFF_CAP.as_secs()));
    backoff.max(hinted)
}

fn error_class(e: &str) -> &'static str {
    if retry_hint(e).is_some() {
        "rate limited"
    } else if e.contains("401") || e.contains("unauthorized") {
        "unauthorized"
    } else {
        "failed"
    }
}

const STORE_FAILED: &str = "the message store failed";

fn failure_cause(e: &str) -> String {
    if e == STORE_FAILED {
        return e.into();
    }
    if e.starts_with("relay unreachable") {
        return e.chars().take(80).collect();
    }
    match serde_json::from_str::<Value>(e)
        .ok()
        .and_then(|v| v["http_status"].as_u64())
    {
        Some(status) => format!("HTTP {status}"),
        None => "other error".into(),
    }
}

#[derive(Default)]
pub(super) struct FailureLog {
    last: Option<String>,
    count: usize,
}

impl FailureLog {
    pub(super) fn note(&mut self, e: &str) -> Option<String> {
        self.count += 1;
        let line = match error_class(e) {
            "rate limited" => "rate limited".to_owned(),
            class => format!("{class}: {}", failure_cause(e)),
        };
        (self.last.as_ref() != Some(&line)).then(|| {
            self.last = Some(line.clone());
            line
        })
    }

    pub(super) fn recovered(&mut self) -> Option<usize> {
        self.last = None;
        Some(std::mem::take(&mut self.count)).filter(|n| *n > 0)
    }
}

pub(super) fn cadence(live: bool, idle_for: Duration) -> Duration {
    if live || idle_for < LIVE_GRACE {
        CADENCE_LIVE
    } else {
        CADENCE
    }
}

pub(super) struct Pace {
    last_live: Instant,
}

impl Pace {
    pub(super) fn new(now: Instant) -> Self {
        Self { last_live: now }
    }

    pub(super) fn next(&mut self, live: bool, now: Instant) -> Duration {
        if live {
            self.last_live = now;
        }
        cadence(live, now.saturating_duration_since(self.last_live))
    }
}

pub fn run_poll(
    relay: &dyn Relay,
    stop: &dyn Fn() -> bool,
    live: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) {
    let mut backoff = BACKOFF_START;
    let mut failures = FailureLog::default();
    let mut pace = Pace::new(Instant::now());
    while !stop() {
        match relay.poll() {
            Ok(()) => {
                backoff = BACKOFF_START;
                if let Some(n) = failures.recovered() {
                    crate::daemon::log(&format!("chat relay: poll recovered after {n} failures"));
                }
                sleep(pace.next(live(), Instant::now()));
            }
            Err(e) => {
                if let Some(line) = failures.note(&e) {
                    crate::daemon::log(&format!("chat relay: poll failed ({line})"));
                }
                sleep(wait_for(backoff, &e));
                backoff = (backoff * 2).min(POLL_BACKOFF_CAP);
            }
        }
    }
}

pub fn forward<T: From<ChatMessage>>(
    subscribe: &dyn Fn() -> Receiver<ChatPush>,
    queue: &SyncSender<T>,
    stop: &dyn Fn() -> bool,
) {
    let mut rx = subscribe();
    while !stop() {
        match rx.recv_timeout(RECV_TICK) {
            Ok(push)
                if push.message.author.device.is_some()
                    || push.message.author.kind == AuthorKind::Owner
                    || push.message.secret_drop.is_some() => {}
            Ok(push) => match queue.try_send(push.message.into()) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    crate::daemon::log("chat relay: outbound queue full, message not sent");
                }
                Err(TrySendError::Disconnected(_)) => return,
            },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                crate::daemon::log("chat relay: chat subscription closed, resubscribing");
                rx = subscribe();
            }
        }
    }
}

fn retry_send(
    what: &str,
    mut attempt_send: impl FnMut() -> Result<(), String>,
    stop: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) {
    let mut backoff = BACKOFF_START;
    for attempt in 1..=SEND_ATTEMPTS {
        let Err(e) = attempt_send() else { return };
        if e == RECIPIENT_FULL
            || e == tmgr_chat_relay::engine::RECIPIENT_UNKNOWN_MSG
            || PERMANENT.iter().any(|p| e.starts_with(p))
        {
            crate::daemon::log(&format!("chat relay: {what} dropped: {e}"));
            return;
        }
        if attempt == SEND_ATTEMPTS || stop() {
            crate::daemon::log(&format!(
                "chat relay: {what} dropped after {attempt} tries: {e}"
            ));
            return;
        }
        sleep(match retry_hint(&e) {
            Some(secs) => Duration::from_secs(secs.clamp(1, BACKOFF_CAP.as_secs())),
            None => backoff,
        });
        backoff = (backoff * 2).min(BACKOFF_CAP);
    }
}

fn send_one(
    relay: &dyn Relay,
    msg: &ChatMessage,
    stop: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) {
    retry_send("message", || relay.send(msg), stop, sleep);
}

fn send_receipt_one(
    relay: &dyn Relay,
    receipt: &Receipt,
    stop: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) {
    retry_send("receipt", || relay.send_receipt(receipt), stop, sleep);
}

pub fn run_send(
    relay: &dyn Relay,
    queue: &Receiver<Out>,
    stop: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) {
    while !stop() {
        match queue.recv_timeout(RECV_TICK) {
            Ok(Out::Chat(msg)) => send_one(relay, &msg, stop, sleep),
            Ok(Out::Receipt(r)) => send_receipt_one(relay, &r, stop, sleep),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

pub type HistoryFn = Arc<dyn Fn(&RoomRef, u32) -> Vec<ChatMessage> + Send + Sync>;
pub type OnDevice = Arc<dyn Fn(Option<(String, String)>) + Send + Sync>;

pub struct Setup {
    pub dir: PathBuf,
    pub machine: String,
    pub transport: TransportFactory,
    pub ingest:
        Arc<dyn Fn(Incoming, Option<RoomRef>) -> Result<Ingested, IngestError> + Send + Sync>,
    pub give_up: SharedGiveUpFn,
    pub blobs: Option<Arc<BlobStore>>,
    pub subscribe: Arc<dyn Fn() -> Receiver<ChatPush> + Send + Sync>,
    pub subscribe_activity: Arc<dyn Fn() -> ActivityRx + Send + Sync>,
    pub stop: Arc<dyn Fn() -> bool + Send + Sync>,
    pub rpc: Arc<RpcInbox>,
    pub spawnkey: Arc<dyn SpawnKeySink>,
    pub spawnok: Option<Arc<dyn SpawnOkSink>>,
    pub permitok: Option<Arc<dyn PermitOkSink>>,
    pub switchok: Option<Arc<dyn SwitchOkSink>>,
    pub poll: Option<Arc<dyn PollSink>>,
    pub artifact_req: Option<Arc<dyn ArtifactReqSink>>,
    pub session_ctrl_req: Option<Arc<dyn SessionCtrlReqSink>>,
    pub folder_req: Option<Arc<dyn FolderReqSink>>,
    pub fs_req: Option<Arc<dyn FsReqSink>>,
    pub pty_req: Option<Arc<dyn PtyReqSink>>,
    pub pty_active: Option<Arc<AtomicBool>>,
    pub serve_rpc: Arc<dyn Fn(RpcSend) -> Option<JoinHandle<()>> + Send + Sync>,
    pub on_device: OnDevice,
    pub on_owners: Arc<dyn Fn(crate::chat::OwnersFn) + Send + Sync>,
    pub on_receipts: Arc<dyn Fn(Option<ReceiptFn>) + Send + Sync>,
    pub on_secret: Arc<dyn Fn(Option<SecretSendFn>) + Send + Sync>,
    pub on_switch_result: Arc<dyn Fn(Option<crate::chat::SwitchResultFn>) + Send + Sync>,
    pub on_artifact_res: Arc<dyn Fn(Option<crate::chat::ArtifactResFn>) + Send + Sync>,
    pub on_session_ctrl_res: Arc<dyn Fn(Option<crate::chat::SessionCtrlResFn>) + Send + Sync>,
    pub on_folder_res: Arc<dyn Fn(Option<crate::chat::FolderResFn>) + Send + Sync>,
    pub on_fs_res: Arc<dyn Fn(Option<crate::chat::FsResFn>) + Send + Sync>,
    pub on_pty_res: Arc<dyn Fn(Option<crate::chat::PtyResFn>) + Send + Sync>,
    pub on_pty_direct: Arc<
        dyn Fn(Option<crate::chat::PtyDirectSealFn>, Option<crate::chat::PtyDirectRecvFn>)
            + Send
            + Sync,
    >,
    pub rooms: Arc<dyn Fn() -> Vec<RoomInfo> + Send + Sync>,
    pub rooms_wake: Arc<RoomsWake>,
    pub switch_capabilities: SwitchCapabilitiesFn,
    pub history: HistoryFn,
    pub live: Arc<dyn Fn() -> bool + Send + Sync>,
}

type Engine = RelayEngine<DynTransport, RelayDir, RelaySink>;
pub type SwitchCapabilities = (BTreeMap<String, Vec<String>>, BTreeSet<String>);
pub type SwitchCapabilitiesFn = Arc<dyn Fn() -> SwitchCapabilities + Send + Sync>;

fn build(setup: &Setup, leases: &Arc<Leases>) -> Result<Option<Engine>, String> {
    let dir = RelayDir::open(&setup.dir)?;
    let Some(cfg) = dir.load_config()? else {
        return Ok(None);
    };
    if dir.load(Slot::Identity)?.is_none() {
        return Ok(None);
    }
    let transport = (setup.transport)(&cfg.server)?;
    let ingest = setup.ingest.clone();
    let give_up = setup.give_up.clone();
    let mut sink = RelaySink::new(setup.machine.clone(), Box::new(move |i, t| ingest(i, t)))
        .with_give_up(Box::new(move |device, id, reason| {
            give_up(device, id, reason)
        }));
    if let Some(blobs) = &setup.blobs {
        sink = sink.with_blobs(blobs.clone());
    }
    let engine_cfg = EngineConfig {
        user_id: cfg.user_id,
        label: LABEL.to_owned(),
        local_machine: setup.machine.clone(),
    };
    RelayEngine::new(DynTransport(transport), dir, sink, engine_cfg).map(|e| {
        let e = e
            .with_kind("runner")
            .with_room_scope(RoomScope::Local)
            .with_rpc_sink(setup.rpc.clone())
            .with_spawnkey_sink(setup.spawnkey.clone())
            .with_activity_sub_sink(leases.clone());
        let e = match &setup.spawnok {
            Some(sink) => e.with_spawnok_sink(sink.clone()),
            None => e,
        };
        let e = match &setup.permitok {
            Some(sink) => e.with_permitok_sink(sink.clone()),
            None => e,
        };
        let e = match &setup.switchok {
            Some(sink) => e.with_switchok_sink(sink.clone()),
            None => e,
        };
        let e = match &setup.poll {
            Some(sink) => e.with_poll_sink(sink.clone()),
            None => e,
        };
        let e = match &setup.artifact_req {
            Some(sink) => e.with_artifact_req_sink(sink.clone()),
            None => e,
        };
        let e = match &setup.session_ctrl_req {
            Some(sink) => e.with_session_ctrl_req_sink(sink.clone()),
            None => e,
        };
        let e = match &setup.folder_req {
            Some(sink) => e.with_folder_req_sink(sink.clone()),
            None => e,
        };
        let e = match &setup.fs_req {
            Some(sink) => e.with_fs_req_sink(sink.clone()),
            None => e,
        };
        Some(match &setup.pty_req {
            Some(sink) => e.with_pty_req_sink(sink.clone()),
            None => e,
        })
    })
}

fn sleeper(stop: Arc<dyn Fn() -> bool + Send + Sync>) -> impl Fn(Duration) {
    move |d| {
        let mut left = d;
        while !left.is_zero() && !stop() {
            let step = left.min(SLEEP_TICK);
            thread::sleep(step);
            left -= step;
        }
    }
}

fn run(setup: Setup) {
    let stop = setup.stop.clone();
    let sleep = sleeper(stop.clone());
    let mut warned = false;
    let started = Instant::now();
    let clock: Clock = Arc::new(move || started.elapsed().as_millis() as u64);
    let leases = Arc::new(Leases::new(clock.clone()));
    while !stop() {
        match build(&setup, &leases) {
            Ok(Some(engine)) => return serve(Arc::new(engine), &setup, &leases, clock),
            Ok(None) => sleep(WAIT_SETUP),
            Err(e) => {
                if !warned {
                    crate::daemon::log(&format!("chat relay unavailable: {e}"));
                    warned = true;
                }
                sleep(WAIT_BROKEN);
            }
        }
    }
}

fn serve(engine: Arc<Engine>, setup: &Setup, leases: &Arc<Leases>, clock: Clock) {
    (setup.on_switch_result)(Some({
        let weak = Arc::downgrade(&engine);
        Arc::new(move |device, fp, payload| {
            weak.upgrade()
                .ok_or_else(|| "chat relay is unavailable".to_owned())?
                .send_switch_result(device, fp, payload)
        })
    }));
    (setup.on_artifact_res)(Some({
        let weak = Arc::downgrade(&engine);
        Arc::new(move |device, fp, payload| {
            weak.upgrade()
                .ok_or_else(|| "chat relay is unavailable".to_owned())?
                .send_artifact_res(device, fp, payload)
        })
    }));
    (setup.on_session_ctrl_res)(Some({
        let weak = Arc::downgrade(&engine);
        Arc::new(move |device, fp, payload| {
            weak.upgrade()
                .ok_or_else(|| "chat relay is unavailable".to_owned())?
                .send_session_ctrl_res(device, fp, payload)
        })
    }));
    (setup.on_folder_res)(Some({
        let weak = Arc::downgrade(&engine);
        Arc::new(move |device, fp, payload| {
            weak.upgrade()
                .ok_or_else(|| "chat relay is unavailable".to_owned())?
                .send_folder_res(device, fp, payload)
        })
    }));
    (setup.on_fs_res)(Some({
        let weak = Arc::downgrade(&engine);
        Arc::new(move |device, fp, payload| {
            weak.upgrade()
                .ok_or_else(|| "chat relay is unavailable".to_owned())?
                .send_fs_res(device, fp, payload)
        })
    }));
    (setup.on_pty_res)(Some({
        let weak = Arc::downgrade(&engine);
        Arc::new(move |device, fp, payload| {
            weak.upgrade()
                .ok_or_else(|| "chat relay is unavailable".to_owned())?
                .send_pty_res(device, fp, payload)
        })
    }));
    (setup.on_pty_direct)(
        Some({
            let weak = Arc::downgrade(&engine);
            Arc::new(move |device, fp, payload| {
                weak.upgrade()
                    .ok_or_else(|| "chat relay is unavailable".to_owned())?
                    .seal_pty_res_direct(device, fp, payload)
            })
        }),
        Some({
            let weak = Arc::downgrade(&engine);
            Arc::new(move |from_device, expected_fp, expected_stream_id, body| {
                weak.upgrade()
                    .ok_or_else(|| "chat relay is unavailable".to_owned())?
                    .receive_direct_ephemeral(from_device, expected_fp, expected_stream_id, body)
            })
        }),
    );
    let weak_secret = Arc::downgrade(&engine);
    (setup.on_secret)(Some(Arc::new(
        move |card: &ChatMessage, cap: &SecretCap| {
            let engine = weak_secret
                .upgrade()
                .ok_or_else(|| "chat relay is unavailable".to_string())?;
            let recipients = engine.send_secret_cap(cap)?;
            engine.send_secret_card(card, &recipients)?;
            Ok(recipients.len())
        },
    )));
    let (tx, rx) = mpsc::sync_channel::<Out>(OUT_QUEUE);
    (setup.on_receipts)(Some(receipt_queue(tx.clone())));
    let (stop, subscribe) = (setup.stop.clone(), setup.subscribe.clone());
    let forwarder = thread::Builder::new()
        .name("chat-relay-forward".into())
        .spawn({
            let stop = stop.clone();
            move || forward(&*subscribe, &tx, &*stop)
        });
    let sender = thread::Builder::new()
        .name("chat-relay-send".into())
        .spawn({
            let (engine, stop) = (engine.clone(), stop.clone());
            move || {
                let sleep = sleeper(stop.clone());
                run_send(&*engine, &rx, &*stop, &sleep)
            }
        });
    let rpc_send: RpcSend = {
        let engine = engine.clone();
        Arc::new(move |device, kind, id, payload| engine.send_rpc(device, kind, id, payload))
    };
    let rooms_sync = thread::Builder::new()
        .name("chat-relay-rooms".into())
        .spawn({
            let (engine, stop, leases) = (engine.clone(), stop.clone(), leases.clone());
            let (dir, machine) = (setup.dir.clone(), setup.machine.clone());
            let (rooms, history) = (setup.rooms.clone(), setup.history.clone());
            let switch_capabilities = setup.switch_capabilities.clone();
            let rooms_wake = setup.rooms_wake.clone();
            let rooms_wake_mark = setup.rooms_wake.clone();
            move || {
                let stop_for_sleep = stop.clone();
                let sleep = move |d| rooms_wake.wait_next(d, &*stop_for_sleep);
                let mark = move || rooms_wake_mark.mark_tick();
                let resync = || leases.take_rooms_resync();
                run_rooms_sync_with_mark(
                    &*engine,
                    &dir,
                    &machine,
                    &*rooms,
                    &*switch_capabilities,
                    &*history,
                    &resync,
                    &mark,
                    &*stop,
                    &sleep,
                )
            }
        });
    let activity = thread::Builder::new()
        .name("chat-relay-activity".into())
        .spawn({
            let (engine, stop, leases) = (engine.clone(), stop.clone(), leases.clone());
            let (machine, rx) = (setup.machine.clone(), (setup.subscribe_activity)());
            move || {
                let sleep = sleeper(stop.clone());
                run_activity(&machine, &rx, &leases, &*clock, &*engine, &*stop, &sleep)
            }
        });
    (setup.on_device)(engine.own_device());
    let weak = Arc::downgrade(&engine);
    (setup.on_owners)(Arc::new(move || {
        weak.upgrade()
            .map(|e| e.owner_devices())
            .unwrap_or_default()
    }));
    let rpc_server = (setup.serve_rpc)(rpc_send);
    crate::daemon::log("chat relay: pump started");
    let poll_stop = stop.clone();
    let pty_active = setup.pty_active.clone();
    let poll_engine = engine.clone();
    let poll_sleep = move |d: Duration| {
        let fast = pty_active
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed));
        let mut left = if fast { d.min(CADENCE_PTY) } else { d };
        if poll_engine.push_connected()
            && poll_engine
                .wait_push(left.min(CADENCE_WS_SYNC), &*poll_stop)
                .is_some()
        {
            return;
        }
        while !left.is_zero() && !poll_stop() {
            if poll_engine.push_connected() {
                return;
            }
            if pty_active
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Relaxed))
            {
                left = left.min(CADENCE_PTY);
            }
            let step = left.min(SLEEP_TICK);
            match poll_engine.wait_push(step, &*poll_stop) {
                Some(true) => return,
                Some(false) => {}
                None => thread::sleep(step),
            }
            left = left.saturating_sub(step);
        }
    };
    run_poll(&*engine, &*stop, &*setup.live, &poll_sleep);
    (setup.on_switch_result)(None);
    (setup.on_artifact_res)(None);
    (setup.on_session_ctrl_res)(None);
    (setup.on_folder_res)(None);
    (setup.on_fs_res)(None);
    (setup.on_pty_res)(None);
    (setup.on_pty_direct)(None, None);
    for h in [
        forwarder.ok(),
        sender.ok(),
        rooms_sync.ok(),
        activity.ok(),
        rpc_server,
    ]
    .into_iter()
    .flatten()
    {
        let _ = h.join();
    }
    (setup.on_device)(None);
    (setup.on_receipts)(None);
    (setup.on_secret)(None);
}

#[allow(clippy::too_many_arguments)]
pub fn run_rooms_sync(
    sink: &dyn OwnerSink,
    dir: &std::path::Path,
    machine: &str,
    rooms: &dyn Fn() -> Vec<RoomInfo>,
    switch_capabilities: &dyn Fn() -> SwitchCapabilities,
    history: &dyn Fn(&RoomRef, u32) -> Vec<ChatMessage>,
    resync: &dyn Fn() -> Vec<String>,
    stop: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) {
    run_rooms_sync_with_mark(
        sink,
        dir,
        machine,
        rooms,
        switch_capabilities,
        history,
        resync,
        &|| {},
        stop,
        sleep,
    );
}

#[allow(clippy::too_many_arguments)]
fn run_rooms_sync_with_mark(
    sink: &dyn OwnerSink,
    dir: &std::path::Path,
    machine: &str,
    rooms: &dyn Fn() -> Vec<RoomInfo>,
    switch_capabilities: &dyn Fn() -> SwitchCapabilities,
    history: &dyn Fn(&RoomRef, u32) -> Vec<ChatMessage>,
    resync: &dyn Fn() -> Vec<String>,
    mark_tick: &dyn Fn(),
    stop: &dyn Fn() -> bool,
    sleep: &dyn Fn(Duration),
) {
    let label = host_label();
    let snapshot = || {
        let (switch_models, switchable) = switch_capabilities();
        let followers = crate::mgr_rpc::machines::Machines::load(dir)
            .rows()
            .into_iter()
            .map(|(id, _)| id.to_owned())
            .collect();
        Snapshot {
            machine: machine.to_owned(),
            label: label.clone(),
            top: crate::mgr_rpc::top::is_top(dir),
            followers,
            rooms: rooms(),
            switch_models,
            switchable,
        }
    };
    let mut sync = RoomsSync::new();
    while !stop() {
        let requested = resync();
        if !requested.is_empty() {
            sync.invalidate(&requested);
        }
        mark_tick();
        sync.tick(sink, dir, &snapshot, history);
        sleep(ROOMS_EVERY);
    }
}

pub fn spawn(setup: Setup) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("chat-relay-pump".into())
        .spawn(move || run(setup))
}

#[cfg(test)]
mod tests;
