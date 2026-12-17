use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Condvar, Mutex, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc as tokio_mpsc, watch};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Message;
use url::Url;

use crate::api::{self, Auth, EphemeralFrame, Inbox, Method, Request};

pub const WS_REQ_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
const IDLE_PING_AFTER: Duration = Duration::from_secs(45);
const IDLE_DEAD_AFTER: Duration = Duration::from_secs(60);
const MAX_PUSHED_INBOXES: usize = 64;
const MAX_EPHEMERAL_INBOXES: usize = 256;
const MAX_EPHEMERAL_BODY_BYTES: usize = 256 * 1024;
const MAX_EPHEMERAL_QUEUE_BYTES: usize = 4 * 1024 * 1024;
const EPHEMERAL_WRITE_TIMEOUT: Duration = Duration::from_millis(250);
const MAX_PENDING_REQS: usize = 128;
const OUT_CHANNEL_CAP: usize = 256;
const WAKE_CHECK_SLICE: Duration = Duration::from_millis(100);
const CLOSE_REVOKED: u16 = 4401;
const CLOSE_SLOW_CONSUMER: u16 = 1008;

fn ensure_tls_provider() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn is_loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

pub fn ws_url_from_base(base_url: &str) -> Result<String, String> {
    let url = Url::parse(base_url).map_err(|_| "the relay address is not valid".to_owned())?;
    let host = url
        .host_str()
        .ok_or_else(|| "the relay address is not valid".to_owned())?;
    let ws_scheme = match url.scheme() {
        "https" => "wss",
        "http" if is_loopback(host) => "ws",
        _ => return Err("the relay address is not trusted".to_owned()),
    };
    if !url.username().is_empty() || url.password().is_some() {
        return Err("the relay address is not trusted".to_owned());
    }
    let authority = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    Ok(format!("{ws_scheme}://{authority}{}/ws", api::BASE_PATH))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsCallResult {
    Ok(String),
    ServerErr(String),
    Fallback,
}

enum WsCallOutcome {
    Ok(String),
    ServerErr(String),
    Disconnected,
}

struct OutReq {
    token_gen: u64,
    req_id: String,
    frame: String,
    reply: std_mpsc::SyncSender<WsCallOutcome>,
}

enum OutCmd {
    Req(OutReq),
    Ephemeral {
        token_gen: u64,
        frame: String,
        reply: std_mpsc::SyncSender<bool>,
    },
}

#[derive(Default)]
struct WakeState {
    pushed: VecDeque<(u64, Inbox)>,
    ephemeral: VecDeque<(u64, EphemeralFrame)>,
    ephemeral_bytes: usize,
    needs_drain: bool,
    wake_seq: u64,
}

struct Shared {
    ws_url: String,
    connected: AtomicBool,
    supports_ephemeral: AtomicBool,
    revoked: AtomicBool,
    shutdown: AtomicBool,
    token_gen: AtomicU64,
    next_req_id: AtomicU64,
    token: Mutex<Option<String>>,
    wake: Mutex<WakeState>,
    wake_cv: Condvar,
    cmd_tx: Mutex<Option<tokio_mpsc::Sender<OutCmd>>>,
    ctrl_tx: watch::Sender<u64>,
}

impl Shared {
    fn signal_ctrl(&self) {
        self.ctrl_tx.send_modify(|v| *v = v.wrapping_add(1));
    }

    fn notify_wake(&self, set_drain: bool) {
        let mut g = self.wake.lock().unwrap_or_else(|p| p.into_inner());
        if set_drain {
            g.needs_drain = true;
        }
        g.wake_seq = g.wake_seq.wrapping_add(1);
        self.wake_cv.notify_all();
    }

    fn clear_pushed(&self) {
        let mut g = self.wake.lock().unwrap_or_else(|p| p.into_inner());
        g.pushed.clear();
        g.ephemeral.clear();
        g.ephemeral_bytes = 0;
        g.needs_drain = false;
        g.wake_seq = g.wake_seq.wrapping_add(1);
        self.wake_cv.notify_all();
    }

    fn push_ephemeral(&self, gen: u64, frame: EphemeralFrame) -> bool {
        if frame.body.len() > MAX_EPHEMERAL_BODY_BYTES {
            return true;
        }
        if self.shutdown.load(Ordering::Acquire) || self.token_gen.load(Ordering::Acquire) != gen {
            return true;
        }
        let mut g = self.wake.lock().unwrap_or_else(|p| p.into_inner());
        if self.token_gen.load(Ordering::Acquire) != gen {
            return true;
        }
        let frame_bytes = frame.from.len().saturating_add(frame.body.len());
        if g.ephemeral.len() >= MAX_EPHEMERAL_INBOXES
            || g.ephemeral_bytes.saturating_add(frame_bytes) > MAX_EPHEMERAL_QUEUE_BYTES
        {
            g.needs_drain = true;
            g.wake_seq = g.wake_seq.wrapping_add(1);
            self.wake_cv.notify_all();
            return false;
        }
        g.ephemeral_bytes = g.ephemeral_bytes.saturating_add(frame_bytes);
        g.ephemeral.push_back((gen, frame));
        g.wake_seq = g.wake_seq.wrapping_add(1);
        self.wake_cv.notify_all();
        true
    }

    fn push_inbox(&self, gen: u64, inbox: Inbox) {
        if self.shutdown.load(Ordering::Acquire) || self.token_gen.load(Ordering::Acquire) != gen {
            return;
        }
        let mut g = self.wake.lock().unwrap_or_else(|p| p.into_inner());
        if self.token_gen.load(Ordering::Acquire) != gen {
            return;
        }
        if g.pushed.len() >= MAX_PUSHED_INBOXES {
            g.needs_drain = true;
        } else {
            g.pushed.push_back((gen, inbox));
        }
        g.wake_seq = g.wake_seq.wrapping_add(1);
        self.wake_cv.notify_all();
    }

    fn current_token(&self) -> Option<(String, u64)> {
        let g = self.token.lock().unwrap_or_else(|p| p.into_inner());
        let gen = self.token_gen.load(Ordering::Acquire);
        g.clone().map(|t| (t, gen))
    }

    fn next_req_id(&self) -> String {
        let n = self.next_req_id.fetch_add(1, Ordering::Relaxed) + 1;
        format!("r_{n}")
    }
}

pub struct WsClient {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for WsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsClient")
            .field("ws_url", &self.shared.ws_url)
            .field("connected", &self.is_connected())
            .field("revoked", &self.is_revoked())
            .finish()
    }
}

impl WsClient {
    pub fn new(base_url: &str) -> Result<Self, String> {
        let ws_url = ws_url_from_base(base_url)?;
        let (ctrl_tx, _ctrl_rx) = watch::channel(0u64);
        Ok(Self {
            shared: Arc::new(Shared {
                ws_url,
                connected: AtomicBool::new(false),
                supports_ephemeral: AtomicBool::new(false),
                revoked: AtomicBool::new(false),
                shutdown: AtomicBool::new(false),
                token_gen: AtomicU64::new(0),
                next_req_id: AtomicU64::new(0),
                token: Mutex::new(None),
                wake: Mutex::new(WakeState::default()),
                wake_cv: Condvar::new(),
                cmd_tx: Mutex::new(None),
                ctrl_tx,
            }),
            worker: Mutex::new(None),
        })
    }

    pub fn ensure_started(&self, device_token: &str) -> u64 {
        if device_token.is_empty() || self.shared.shutdown.load(Ordering::Relaxed) {
            return 0;
        }
        let (changed, gen) = {
            let mut g = self.shared.token.lock().unwrap_or_else(|p| p.into_inner());
            if g.as_deref() == Some(device_token) {
                (false, self.shared.token_gen.load(Ordering::Acquire))
            } else {
                *g = Some(device_token.to_owned());
                let next = self.shared.token_gen.fetch_add(1, Ordering::AcqRel) + 1;
                self.shared.connected.store(false, Ordering::Release);
                self.shared
                    .supports_ephemeral
                    .store(false, Ordering::Release);
                self.shared.revoked.store(false, Ordering::Release);
                (true, next)
            }
        };
        if changed {
            self.shared.clear_pushed();
            self.shared.signal_ctrl();
        }

        let mut worker = self.worker.lock().unwrap_or_else(|p| p.into_inner());
        if worker.is_some() || self.shared.shutdown.load(Ordering::Relaxed) {
            return gen;
        }
        let (tx, rx) = tokio_mpsc::channel(OUT_CHANNEL_CAP);
        *self.shared.cmd_tx.lock().unwrap_or_else(|p| p.into_inner()) = Some(tx);
        let shared = self.shared.clone();
        let ctrl_rx = self.shared.ctrl_tx.subscribe();
        if let Ok(handle) = thread::Builder::new()
            .name("chat-relay-ws".into())
            .spawn(move || run_worker(shared, rx, ctrl_rx))
        {
            *worker = Some(handle);
        } else {
            *self.shared.cmd_tx.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
        gen
    }

    pub fn is_connected(&self) -> bool {
        self.shared.connected.load(Ordering::Acquire)
    }

    pub fn supports_ephemeral(&self) -> bool {
        self.is_connected() && self.shared.supports_ephemeral.load(Ordering::Acquire)
    }

    pub fn is_revoked(&self) -> bool {
        self.shared.revoked.load(Ordering::Acquire)
    }

    pub fn take_pushed_inbox(&self) -> Option<Inbox> {
        let cur_gen = self.shared.token_gen.load(Ordering::Acquire);
        let mut g = self.shared.wake.lock().unwrap_or_else(|p| p.into_inner());
        while let Some((gen, inbox)) = g.pushed.pop_front() {
            if gen == cur_gen {
                return Some(inbox);
            }
        }
        None
    }

    pub fn take_ephemeral(&self) -> Option<EphemeralFrame> {
        let cur_gen = self.shared.token_gen.load(Ordering::Acquire);
        let mut g = self.shared.wake.lock().unwrap_or_else(|p| p.into_inner());
        while let Some((gen, frame)) = g.ephemeral.pop_front() {
            let frame_bytes = frame.from.len().saturating_add(frame.body.len());
            g.ephemeral_bytes = g.ephemeral_bytes.saturating_sub(frame_bytes);
            if gen == cur_gen {
                return Some(frame);
            }
        }
        None
    }

    pub fn try_send_ephemeral(&self, to: &str, body: &str) -> bool {
        let token_gen = self.shared.token_gen.load(Ordering::Acquire);
        if token_gen == 0 || !self.supports_ephemeral() || to.is_empty() || body.is_empty() {
            return false;
        }
        let tx = self
            .shared
            .cmd_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let Some(tx) = tx else {
            return false;
        };
        let frame = json!({
            "type": "ephemeral",
            "to": to,
            "body": body,
        })
        .to_string();
        let (reply_tx, reply_rx) = std_mpsc::sync_channel(1);
        if tx
            .try_send(OutCmd::Ephemeral {
                token_gen,
                frame,
                reply: reply_tx,
            })
            .is_err()
        {
            return false;
        }
        matches!(reply_rx.recv_timeout(EPHEMERAL_WRITE_TIMEOUT), Ok(true))
    }

    pub fn take_needs_drain(&self) -> bool {
        let mut g = self.shared.wake.lock().unwrap_or_else(|p| p.into_inner());
        std::mem::take(&mut g.needs_drain)
    }

    pub fn wait_wake(&self, timeout: Duration, stop: &dyn Fn() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        let mut g = self.shared.wake.lock().unwrap_or_else(|p| p.into_inner());
        let start_seq = g.wake_seq;
        while !stop() && !self.shared.shutdown.load(Ordering::Relaxed) {
            if !g.pushed.is_empty()
                || !g.ephemeral.is_empty()
                || g.needs_drain
                || g.wake_seq != start_seq
            {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let wait = deadline
                .saturating_duration_since(now)
                .min(WAKE_CHECK_SLICE);
            let (next, _) = self
                .shared
                .wake_cv
                .wait_timeout(g, wait)
                .unwrap_or_else(|p| p.into_inner());
            g = next;
        }
        false
    }

    pub fn try_send(&self, body: &Value, timeout: Duration) -> WsCallResult {
        let gen = self.shared.token_gen.load(Ordering::Acquire);
        self.try_send_for_gen(gen, body, timeout)
    }

    fn try_send_for_gen(&self, token_gen: u64, body: &Value, timeout: Duration) -> WsCallResult {
        if token_gen == 0
            || !self.is_connected()
            || self.shared.token_gen.load(Ordering::Acquire) != token_gen
        {
            return WsCallResult::Fallback;
        }
        let Some(msg_id) = body.get("msg_id").and_then(Value::as_str) else {
            return WsCallResult::Fallback;
        };
        let Some(items) = body.get("items").and_then(Value::as_array) else {
            return WsCallResult::Fallback;
        };
        let push = body.get("push").and_then(Value::as_bool).unwrap_or(false);
        let req_id = self.shared.next_req_id();
        let frame = json!({
            "type": "send",
            "req_id": req_id,
            "msg_id": msg_id,
            "push": push,
            "items": items,
        })
        .to_string();
        self.round_trip(token_gen, req_id, frame, timeout)
    }

    pub fn try_ack(&self, through: u64, timeout: Duration) -> WsCallResult {
        let gen = self.shared.token_gen.load(Ordering::Acquire);
        self.try_ack_for_gen(gen, through, timeout)
    }

    fn try_ack_for_gen(&self, token_gen: u64, through: u64, timeout: Duration) -> WsCallResult {
        if token_gen == 0
            || !self.is_connected()
            || self.shared.token_gen.load(Ordering::Acquire) != token_gen
        {
            return WsCallResult::Fallback;
        }
        let req_id = self.shared.next_req_id();
        let frame = json!({
            "type": "ack",
            "req_id": req_id,
            "through": through,
        })
        .to_string();
        self.round_trip(token_gen, req_id, frame, timeout)
    }

    pub fn intercept_request(
        &self,
        req: &Request,
        device_token: Option<&str>,
    ) -> Option<Result<String, String>> {
        self.intercept_request_within(req, device_token, WS_REQ_TIMEOUT)
    }

    pub fn intercept_request_within(
        &self,
        req: &Request,
        device_token: Option<&str>,
        timeout: Duration,
    ) -> Option<Result<String, String>> {
        if req.auth != Auth::Device {
            return None;
        }
        let tok = device_token.filter(|t| !t.is_empty())?;
        let token_gen = self.ensure_started(tok);
        if token_gen == 0 || !self.is_connected() {
            return None;
        }
        let res = match (req.method, req.path.as_str()) {
            (Method::Post, "/api/chat-relay/messages") => {
                self.try_send_for_gen(token_gen, req.body.as_ref()?, timeout.min(WS_REQ_TIMEOUT))
            }
            (Method::Post, "/api/chat-relay/messages/ack") => {
                let through = req.body.as_ref()?.get("through")?.as_u64()?;
                self.try_ack_for_gen(token_gen, through, timeout.min(WS_REQ_TIMEOUT))
            }
            _ => return None,
        };
        match res {
            WsCallResult::Ok(body) => Some(Ok(body)),
            WsCallResult::ServerErr(err) => Some(Err(err)),
            WsCallResult::Fallback => None,
        }
    }

    fn round_trip(
        &self,
        token_gen: u64,
        req_id: String,
        frame: String,
        timeout: Duration,
    ) -> WsCallResult {
        if self.shared.token_gen.load(Ordering::Acquire) != token_gen {
            return WsCallResult::Fallback;
        }
        let tx = self
            .shared
            .cmd_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let Some(tx) = tx else {
            return WsCallResult::Fallback;
        };
        let (reply_tx, reply_rx) = std_mpsc::sync_channel(1);
        if tx
            .try_send(OutCmd::Req(OutReq {
                token_gen,
                req_id,
                frame,
                reply: reply_tx,
            }))
            .is_err()
        {
            return WsCallResult::Fallback;
        }
        match reply_rx.recv_timeout(timeout) {
            Ok(WsCallOutcome::Ok(body)) => WsCallResult::Ok(body),
            Ok(WsCallOutcome::ServerErr(err)) => WsCallResult::ServerErr(err),
            Ok(WsCallOutcome::Disconnected) | Err(_) => WsCallResult::Fallback,
        }
    }

    pub fn shutdown(&self) {
        if self.shared.shutdown.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shared.connected.store(false, Ordering::Release);
        self.shared
            .supports_ephemeral
            .store(false, Ordering::Release);
        let _ = self
            .shared
            .cmd_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        self.shared.signal_ctrl();
        self.shared.notify_wake(false);
    }
}

impl Drop for WsClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn format_ws_error(v: &Value) -> String {
    let status = v.get("status").and_then(Value::as_u64).unwrap_or(500);
    let mut map = serde_json::Map::new();
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        map.insert("error".into(), Value::String(err.to_owned()));
    }
    if let Some(msg) = v.get("message").and_then(Value::as_str) {
        map.insert("message".into(), Value::String(msg.to_owned()));
    }
    if let Some(unknown) = v.get("unknown").and_then(Value::as_array) {
        map.insert("unknown".into(), Value::Array(unknown.clone()));
    }
    if let Some(retry_after) = v.get("retry_after").and_then(Value::as_u64) {
        map.insert("retry_after".into(), retry_after.into());
        if status == 429 {
            return Value::Object(map).to_string();
        }
    }
    if (400..500).contains(&status) {
        if map.is_empty() {
            map.insert(
                "message".into(),
                Value::String(format!("the relay answered HTTP {status}")),
            );
        }
        map.insert("http_status".into(), status.into());
        return Value::Object(map).to_string();
    }
    if let Some(msg) = map.get("message").and_then(Value::as_str) {
        if !msg.trim().is_empty() {
            return msg.to_owned();
        }
    }
    if !map.is_empty() {
        return Value::Object(map).to_string();
    }
    format!("the relay answered HTTP {status}")
}

fn fail_all(pending: &mut HashMap<String, std_mpsc::SyncSender<WsCallOutcome>>) {
    for (_, tx) in pending.drain() {
        let _ = tx.try_send(WsCallOutcome::Disconnected);
    }
}

fn run_worker(
    shared: Arc<Shared>,
    mut cmd_rx: tokio_mpsc::Receiver<OutCmd>,
    mut ctrl_rx: watch::Receiver<u64>,
) {
    ensure_tls_provider();
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    rt.block_on(async move {
        let mut backoff = BACKOFF_MIN;
        while !shared.shutdown.load(Ordering::Acquire) {
            if shared.revoked.load(Ordering::Acquire) {
                tokio::select! {
                    biased;
                    changed = ctrl_rx.changed() => {
                        if changed.is_err() || shared.shutdown.load(Ordering::Acquire) {
                            break;
                        }
                        backoff = BACKOFF_MIN;
                        continue;
                    }
                    req = cmd_rx.recv() => match req {
                        Some(OutCmd::Req(OutReq { reply, .. })) => {
                            let _ = reply.try_send(WsCallOutcome::Disconnected);
                        }
                        Some(OutCmd::Ephemeral { reply, .. }) => {
                            let _ = reply.try_send(false);
                        }
                        None => break,
                    },
                }
            }

            let Some((token, attempt_gen)) = shared.current_token() else {
                tokio::select! {
                    biased;
                    changed = ctrl_rx.changed() => {
                        if changed.is_err() || shared.shutdown.load(Ordering::Acquire) {
                            break;
                        }
                    }
                    req = cmd_rx.recv() => match req {
                        Some(OutCmd::Req(OutReq { reply, .. })) => {
                            let _ = reply.try_send(WsCallOutcome::Disconnected);
                        }
                        Some(OutCmd::Ephemeral { reply, .. }) => {
                            let _ = reply.try_send(false);
                        }
                        None => break,
                    },
                }
                continue;
            };

            let Ok(mut req) = shared.ws_url.as_str().into_client_request() else {
                break;
            };
            let Ok(auth_val) = HeaderValue::from_str(&format!("Bearer {token}")) else {
                break;
            };
            req.headers_mut().insert("Authorization", auth_val);

            let connect_res = tokio::select! {
                biased;
                changed = ctrl_rx.changed() => {
                    if changed.is_err() || shared.shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    backoff = BACKOFF_MIN;
                    continue;
                }
                res = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(req)) => res,
                req = cmd_rx.recv() => match req {
                    Some(OutCmd::Req(OutReq { reply, .. })) => {
                        let _ = reply.try_send(WsCallOutcome::Disconnected);
                        continue;
                    }
                    Some(OutCmd::Ephemeral { reply, .. }) => {
                        let _ = reply.try_send(false);
                        continue;
                    }
                    None => break,
                },
            };

            let ws_stream = match connect_res {
                Ok(Ok((stream, _))) => {
                    if shared.shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    if shared.token_gen.load(Ordering::Acquire) != attempt_gen {
                        backoff = BACKOFF_MIN;
                        continue;
                    }
                    stream
                }
                Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp)))
                    if resp.status().as_u16() == 401 =>
                {
                    shared.connected.store(false, Ordering::Release);
                    if shared.token_gen.load(Ordering::Acquire) == attempt_gen {
                        shared.revoked.store(true, Ordering::Release);
                    }
                    shared.notify_wake(false);
                    continue;
                }
                Ok(Err(_)) | Err(_) => {
                    shared.connected.store(false, Ordering::Release);
                    if shared.token_gen.load(Ordering::Acquire) != attempt_gen {
                        backoff = BACKOFF_MIN;
                        continue;
                    }
                    sleep_or_cmd(&shared, &mut cmd_rx, &mut ctrl_rx, backoff).await;
                    backoff = (backoff * 2).min(BACKOFF_MAX);
                    continue;
                }
            };

            let (mut ws_tx, mut ws_rx) = ws_stream.split();
            let mut pending: HashMap<String, std_mpsc::SyncSender<WsCallOutcome>> = HashMap::new();
            let mut last_rx = Instant::now();
            let mut ping_sent = false;
            let mut liveness = tokio::time::interval(Duration::from_secs(5));
            liveness.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut revoked_close = false;
            let mut slow_close = false;
            let mut token_changed = false;

            loop {
                tokio::select! {
                    biased;
                    changed = ctrl_rx.changed() => {
                        if changed.is_err() || shared.shutdown.load(Ordering::Acquire) {
                            fail_all(&mut pending);
                            let _ = ws_tx.send(Message::Close(None)).await;
                            shared.connected.store(false, Ordering::Release);
                            shared.supports_ephemeral.store(false, Ordering::Release);
                            return;
                        }
                        if shared.token_gen.load(Ordering::Acquire) != attempt_gen {
                            token_changed = true;
                            break;
                        }
                    }
                    req = cmd_rx.recv() => match req {
                        None => {
                            fail_all(&mut pending);
                            let _ = ws_tx.send(Message::Close(None)).await;
                            shared.connected.store(false, Ordering::Release);
                            shared.supports_ephemeral.store(false, Ordering::Release);
                            return;
                        }
                        Some(OutCmd::Req(OutReq { token_gen, req_id, frame, reply })) => {
                            if token_gen != attempt_gen
                                || !shared.connected.load(Ordering::Acquire)
                                || shared.token_gen.load(Ordering::Acquire) != attempt_gen
                                || pending.len() >= MAX_PENDING_REQS
                            {
                                let _ = reply.try_send(WsCallOutcome::Disconnected);
                                continue;
                            }
                            pending.insert(req_id.clone(), reply);
                            if ws_tx.send(Message::Text(frame.into())).await.is_err() {
                                if let Some(tx) = pending.remove(&req_id) {
                                    let _ = tx.try_send(WsCallOutcome::Disconnected);
                                }
                                break;
                            }
                        }
                        Some(OutCmd::Ephemeral { token_gen, frame, reply }) => {
                            if token_gen != attempt_gen
                                || !shared.connected.load(Ordering::Acquire)
                                || !shared.supports_ephemeral.load(Ordering::Acquire)
                                || shared.token_gen.load(Ordering::Acquire) != attempt_gen
                            {
                                let _ = reply.try_send(false);
                                continue;
                            }
                            if ws_tx.send(Message::Text(frame.into())).await.is_ok() {
                                let _ = reply.try_send(true);
                            } else {
                                let _ = reply.try_send(false);
                                break;
                            }
                        }
                    },
                    msg = ws_rx.next() => {
                        if shared.shutdown.load(Ordering::Acquire) {
                            fail_all(&mut pending);
                            let _ = ws_tx.send(Message::Close(None)).await;
                            shared.connected.store(false, Ordering::Release);
                            shared.supports_ephemeral.store(false, Ordering::Release);
                            return;
                        }
                        if shared.token_gen.load(Ordering::Acquire) != attempt_gen {
                            token_changed = true;
                            break;
                        }
                        match msg {
                            Some(Ok(Message::Text(text))) => {
                                last_rx = Instant::now();
                                ping_sent = false;
                                if let Ok(v) = serde_json::from_str::<Value>(text.as_str()) {
                                    match v.get("type").and_then(Value::as_str) {
                                        Some("hello") => {
                                            if shared.token_gen.load(Ordering::Acquire) != attempt_gen {
                                                token_changed = true;
                                                break;
                                            }
                                            backoff = BACKOFF_MIN;
                                            let has_ephemeral = v
                                                .get("capabilities")
                                                .and_then(Value::as_array)
                                                .is_some_and(|caps| {
                                                    caps.iter().any(|c| c.as_str() == Some("ephemeral"))
                                                });
                                            shared
                                                .supports_ephemeral
                                                .store(has_ephemeral, Ordering::Release);
                                            shared.connected.store(true, Ordering::Release);
                                            shared.notify_wake(false);
                                            let pull = json!({
                                                "type": "pull",
                                                "req_id": shared.next_req_id(),
                                            })
                                            .to_string();
                                            if ws_tx.send(Message::Text(pull.into())).await.is_err() {
                                                break;
                                            }
                                        }
                                        Some("ephemeral") => {
                                            if let (Some(from), Some(body)) = (
                                                v.get("from").and_then(Value::as_str),
                                                v.get("body").and_then(Value::as_str),
                                            ) {
                                                if !from.is_empty()
                                                    && !body.is_empty()
                                                    && !shared.push_ephemeral(
                                                        attempt_gen,
                                                        EphemeralFrame {
                                                            from: from.to_owned(),
                                                            body: body.to_owned(),
                                                        },
                                                    )
                                                {
                                                    slow_close = true;
                                                    let _ = ws_tx.send(Message::Close(None)).await;
                                                    break;
                                                }
                                            }
                                        }
                                        Some("deliver") => {
                                            if let Ok(inbox) = serde_json::from_value::<Inbox>(v) {
                                                let valid = inbox.messages.iter().all(|m| m.cursor > 0);
                                                if valid && (!inbox.messages.is_empty() || inbox.more) {
                                                    shared.push_inbox(attempt_gen, inbox);
                                                }
                                            }
                                        }
                                        Some("send_ok") => {
                                            if let Some(req_id) = v.get("req_id").and_then(Value::as_str) {
                                                if let Some(tx) = pending.remove(req_id) {
                                                    let stored = v.get("stored").and_then(Value::as_u64).unwrap_or(0);
                                                    let duplicates = v.get("duplicates").and_then(Value::as_u64).unwrap_or(0);
                                                    let body = json!({
                                                        "stored": stored,
                                                        "duplicates": duplicates,
                                                    })
                                                    .to_string();
                                                    let _ = tx.try_send(WsCallOutcome::Ok(body));
                                                }
                                            }
                                        }
                                        Some("ack_ok") => {
                                            if let Some(req_id) = v.get("req_id").and_then(Value::as_str) {
                                                if let Some(tx) = pending.remove(req_id) {
                                                    let deleted = v.get("deleted").and_then(Value::as_u64).unwrap_or(0);
                                                    let body = json!({ "deleted": deleted }).to_string();
                                                    let _ = tx.try_send(WsCallOutcome::Ok(body));
                                                }
                                            }
                                        }
                                        Some("pong") => {}
                                        Some("error") => {
                                            if let Some(req_id) = v.get("req_id").and_then(Value::as_str) {
                                                if let Some(tx) = pending.remove(req_id) {
                                                    let _ = tx.try_send(WsCallOutcome::ServerErr(format_ws_error(&v)));
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Some(Ok(Message::Ping(payload))) => {
                                last_rx = Instant::now();
                                ping_sent = false;
                                if ws_tx.send(Message::Pong(payload)).await.is_err() {
                                    break;
                                }
                            }
                            Some(Ok(Message::Pong(_))) => {
                                last_rx = Instant::now();
                                ping_sent = false;
                            }
                            Some(Ok(Message::Close(frame))) => {
                                if let Some(cf) = frame {
                                    match cf.code {
                                        CloseCode::Library(CLOSE_REVOKED) => revoked_close = true,
                                        CloseCode::Policy => slow_close = true,
                                        CloseCode::Library(CLOSE_SLOW_CONSUMER) => slow_close = true,
                                        _ => {}
                                    }
                                }
                                break;
                            }
                            Some(Ok(Message::Binary(_))) | Some(Ok(Message::Frame(_))) => {
                                last_rx = Instant::now();
                            }
                            Some(Err(_)) | None => break,
                        }
                    }
                    _ = liveness.tick() => {
                        let idle = last_rx.elapsed();
                        if idle >= IDLE_DEAD_AFTER {
                            break;
                        }
                        if idle >= IDLE_PING_AFTER && !ping_sent {
                            ping_sent = true;
                            let ping = json!({
                                "type": "ping",
                                "req_id": shared.next_req_id(),
                            })
                            .to_string();
                            if ws_tx.send(Message::Text(ping.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            }

            let was_connected = shared.connected.swap(false, Ordering::AcqRel);
            shared.supports_ephemeral.store(false, Ordering::Release);
            fail_all(&mut pending);
            let same_token = shared.token_gen.load(Ordering::Acquire) == attempt_gen;
            if revoked_close && same_token {
                shared.revoked.store(true, Ordering::Release);
                shared.notify_wake(false);
                continue;
            }
            if slow_close || (was_connected && same_token) {
                shared.notify_wake(true);
            }
            if token_changed || !same_token {
                backoff = BACKOFF_MIN;
                continue;
            }
            if shared.shutdown.load(Ordering::Acquire) {
                break;
            }
            sleep_or_cmd(&shared, &mut cmd_rx, &mut ctrl_rx, backoff).await;
            backoff = (backoff * 2).min(BACKOFF_MAX);
        }
    });
}

async fn sleep_or_cmd(
    shared: &Shared,
    cmd_rx: &mut tokio_mpsc::Receiver<OutCmd>,
    ctrl_rx: &mut watch::Receiver<u64>,
    dur: Duration,
) {
    let deadline = tokio::time::Instant::now() + dur;
    while !shared.shutdown.load(Ordering::Acquire) {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return;
        }
        tokio::select! {
            biased;
            changed = ctrl_rx.changed() => {
                if changed.is_err() {
                    shared.shutdown.store(true, Ordering::SeqCst);
                }
                return;
            }
            _ = tokio::time::sleep_until(deadline) => return,
            req = cmd_rx.recv() => match req {
                Some(OutCmd::Req(OutReq { reply, .. })) => {
                    let _ = reply.try_send(WsCallOutcome::Disconnected);
                }
                Some(OutCmd::Ephemeral { reply, .. }) => {
                    let _ = reply.try_send(false);
                }
                None => {
                    shared.shutdown.store(true, Ordering::SeqCst);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;

    #[test]
    fn ws_url_derives_and_enforces_origin_policy() {
        assert_eq!(
            ws_url_from_base("https://api.tmgr.dev/api/").unwrap(),
            "wss://api.tmgr.dev/api/chat-relay/ws"
        );
        assert_eq!(
            ws_url_from_base("https://api.tmgr.dev:8443/api/chat-relay/").unwrap(),
            "wss://api.tmgr.dev:8443/api/chat-relay/ws"
        );
        assert_eq!(
            ws_url_from_base("http://127.0.0.1:8080").unwrap(),
            "ws://127.0.0.1:8080/api/chat-relay/ws"
        );
        assert_eq!(
            ws_url_from_base("http://localhost:8080/api/").unwrap(),
            "ws://localhost:8080/api/chat-relay/ws"
        );
        assert_eq!(
            ws_url_from_base("http://[::1]:8080").unwrap(),
            "ws://[::1]:8080/api/chat-relay/ws"
        );
        assert!(ws_url_from_base("http://api.tmgr.dev").is_err());
        assert!(ws_url_from_base("http://127.0.0.1.evil.com").is_err());
        assert!(ws_url_from_base("https://user:pass@api.tmgr.dev").is_err());
        assert!(ws_url_from_base("ftp://localhost").is_err());
        assert!(ws_url_from_base("not a url").is_err());
    }

    #[test]
    fn format_ws_error_matches_http_contract() {
        let rate = format_ws_error(&json!({
            "type": "error",
            "status": 429,
            "error": "rate_limited",
            "retry_after": 7
        }));
        assert_eq!(
            crate::engine::retry_after_secs(&crate::engine::post_error(rate)),
            Some(7)
        );

        let unk = format_ws_error(&json!({
            "type": "error",
            "status": 422,
            "error": "recipient_unknown",
            "unknown": ["d1"]
        }));
        assert_eq!(
            crate::engine::post_error(unk.clone()),
            crate::engine::RECIPIENT_UNKNOWN_MSG
        );
        assert_eq!(crate::engine::http_status(&unk), Some(422));

        let unauth = format_ws_error(&json!({
            "type": "error",
            "status": 401,
            "message": "revoked"
        }));
        assert_eq!(crate::engine::http_status(&unauth), Some(401));
    }

    fn wait_connected(client: &WsClient, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if client.is_connected() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn mock_ws_hello_deliver_send_ack_and_ping() {
        let (addr_tx, addr_rx) = std_mpsc::channel();
        let (auth_tx, auth_rx) = std_mpsc::channel::<String>();
        let (pong_tx, pong_rx) = std_mpsc::channel::<Vec<u8>>();
        let server_thread = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                addr_tx.send(addr).unwrap();
                let (stream, _) = listener.accept().await.unwrap();
                let auth_tx_cb = auth_tx.clone();
                #[allow(clippy::result_large_err)]
                let ws = tokio_tungstenite::accept_hdr_async(
                    stream,
                    move |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                          resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                        let auth = req
                            .headers()
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_owned();
                        let _ = auth_tx_cb.send(auth);
                        Ok(resp)
                    },
                )
                .await
                .unwrap();
                let (mut tx, mut rx) = ws.split();
                tx.send(Message::Text(
                    json!({
                        "type": "hello",
                        "device_id": "dev-1",
                        "server_time_ms": 1_700_000_000_000u64
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
                tx.send(Message::Ping(b"hb".to_vec().into())).await.unwrap();
                tx.send(Message::Text(
                    json!({
                        "type": "deliver",
                        "messages": [{
                            "cursor": 42,
                            "msg_id": "m_1",
                            "from": "dev-2",
                            "body": "{}",
                            "created_at": "2026-01-01T00:00:00Z"
                        }],
                        "more": false
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();

                while let Some(Ok(msg)) = rx.next().await {
                    match msg {
                        Message::Pong(p) => {
                            let _ = pong_tx.send(p.to_vec());
                        }
                        Message::Text(t) => {
                            let v: Value = serde_json::from_str(t.as_str()).unwrap();
                            let req_id = v["req_id"].as_str().unwrap_or("");
                            match v["type"].as_str() {
                                Some("send") => {
                                    let msg_id = v["msg_id"].as_str().unwrap_or("");
                                    let reply = if msg_id == "m_unk" {
                                        json!({
                                            "type": "error",
                                            "req_id": req_id,
                                            "status": 422,
                                            "error": "recipient_unknown",
                                            "unknown": ["00000000-0000-4000-8000-000000000002"]
                                        })
                                    } else {
                                        json!({
                                            "type": "send_ok",
                                            "req_id": req_id,
                                            "msg_id": msg_id,
                                            "stored": 1,
                                            "duplicates": 0,
                                            "evicted": 0,
                                            "created_at": "2026-01-01T00:00:00Z"
                                        })
                                    };
                                    let _ = tx.send(Message::Text(reply.to_string().into())).await;
                                }
                                Some("ack") => {
                                    let reply = json!({
                                        "type": "ack_ok",
                                        "req_id": req_id,
                                        "deleted": 1
                                    });
                                    let _ = tx.send(Message::Text(reply.to_string().into())).await;
                                }
                                _ => {}
                            }
                        }
                        Message::Close(_) => break,
                        _ => {}
                    }
                }
            });
        });

        let addr = addr_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        let t0 = Instant::now();
        client.ensure_started("tok_test_123");
        assert!(wait_connected(&client, Duration::from_secs(3)));
        assert_eq!(
            auth_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            "Bearer tok_test_123"
        );

        let woken = client.wait_wake(Duration::from_secs(2), &|| false);
        assert!(woken);
        let deliver_ms = t0.elapsed().as_millis();
        assert!(deliver_ms < 500, "deliver took {deliver_ms}ms");
        let inbox = client.take_pushed_inbox().expect("pushed inbox");
        assert_eq!(inbox.messages.len(), 1);
        assert_eq!(inbox.messages[0].cursor, 42);
        assert!(!inbox.more);

        assert_eq!(pong_rx.recv_timeout(Duration::from_secs(2)).unwrap(), b"hb");

        let d2 = "00000000-0000-4000-8000-000000000002";
        let send_req = api::post_messages("m_ok", false, &[(d2, "body")]).unwrap();
        let sent = client
            .intercept_request(&send_req, Some("tok_test_123"))
            .expect("ws handled send")
            .expect("send ok");
        let posted = api::parse_posted(&sent).unwrap();
        assert_eq!(posted.stored, 1);

        let unk_req = api::post_messages("m_unk", false, &[(d2, "body")]).unwrap();
        let err = client
            .intercept_request(&unk_req, Some("tok_test_123"))
            .expect("ws handled error")
            .unwrap_err();
        assert_eq!(
            crate::engine::post_error(err),
            crate::engine::RECIPIENT_UNKNOWN_MSG
        );

        let ack_req = api::ack_messages(42).unwrap();
        let acked = client
            .intercept_request(&ack_req, Some("tok_test_123"))
            .expect("ws handled ack")
            .expect("ack ok");
        assert_eq!(api::parse_acked(&acked).unwrap().deleted, 1);

        client.shutdown();
        let _ = server_thread.join();
    }

    #[test]
    fn close_4401_marks_revoked_and_stops_reconnecting() {
        let connections = Arc::new(AtomicUsize::new(0));
        let conns_srv = connections.clone();
        let (addr_tx, addr_rx) = std_mpsc::channel();
        let (done_tx, done_rx) = std_mpsc::channel();
        thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                addr_tx.send(listener.local_addr().unwrap()).unwrap();
                loop {
                    let Ok(accepted) =
                        tokio::time::timeout(Duration::from_millis(1600), listener.accept()).await
                    else {
                        break;
                    };
                    let Ok((stream, _)) = accepted else { break };
                    conns_srv.fetch_add(1, Ordering::SeqCst);
                    if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                        let _ = ws
                            .send(Message::Close(Some(CloseFrame {
                                code: CloseCode::Library(CLOSE_REVOKED),
                                reason: "revoked".into(),
                            })))
                            .await;
                    }
                }
                let _ = done_tx.send(());
            });
        });

        let addr = addr_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        client.ensure_started("revoked_tok");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !client.is_revoked() {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(client.is_revoked());
        assert!(!client.is_connected());
        let _ = done_rx.recv_timeout(Duration::from_secs(3));
        assert_eq!(connections.load(Ordering::SeqCst), 1);
        client.shutdown();
    }

    #[test]
    fn fallback_when_ws_unavailable() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        let d2 = "00000000-0000-4000-8000-000000000002";
        let req = api::post_messages("m_1", false, &[(d2, "body")]).unwrap();
        assert!(client.intercept_request(&req, Some("tok")).is_none());
        assert!(!client.is_connected());
        client.shutdown();
    }

    #[test]
    fn mid_flight_ws_disconnect_triggers_http_fallback_and_drain() {
        let (addr_tx, addr_rx) = std_mpsc::channel();
        let server = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                addr_tx.send(listener.local_addr().unwrap()).unwrap();
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                ws.send(Message::Text(
                    json!({
                        "type": "hello",
                        "device_id": "dev-1",
                        "server_time_ms": 1_700_000_000_000u64
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
                while let Some(Ok(Message::Text(t))) = ws.next().await {
                    let v: Value = serde_json::from_str(t.as_str()).unwrap();
                    if v["type"] == "send" {
                        drop(ws);
                        break;
                    }
                }
            });
        });

        let addr = addr_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        client.ensure_started("tok_drop");
        assert!(wait_connected(&client, Duration::from_secs(3)));

        let d2 = "00000000-0000-4000-8000-000000000002";
        let req = api::post_messages("m_drop", false, &[(d2, "body")]).unwrap();
        assert!(
            client
                .intercept_request_within(&req, Some("tok_drop"), Duration::from_secs(2))
                .is_none(),
            "mid-flight drop must return None so caller falls back to HTTP"
        );
        assert!(client.wait_wake(Duration::from_secs(1), &|| false));
        client.shutdown();
        let _ = server.join();
    }

    #[test]
    fn http_404_upgrade_does_not_mark_revoked_and_falls_back() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
            }
        });
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        client.ensure_started("tok_404");
        let _ = srv.join();
        thread::sleep(Duration::from_millis(50));
        assert!(!client.is_connected());
        assert!(!client.is_revoked());
        let d2 = "00000000-0000-4000-8000-000000000002";
        let req = api::post_messages("m_1", false, &[(d2, "body")]).unwrap();
        assert!(client.intercept_request(&req, Some("tok_404")).is_none());
        client.shutdown();
    }

    #[test]
    fn close_1008_slow_consumer_sets_drain_and_reconnects() {
        let connections = Arc::new(AtomicUsize::new(0));
        let conns_srv = connections.clone();
        let (addr_tx, addr_rx) = std_mpsc::channel();
        let srv = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                addr_tx.send(listener.local_addr().unwrap()).unwrap();
                for attempt in 0..2 {
                    let Ok(Ok((stream, _))) =
                        tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
                    else {
                        break;
                    };
                    conns_srv.fetch_add(1, Ordering::SeqCst);
                    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                    ws.send(Message::Text(
                        json!({
                            "type": "hello",
                            "device_id": "dev-1",
                            "server_time_ms": 1_700_000_000_000u64
                        })
                        .to_string()
                        .into(),
                    ))
                    .await
                    .unwrap();
                    if attempt == 0 {
                        let _ = ws
                            .send(Message::Close(Some(CloseFrame {
                                code: CloseCode::Policy,
                                reason: "slow consumer".into(),
                            })))
                            .await;
                    } else {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                }
            });
        });

        let addr = addr_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        client.ensure_started("tok_slow");
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && connections.load(Ordering::SeqCst) < 2 {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(connections.load(Ordering::SeqCst), 2);
        assert!(!client.is_revoked());
        client.shutdown();
        let _ = srv.join();
    }

    #[test]
    fn token_rotation_clears_revoked_and_reconnects_with_new_token() {
        let (addr_tx, addr_rx) = std_mpsc::channel();
        let srv = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                addr_tx.send(listener.local_addr().unwrap()).unwrap();
                for _ in 0..2 {
                    let Ok(Ok((stream, _))) =
                        tokio::time::timeout(Duration::from_secs(4), listener.accept()).await
                    else {
                        break;
                    };
                    let seen = Arc::new(Mutex::new(String::new()));
                    let seen_cb = seen.clone();
                    #[allow(clippy::result_large_err)]
                    let mut ws = tokio_tungstenite::accept_hdr_async(
                        stream,
                        move |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                              resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                            if let Some(a) = req.headers().get("authorization").and_then(|v| v.to_str().ok()) {
                                *seen_cb.lock().unwrap() = a.to_owned();
                            }
                            Ok(resp)
                        },
                    )
                    .await
                    .unwrap();
                    let auth = seen.lock().unwrap().clone();
                    if auth == "Bearer old_tok" {
                        let _ = ws
                            .send(Message::Close(Some(CloseFrame {
                                code: CloseCode::Library(CLOSE_REVOKED),
                                reason: "revoked".into(),
                            })))
                            .await;
                    } else if auth == "Bearer new_tok" {
                        let _ = ws
                            .send(Message::Text(
                                json!({
                                    "type": "hello",
                                    "device_id": "dev-new",
                                    "server_time_ms": 1_700_000_000_000u64
                                })
                                .to_string()
                                .into(),
                            ))
                            .await;
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                }
            });
        });

        let addr = addr_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        client.ensure_started("old_tok");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !client.is_revoked() {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(client.is_revoked());

        client.ensure_started("new_tok");
        assert!(!client.is_revoked());
        assert!(wait_connected(&client, Duration::from_secs(3)));
        assert!(!client.is_revoked());
        client.shutdown();
        let _ = srv.join();
    }

    #[test]
    fn ephemeral_capability_send_receive_and_disconnect_reset() {
        let (addr_tx, addr_rx) = std_mpsc::channel();
        let (got_tx, got_rx) = std_mpsc::channel::<Value>();
        let srv = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                addr_tx.send(listener.local_addr().unwrap()).unwrap();
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                ws.send(Message::Text(
                    json!({
                        "type": "hello",
                        "device_id": "dev-1",
                        "capabilities": ["ephemeral"],
                        "server_time_ms": 1_700_000_000_000u64
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
                ws.send(Message::Text(
                    json!({
                        "type": "ephemeral",
                        "from": "peer-9",
                        "body": "{\"sealed\":\"in\"}"
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
                while let Some(Ok(Message::Text(text))) = ws.next().await {
                    let v: Value = serde_json::from_str(text.as_str()).unwrap();
                    if v.get("type").and_then(Value::as_str) == Some("ephemeral") {
                        let _ = got_tx.send(v);
                        break;
                    }
                }
                let _ = ws.send(Message::Close(None)).await;
            });
        });

        let addr = addr_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        assert!(!client.supports_ephemeral());
        assert!(!client.try_send_ephemeral("peer-9", "body"));

        client.ensure_started("tok_eph");
        assert!(wait_connected(&client, Duration::from_secs(3)));
        assert!(client.supports_ephemeral());

        assert!(client.wait_wake(Duration::from_secs(2), &|| false));
        let incoming = client.take_ephemeral().expect("ephemeral frame");
        assert_eq!(incoming.from, "peer-9");
        assert_eq!(incoming.body, "{\"sealed\":\"in\"}");

        assert!(client.try_send_ephemeral("peer-9", "{\"sealed\":\"out\"}"));
        let sent = got_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(sent["type"], "ephemeral");
        assert_eq!(sent["to"], "peer-9");
        assert_eq!(sent["body"], "{\"sealed\":\"out\"}");

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && client.supports_ephemeral() {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!client.supports_ephemeral());
        client.shutdown();
        let _ = srv.join();
    }

    #[test]
    fn hello_without_ephemeral_capability_disables_ephemeral_send() {
        let (addr_tx, addr_rx) = std_mpsc::channel();
        let srv = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                addr_tx.send(listener.local_addr().unwrap()).unwrap();
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                ws.send(Message::Text(
                    json!({
                        "type": "hello",
                        "device_id": "dev-old",
                        "server_time_ms": 1_700_000_000_000u64
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
            });
        });

        let addr = addr_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        client.ensure_started("tok_old");
        assert!(wait_connected(&client, Duration::from_secs(3)));
        assert!(!client.supports_ephemeral());
        assert!(!client.try_send_ephemeral("peer-1", "body"));
        client.shutdown();
        let _ = srv.join();
    }

    #[test]
    fn ephemeral_oversized_body_dropped_and_overflow_triggers_slow_close_drain() {
        let (addr_tx, addr_rx) = std_mpsc::channel();
        let srv = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                addr_tx.send(listener.local_addr().unwrap()).unwrap();
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                ws.send(Message::Text(
                    json!({
                        "type": "hello",
                        "device_id": "dev-cap",
                        "capabilities": ["ephemeral"],
                        "server_time_ms": 1_700_000_000_000u64
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
                // Oversized body (> 256 KiB) must be dropped without enqueuing or closing.
                let oversized = "x".repeat(MAX_EPHEMERAL_BODY_BYTES + 1);
                ws.send(Message::Text(
                    json!({
                        "type": "ephemeral",
                        "from": "peer-1",
                        "body": oversized
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
                // Valid frame arrives right after.
                ws.send(Message::Text(
                    json!({
                        "type": "ephemeral",
                        "from": "peer-1",
                        "body": "ok-1"
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
                // Flood past MAX_EPHEMERAL_INBOXES to trigger slow-close + needs_drain.
                for i in 0..=(MAX_EPHEMERAL_INBOXES + 2) {
                    if ws
                        .send(Message::Text(
                            json!({
                                "type": "ephemeral",
                                "from": "peer-1",
                                "body": format!("m-{i}")
                            })
                            .to_string()
                            .into(),
                        ))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            });
        });

        let addr = addr_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let client = WsClient::new(&format!("http://{addr}")).unwrap();
        client.ensure_started("tok_ovf");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut drained = false;
        while Instant::now() < deadline {
            if client.take_needs_drain() {
                drained = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(drained, "overflow should trigger needs_drain");
        // First queued frame must still be "ok-1" (not silently evicted, oversized skipped).
        let first = client.take_ephemeral().expect("first frame preserved");
        assert_eq!(first.body, "ok-1");
        client.shutdown();
        let _ = srv.join();
    }
}
