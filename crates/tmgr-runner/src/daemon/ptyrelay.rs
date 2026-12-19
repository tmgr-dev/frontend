use super::*;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::Condvar;
use tmgr_chat_relay::engine::PtyReqSink;
use tmgr_ipc::chat::{RoomKind, RoomRef};
use tmgr_ipc::pty_relay::{
    clamp_size as clamp_pty_size, decode_input, encode_raw_chunk, PtyRelayErrorCode, PtyRelayOp,
    PtyRelayReq, PtyRelayRes, MAX_RES_PAYLOAD_BYTES, MAX_TTL_MS, MAX_UNACKED, PTY_COMPRESS_ZSTD,
    PTY_MODE_RAW, PTY_RELAY_V,
};
use tmgr_spawn_auth::{PermitSenderKind, TrustStatus, TrustView};

const INBOX_MAX: usize = 64;
const MAX_PTY_STREAMS: usize = 4;
const MAX_STREAMS_PER_DEVICE: usize = 2;
const ATTACH_RATE_LIMIT_PER_MIN: usize = 20;
const RATE_WINDOW_MS: u64 = 60_000;
const PUSH_TICK: Duration = Duration::from_millis(16);
const RAW_PUSH_TICK: Duration = Duration::from_millis(10);
const MAX_RAW_CHUNK_BYTES: usize = 128 * 1024;
const STALL_RESYNC_AFTER: Duration = Duration::from_millis(500);
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PtyStreamMode {
    Screen,
    Raw {
        compress_zstd: bool,
        needs_resync: bool,
        cursor: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct StreamKey {
    device: String,
    fp: String,
    stream_id: String,
}

struct PtyStream {
    kind: PermitSenderKind,
    mode: PtyStreamMode,
    session_id: String,
    owner_id: u64,
    ready: bool,
    size: (u16, u16),
    scroll_offset: usize,
    sent_seq: u64,
    published_seq: u64,
    acked_seq: u64,
    last_version: u64,
    last_offset: usize,
    last_snap: Option<Snapshot>,
    last_state: StateKind,
    last_push: Option<Instant>,
    push_soon: bool,
    last_activity: Instant,
}

#[derive(Default)]
struct PtyStreamTable {
    streams: HashMap<StreamKey, PtyStream>,
    overflow_closed: Vec<StreamKey>,
}

struct PtyRelayState {
    table: Mutex<PtyStreamTable>,
    wake: Condvar,
    active: Arc<AtomicBool>,
    direct: Arc<pty_direct::DirectWsHub>,
}

impl PtyRelayState {
    #[cfg(test)]
    fn new() -> Self {
        Self::with_direct(pty_direct::DirectWsHub::disabled())
    }

    fn with_direct(direct: Arc<pty_direct::DirectWsHub>) -> Self {
        Self {
            table: Mutex::new(PtyStreamTable::default()),
            wake: Condvar::new(),
            active: Arc::new(AtomicBool::new(false)),
            direct,
        }
    }

    fn sync_active(&self, tbl: &PtyStreamTable) {
        self.active
            .store(!tbl.streams.is_empty(), Ordering::Relaxed);
    }

    fn notify(&self) {
        self.wake.notify_all();
    }
}

struct Item {
    device: String,
    fp: String,
    kind: PermitSenderKind,
    payload: Value,
}

pub(super) struct PtyReqInbox {
    tx: SyncSender<Item>,
    state: Arc<PtyRelayState>,
}

impl PtyReqSink for PtyReqInbox {
    fn deliver_pty_req(
        &self,
        from_device: &str,
        from_fp: &str,
        kind: PermitSenderKind,
        _msg_id: &str,
        payload: Value,
    ) {
        let sid = payload
            .get("stream_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if self
            .tx
            .try_send(Item {
                device: from_device.to_owned(),
                fp: from_fp.to_owned(),
                kind,
                payload,
            })
            .is_err()
        {
            if let Some(stream_id) = sid {
                let key = StreamKey {
                    device: from_device.to_owned(),
                    fp: from_fp.to_owned(),
                    stream_id,
                };
                let mut tbl = lock(&self.state.table);
                if tbl.streams.remove(&key).is_some() {
                    tbl.overflow_closed.push(key);
                    self.state.sync_active(&tbl);
                }
                drop(tbl);
                self.state.notify();
            }
        }
    }
}

fn state_kind_str(kind: StateKind) -> &'static str {
    match kind {
        StateKind::Starting => "starting",
        StateKind::Working => "working",
        StateKind::Waiting => "waiting",
        StateKind::Blocked => "blocked",
        StateKind::Exited => "exited",
    }
}

impl Runner {
    pub(super) fn start_pty_relay_intake(self: &Arc<Self>) -> (Arc<PtyReqInbox>, Arc<AtomicBool>) {
        let (tx, rx) = mpsc::sync_channel::<Item>(INBOX_MAX);
        let rt_direct = self.clone();
        let rt_stop = self.clone();
        let direct = pty_direct::DirectWsHub::start(
            Arc::new(move || rt_stop.stop.load(Ordering::SeqCst)),
            Arc::new(move |from_device, expected_fp, expected_stream_id, body| {
                rt_direct.chat.receive_direct_ephemeral(
                    from_device,
                    expected_fp,
                    expected_stream_id,
                    body,
                )
            }),
        );
        let state = Arc::new(PtyRelayState::with_direct(direct));
        let active = state.active.clone();

        let rt_intake = self.clone();
        let state_intake = state.clone();
        let _ = thread::Builder::new()
            .name("pty-relay-intake".into())
            .spawn(move || {
                let mut attach_rates: HashMap<String, VecDeque<u64>> = HashMap::new();
                while !rt_intake.stop.load(Ordering::SeqCst) {
                    match rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(item) => rt_intake.process_pty_relay_req(
                            &state_intake,
                            &item,
                            &mut attach_rates,
                            now_ms(),
                        ),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
                state_intake.notify();
            });

        let rt_push = self.clone();
        let state_push = state.clone();
        let _ = thread::Builder::new()
            .name("pty-relay-pusher".into())
            .spawn(move || {
                rt_push.run_pty_relay_pusher(&state_push);
            });

        (Arc::new(PtyReqInbox { tx, state }), active)
    }

    /// Strict trust boundary: remote agent PTY is allowed ONLY for a paired, trusted,
    /// non-revoked owner Desktop or Mobile device (never terminal, runner, or unpinned).
    fn authorize_pty_sender(&self, device: &str, fp: &str, kind: PermitSenderKind) -> bool {
        if !matches!(kind, PermitSenderKind::Desktop | PermitSenderKind::Mobile) {
            return false;
        }
        let Some((auth, _)) = self.permit_ids() else {
            return false;
        };
        if auth.trust_view().status(device, fp) != TrustStatus::Trusted {
            return false;
        }
        auth.permit_sender_kind(device, fp) == Some(kind)
    }

    fn eligible_pty_session(
        &self,
        room: &RoomRef,
    ) -> Result<Arc<Session>, (PtyRelayErrorCode, &'static str)> {
        if room.machine != self.chat.machine() {
            return Err((
                PtyRelayErrorCode::Forbidden,
                "room belongs to another machine",
            ));
        }
        let session = match room.kind {
            RoomKind::Manager => {
                let Some(session) = self.live_manager() else {
                    return Err((
                        PtyRelayErrorCode::NotFound,
                        "No running manager session on this machine.",
                    ));
                };
                if let Some(requested_id) = room.session.as_deref() {
                    if requested_id != session.id {
                        return Err((
                            PtyRelayErrorCode::NotFound,
                            "No running manager session on this machine.",
                        ));
                    }
                }
                session
            }
            RoomKind::Session => {
                let Some(session_id) = room.session.as_deref() else {
                    return Err((PtyRelayErrorCode::Invalid, "missing session id"));
                };
                let Some(session) = self.session(session_id) else {
                    return Err((PtyRelayErrorCode::NotFound, "session not found"));
                };
                if session.info().manager {
                    return Err((
                        PtyRelayErrorCode::Forbidden,
                        "manager session cannot be attached remotely",
                    ));
                }
                session
            }
        };
        let info = session.info();
        if info.kind == Some(SessionKind::Shell) {
            return Err((
                PtyRelayErrorCode::Forbidden,
                "shell sessions cannot be attached over agent PTY relay",
            ));
        }
        if info.origin.is_some() {
            return Err((
                PtyRelayErrorCode::Forbidden,
                "link sessions cannot be attached remotely",
            ));
        }
        if info.profile.is_none() {
            return Err((
                PtyRelayErrorCode::Forbidden,
                "only agent sessions can be attached remotely",
            ));
        }
        if session.is_exited() {
            return Err((PtyRelayErrorCode::Forbidden, "session has exited"));
        }
        Ok(session)
    }

    fn send_pty_reply(
        &self,
        state: &PtyRelayState,
        device: &str,
        fp: &str,
        reply: &PtyRelayRes,
    ) -> bool {
        let Ok(val) = serde_json::to_value(reply) else {
            return false;
        };
        if serde_json::to_vec(&val).map_or(true, |v| v.len() > MAX_RES_PAYLOAD_BYTES) {
            return false;
        }
        let sid = reply.stream_id();
        if state.direct.has_active_conn(sid, device, fp) {
            match self.chat.seal_pty_res_direct(device, fp, &val) {
                Ok(sealed) => {
                    if state.direct.try_send_sealed(sid, device, fp, &sealed) {
                        return true;
                    }
                }
                Err(_) => {
                    state.direct.drop_active_conn(sid, device, fp);
                }
            }
        }
        if let Err(e) = self.chat.send_pty_res(device, fp, &val) {
            log(&format!("pty relay: response delivery failed: {e}"));
            return false;
        }
        true
    }

    fn process_pty_relay_req(
        self: &Arc<Self>,
        state: &PtyRelayState,
        item: &Item,
        attach_rates: &mut HashMap<String, VecDeque<u64>>,
        now: u64,
    ) {
        let Ok(req) = serde_json::from_value::<PtyRelayReq>(item.payload.clone()) else {
            return;
        };
        if req.validate().is_err() {
            return;
        }

        let key = StreamKey {
            device: item.device.clone(),
            fp: item.fp.clone(),
            stream_id: req.stream_id.clone(),
        };

        if req.op == PtyRelayOp::Detach {
            let mut tbl = lock(&state.table);
            tbl.streams.remove(&key);
            state.sync_active(&tbl);
            drop(tbl);
            state.direct.drop_stream(&req.stream_id);
            return;
        }

        if !self.authorize_pty_sender(&item.device, &item.fp, item.kind) {
            let mut tbl = lock(&state.table);
            tbl.streams.remove(&key);
            state.sync_active(&tbl);
            drop(tbl);
            state.direct.drop_stream(&req.stream_id);
            let reply = PtyRelayRes::err(
                &req.stream_id,
                PtyRelayErrorCode::Forbidden,
                "sender is not an authorized owner desktop or mobile device",
            );
            self.send_pty_reply(state, &item.device, &item.fp, &reply);
            return;
        }

        match req.op {
            PtyRelayOp::Attach => {
                let exp_ms = req.exp_ms.unwrap_or(0);
                if now > exp_ms || exp_ms > now.saturating_add(MAX_TTL_MS) {
                    let reply = PtyRelayRes::err(
                        &req.stream_id,
                        PtyRelayErrorCode::Expired,
                        "pty attach request expired or exceeds max ttl",
                    );
                    self.send_pty_reply(state, &item.device, &item.fp, &reply);
                    return;
                }
                let bucket = attach_rates.entry(item.device.clone()).or_default();
                while bucket
                    .front()
                    .is_some_and(|t| now.saturating_sub(*t) >= RATE_WINDOW_MS)
                {
                    bucket.pop_front();
                }
                if bucket.len() >= ATTACH_RATE_LIMIT_PER_MIN {
                    let reply = PtyRelayRes::err(
                        &req.stream_id,
                        PtyRelayErrorCode::Limit,
                        "too many pty attach requests; try again shortly",
                    );
                    self.send_pty_reply(state, &item.device, &item.fp, &reply);
                    return;
                }
                bucket.push_back(now);

                let Some(room) = req.room.as_ref() else {
                    return;
                };
                let session = match self.eligible_pty_session(room) {
                    Ok(s) => s,
                    Err((code, msg)) => {
                        let reply = PtyRelayRes::err(&req.stream_id, code, msg);
                        self.send_pty_reply(state, &item.device, &item.fp, &reply);
                        return;
                    }
                };
                let info = session.info();
                let (cols, rows) = clamp_pty_size(req.cols.unwrap_or(80), req.rows.unwrap_or(24));
                let owner_id = self.next_conn.fetch_add(1, Ordering::SeqCst);
                let stream_mode = if req.mode.as_deref() == Some(PTY_MODE_RAW) {
                    PtyStreamMode::Raw {
                        compress_zstd: req.compress.as_deref() == Some(PTY_COMPRESS_ZSTD),
                        needs_resync: true,
                        cursor: 0,
                    }
                } else {
                    PtyStreamMode::Screen
                };

                let replaced_keys: Vec<StreamKey>;
                {
                    let mut tbl = lock(&state.table);
                    replaced_keys = tbl
                        .streams
                        .iter()
                        .filter(|(_, v)| v.session_id == info.id)
                        .map(|(k, _)| k.clone())
                        .collect();
                    let prospective_total = tbl.streams.len().saturating_sub(replaced_keys.len());
                    let prospective_per_device = tbl
                        .streams
                        .keys()
                        .filter(|k| {
                            k.device == item.device && k.fp == item.fp && !replaced_keys.contains(k)
                        })
                        .count();
                    if prospective_total >= MAX_PTY_STREAMS
                        || prospective_per_device >= MAX_STREAMS_PER_DEVICE
                    {
                        drop(tbl);
                        let reply = PtyRelayRes::err(
                            &req.stream_id,
                            PtyRelayErrorCode::Limit,
                            "too many active remote PTY sessions",
                        );
                        self.send_pty_reply(state, &item.device, &item.fp, &reply);
                        return;
                    }
                    for old_key in &replaced_keys {
                        tbl.streams.remove(old_key);
                    }
                    tbl.streams.insert(
                        key.clone(),
                        PtyStream {
                            kind: item.kind,
                            mode: stream_mode,
                            session_id: info.id.clone(),
                            owner_id,
                            ready: false,
                            size: (cols, rows),
                            scroll_offset: 0,
                            sent_seq: 0,
                            published_seq: 0,
                            acked_seq: 0,
                            last_version: 0,
                            last_offset: 0,
                            last_snap: None,
                            last_state: info.state.kind,
                            last_push: None,
                            push_soon: false,
                            last_activity: Instant::now(),
                        },
                    );
                    state.sync_active(&tbl);
                }

                for old_key in replaced_keys {
                    state.direct.drop_stream(&old_key.stream_id);
                    let closed = PtyRelayRes::Closed {
                        v: PTY_RELAY_V,
                        stream_id: old_key.stream_id,
                        reason: "replaced".into(),
                    };
                    self.send_pty_reply(state, &old_key.device, &old_key.fp, &closed);
                }

                session.resize(cols, rows, Some(owner_id));
                let direct = state
                    .direct
                    .mint_hint(&req.stream_id, &item.device, &item.fp, now);
                let attached = PtyRelayRes::Attached {
                    v: PTY_RELAY_V,
                    stream_id: req.stream_id.clone(),
                    session: info.id,
                    name: info.name,
                    state: state_kind_str(info.state.kind).into(),
                    task: info.task,
                    direct,
                };
                if self.send_pty_reply(state, &item.device, &item.fp, &attached) {
                    let mut tbl = lock(&state.table);
                    if let Some(stream) = tbl.streams.get_mut(&key) {
                        if stream.owner_id == owner_id {
                            stream.ready = true;
                        }
                    }
                    drop(tbl);
                    state.notify();
                } else {
                    state.direct.drop_stream(&req.stream_id);
                    let mut tbl = lock(&state.table);
                    if tbl
                        .streams
                        .get(&key)
                        .is_some_and(|s| s.owner_id == owner_id)
                    {
                        tbl.streams.remove(&key);
                        state.sync_active(&tbl);
                    }
                }
            }
            PtyRelayOp::Input => {
                let Ok(bytes) = req
                    .data_b64
                    .as_deref()
                    .ok_or_else(|| "missing input".to_owned())
                    .and_then(decode_input)
                else {
                    return;
                };
                let (session_id, owner_id, size) = {
                    let mut tbl = lock(&state.table);
                    let Some(stream) = tbl.streams.get_mut(&key) else {
                        drop(tbl);
                        let reply = PtyRelayRes::err(
                            &req.stream_id,
                            PtyRelayErrorCode::NotAttached,
                            "pty stream is not attached",
                        );
                        self.send_pty_reply(state, &item.device, &item.fp, &reply);
                        return;
                    };
                    stream.last_activity = Instant::now();
                    stream.push_soon = true;
                    (stream.session_id.clone(), stream.owner_id, stream.size)
                };
                let Some(session) = self.session(&session_id) else {
                    let mut tbl = lock(&state.table);
                    tbl.streams.remove(&key);
                    state.sync_active(&tbl);
                    drop(tbl);
                    state.direct.drop_stream(&req.stream_id);
                    self.send_pty_reply(
                        state,
                        &item.device,
                        &item.fp,
                        &PtyRelayRes::Closed {
                            v: PTY_RELAY_V,
                            stream_id: req.stream_id,
                            reason: "session not found".into(),
                        },
                    );
                    return;
                };
                if session.is_exited() {
                    let mut tbl = lock(&state.table);
                    tbl.streams.remove(&key);
                    state.sync_active(&tbl);
                    drop(tbl);
                    state.direct.drop_stream(&req.stream_id);
                    self.send_pty_reply(
                        state,
                        &item.device,
                        &item.fp,
                        &PtyRelayRes::Closed {
                            v: PTY_RELAY_V,
                            stream_id: req.stream_id,
                            reason: "session exited".into(),
                        },
                    );
                    return;
                }
                if lock(&session.inner).size_owner != Some(owner_id) {
                    session.resize(size.0, size.1, Some(owner_id));
                }
                session.note_input_from(chat_api::REMOTE_CLIENT);
                session.wait_input_room(bytes.len());
                let _ = session.input(&bytes);
                state.notify();
            }
            PtyRelayOp::Resize => {
                let (cols, rows) = clamp_pty_size(req.cols.unwrap_or(80), req.rows.unwrap_or(24));
                let (session_id, owner_id) = {
                    let mut tbl = lock(&state.table);
                    let Some(stream) = tbl.streams.get_mut(&key) else {
                        drop(tbl);
                        let reply = PtyRelayRes::err(
                            &req.stream_id,
                            PtyRelayErrorCode::NotAttached,
                            "pty stream is not attached",
                        );
                        self.send_pty_reply(state, &item.device, &item.fp, &reply);
                        return;
                    };
                    stream.last_activity = Instant::now();
                    stream.size = (cols, rows);
                    stream.last_snap = None;
                    (stream.session_id.clone(), stream.owner_id)
                };
                if let Some(session) = self.session(&session_id) {
                    session.resize(cols, rows, Some(owner_id));
                }
                state.notify();
            }
            PtyRelayOp::Scroll => {
                let offset = req.offset.unwrap_or(0) as usize;
                let found = {
                    let mut tbl = lock(&state.table);
                    if let Some(stream) = tbl.streams.get_mut(&key) {
                        stream.last_activity = Instant::now();
                        stream.scroll_offset = offset;
                        true
                    } else {
                        false
                    }
                };
                if !found {
                    let reply = PtyRelayRes::err(
                        &req.stream_id,
                        PtyRelayErrorCode::NotAttached,
                        "pty stream is not attached",
                    );
                    self.send_pty_reply(state, &item.device, &item.fp, &reply);
                    return;
                }
                state.notify();
            }
            PtyRelayOp::Ack => {
                let seq = req.seq.unwrap_or(0);
                let keepalive_state: Option<StateKind> = {
                    let mut tbl = lock(&state.table);
                    let Some(stream) = tbl.streams.get_mut(&key) else {
                        drop(tbl);
                        let reply = PtyRelayRes::err(
                            &req.stream_id,
                            PtyRelayErrorCode::NotAttached,
                            "pty stream is not attached",
                        );
                        self.send_pty_reply(state, &item.device, &item.fp, &reply);
                        return;
                    };
                    stream.last_activity = Instant::now();
                    stream.acked_seq = stream.acked_seq.max(seq.min(stream.published_seq));
                    let idle_pong = stream
                        .last_push
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(20));
                    if idle_pong {
                        stream.last_push = Some(Instant::now());
                        Some(
                            self.session(&stream.session_id)
                                .map_or(stream.last_state, |s| s.state().kind),
                        )
                    } else {
                        None
                    }
                };
                if let Some(st) = keepalive_state {
                    self.send_pty_reply(
                        state,
                        &item.device,
                        &item.fp,
                        &PtyRelayRes::State {
                            v: PTY_RELAY_V,
                            stream_id: req.stream_id,
                            state: state_kind_str(st).into(),
                        },
                    );
                }
                state.notify();
            }
            PtyRelayOp::Detach => unreachable!("handled above"),
        }
    }

    fn run_pty_relay_pusher(self: &Arc<Self>, state: &PtyRelayState) {
        while !self.stop.load(Ordering::SeqCst) {
            let empty = {
                let mut tbl = lock(&state.table);
                while tbl.streams.is_empty()
                    && tbl.overflow_closed.is_empty()
                    && !self.stop.load(Ordering::SeqCst)
                {
                    let (next, _) = state
                        .wake
                        .wait_timeout(tbl, Duration::from_secs(1))
                        .unwrap_or_else(|p| p.into_inner());
                    tbl = next;
                }
                tbl.streams.is_empty() && tbl.overflow_closed.is_empty()
            };
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            if empty {
                continue;
            }
            self.pump_pty_streams_once(state);
            let tbl = lock(&state.table);
            if !tbl.streams.is_empty() && !self.stop.load(Ordering::SeqCst) {
                let tick = if tbl
                    .streams
                    .values()
                    .any(|s| matches!(s.mode, PtyStreamMode::Raw { .. }))
                {
                    RAW_PUSH_TICK
                } else {
                    PUSH_TICK
                };
                let _ = state
                    .wake
                    .wait_timeout(tbl, tick)
                    .unwrap_or_else(|p| p.into_inner());
            }
        }
        let closing: Vec<StreamKey> = {
            let mut tbl = lock(&state.table);
            let keys: Vec<StreamKey> = tbl.streams.keys().cloned().collect();
            tbl.streams.clear();
            state.sync_active(&tbl);
            keys
        };
        for key in closing {
            state.direct.drop_stream(&key.stream_id);
            let _ = self.send_pty_reply(
                state,
                &key.device,
                &key.fp,
                &PtyRelayRes::Closed {
                    v: PTY_RELAY_V,
                    stream_id: key.stream_id,
                    reason: "runner stopping".into(),
                },
            );
        }
    }

    fn pump_pty_streams_once(&self, state: &PtyRelayState) {
        enum BatchKind {
            Screen {
                snap_version: u64,
                offset: usize,
                snap: Snapshot,
            },
            Raw {
                new_cursor: u64,
            },
        }
        struct PendingBatch {
            key: StreamKey,
            owner_id: u64,
            kind: BatchKind,
            frames: Vec<(u64, PtyRelayRes)>,
        }
        let mut outbound: Vec<(String, String, PtyRelayRes)> = Vec::new();
        let mut dropped_streams: Vec<String> = Vec::new();
        let mut batches: Vec<PendingBatch> = Vec::new();
        {
            let mut tbl = lock(&state.table);
            for key in tbl.overflow_closed.drain(..) {
                dropped_streams.push(key.stream_id.clone());
                outbound.push((
                    key.device,
                    key.fp,
                    PtyRelayRes::Closed {
                        v: PTY_RELAY_V,
                        stream_id: key.stream_id,
                        reason: "input buffer overflow".into(),
                    },
                ));
            }
            let keys: Vec<StreamKey> = tbl.streams.keys().cloned().collect();
            for key in keys {
                let Some(stream) = tbl.streams.get_mut(&key) else {
                    continue;
                };
                if !stream.ready {
                    continue;
                }
                if !self.authorize_pty_sender(&key.device, &key.fp, stream.kind) {
                    tbl.streams.remove(&key);
                    dropped_streams.push(key.stream_id.clone());
                    outbound.push((
                        key.device,
                        key.fp,
                        PtyRelayRes::Closed {
                            v: PTY_RELAY_V,
                            stream_id: key.stream_id,
                            reason: "forbidden".into(),
                        },
                    ));
                    continue;
                }
                if stream.last_activity.elapsed() > IDLE_TIMEOUT {
                    tbl.streams.remove(&key);
                    dropped_streams.push(key.stream_id.clone());
                    outbound.push((
                        key.device,
                        key.fp,
                        PtyRelayRes::Closed {
                            v: PTY_RELAY_V,
                            stream_id: key.stream_id,
                            reason: "idle timeout".into(),
                        },
                    ));
                    continue;
                }
                let Some(session) = self.session(&stream.session_id) else {
                    tbl.streams.remove(&key);
                    dropped_streams.push(key.stream_id.clone());
                    outbound.push((
                        key.device,
                        key.fp,
                        PtyRelayRes::Closed {
                            v: PTY_RELAY_V,
                            stream_id: key.stream_id,
                            reason: "session not found".into(),
                        },
                    ));
                    continue;
                };
                let cur_state = session.state().kind;
                if cur_state != stream.last_state {
                    stream.last_state = cur_state;
                    outbound.push((
                        key.device.clone(),
                        key.fp.clone(),
                        PtyRelayRes::State {
                            v: PTY_RELAY_V,
                            stream_id: key.stream_id.clone(),
                            state: state_kind_str(cur_state).into(),
                        },
                    ));
                }
                if session.is_exited() {
                    tbl.streams.remove(&key);
                    dropped_streams.push(key.stream_id.clone());
                    outbound.push((
                        key.device,
                        key.fp,
                        PtyRelayRes::Closed {
                            v: PTY_RELAY_V,
                            stream_id: key.stream_id,
                            reason: "session exited".into(),
                        },
                    ));
                    continue;
                }
                let remaining =
                    MAX_UNACKED.saturating_sub(stream.sent_seq.saturating_sub(stream.acked_seq));
                let stall_resync = remaining == 0
                    && stream
                        .last_push
                        .is_some_and(|t| t.elapsed() >= STALL_RESYNC_AFTER);
                if remaining == 0 && !stall_resync {
                    continue;
                }

                if let PtyStreamMode::Raw {
                    compress_zstd,
                    mut needs_resync,
                    cursor,
                } = stream.mode
                {
                    if state.direct.take_disconnected(&key.stream_id) {
                        needs_resync = true;
                        stream.mode = PtyStreamMode::Raw {
                            compress_zstd,
                            needs_resync: true,
                            cursor,
                        };
                    }
                    let (bytes, new_cursor) = if needs_resync || stall_resync {
                        let (snap_bytes, head) = session.raw_vt_resync_snapshot();
                        if snap_bytes.is_empty() {
                            stream.mode = PtyStreamMode::Raw {
                                compress_zstd,
                                needs_resync: false,
                                cursor: head,
                            };
                            continue;
                        }
                        (snap_bytes, head)
                    } else {
                        let ready_tick = stream.push_soon
                            || stall_resync
                            || stream
                                .last_push
                                .is_none_or(|t| t.elapsed() >= RAW_PUSH_TICK);
                        if !ready_tick {
                            continue;
                        }
                        match session.raw_vt_since(cursor) {
                            pty_direct::RawRead::UpToDate => continue,
                            pty_direct::RawRead::Bytes { data, next_cursor } => (data, next_cursor),
                            pty_direct::RawRead::Underrun { next_cursor } => {
                                let (snap_bytes, head) = session.raw_vt_resync_snapshot();
                                if snap_bytes.is_empty() {
                                    stream.mode = PtyStreamMode::Raw {
                                        compress_zstd,
                                        needs_resync: false,
                                        cursor: head.max(next_cursor),
                                    };
                                    continue;
                                }
                                (snap_bytes, head)
                            }
                        }
                    };
                    let chunks: Vec<&[u8]> = bytes.chunks(MAX_RAW_CHUNK_BYTES).collect();
                    if !stall_resync && (chunks.len() as u64) > remaining {
                        continue;
                    }
                    let mut frames = Vec::with_capacity(chunks.len());
                    let mut seq_cursor = stream.sent_seq;
                    let mut oversized = false;
                    for chunk in chunks {
                        seq_cursor += 1;
                        let (codec, data_b64) = encode_raw_chunk(chunk, compress_zstd);
                        let msg = PtyRelayRes::Raw {
                            v: PTY_RELAY_V,
                            stream_id: key.stream_id.clone(),
                            seq: seq_cursor,
                            codec,
                            data_b64,
                        };
                        if serde_json::to_vec(&msg)
                            .map_or(true, |v| v.len() > MAX_RES_PAYLOAD_BYTES)
                        {
                            oversized = true;
                            break;
                        }
                        frames.push((seq_cursor, msg));
                    }
                    if oversized {
                        tbl.streams.remove(&key);
                        dropped_streams.push(key.stream_id.clone());
                        outbound.push((
                            key.device,
                            key.fp,
                            PtyRelayRes::Closed {
                                v: PTY_RELAY_V,
                                stream_id: key.stream_id,
                                reason: "terminal frame too large".into(),
                            },
                        ));
                        continue;
                    }
                    if frames.is_empty() {
                        continue;
                    }
                    stream.published_seq = seq_cursor;
                    batches.push(PendingBatch {
                        key,
                        owner_id: stream.owner_id,
                        kind: BatchKind::Raw { new_cursor },
                        frames,
                    });
                    continue;
                }

                let offset = stream.scroll_offset;
                let version = session.version.load(Ordering::SeqCst);
                let need_push = stream.last_snap.is_none()
                    || ((version != stream.last_version || offset != stream.last_offset)
                        && (stream.push_soon
                            || stall_resync
                            || stream.last_push.is_none_or(|t| t.elapsed() >= PUSH_TICK)));
                if !need_push {
                    continue;
                }
                let Some((snap_version, snap)) = session.snapshot_if_ready(offset, Instant::now())
                else {
                    continue;
                };
                let prev_snap = if stall_resync {
                    None
                } else {
                    stream.last_snap.as_ref()
                };
                let pushes = screen_pushes(&stream.session_id, prev_snap, &snap);
                if pushes.is_empty() {
                    continue;
                }
                if (pushes.len() as u64) > MAX_UNACKED {
                    tbl.streams.remove(&key);
                    dropped_streams.push(key.stream_id.clone());
                    outbound.push((
                        key.device,
                        key.fp,
                        PtyRelayRes::Closed {
                            v: PTY_RELAY_V,
                            stream_id: key.stream_id,
                            reason: "terminal frame too large".into(),
                        },
                    ));
                    continue;
                }
                if !stall_resync && (pushes.len() as u64) > remaining {
                    continue;
                }
                let mut frames = Vec::with_capacity(pushes.len());
                let mut seq_cursor = stream.sent_seq;
                let mut oversized = false;
                for push in pushes {
                    seq_cursor += 1;
                    let msg = PtyRelayRes::Screen {
                        v: PTY_RELAY_V,
                        stream_id: key.stream_id.clone(),
                        seq: seq_cursor,
                        push: to_json(&push),
                    };
                    if serde_json::to_vec(&msg).map_or(true, |v| v.len() > MAX_RES_PAYLOAD_BYTES) {
                        oversized = true;
                        break;
                    }
                    frames.push((seq_cursor, msg));
                }
                if oversized {
                    tbl.streams.remove(&key);
                    dropped_streams.push(key.stream_id.clone());
                    outbound.push((
                        key.device,
                        key.fp,
                        PtyRelayRes::Closed {
                            v: PTY_RELAY_V,
                            stream_id: key.stream_id,
                            reason: "terminal frame too large".into(),
                        },
                    ));
                    continue;
                }
                if frames.is_empty() {
                    continue;
                }
                stream.published_seq = seq_cursor;
                batches.push(PendingBatch {
                    key,
                    owner_id: stream.owner_id,
                    kind: BatchKind::Screen {
                        snap_version,
                        offset,
                        snap,
                    },
                    frames,
                });
            }
            state.sync_active(&tbl);
        }

        for sid in dropped_streams {
            state.direct.drop_stream(&sid);
        }

        for (device, fp, reply) in outbound {
            self.send_pty_reply(state, &device, &fp, &reply);
        }

        for batch in batches {
            let mut last_sent_seq = None;
            let mut all_ok = true;
            for (seq, msg) in batch.frames {
                if self.send_pty_reply(state, &batch.key.device, &batch.key.fp, &msg) {
                    last_sent_seq = Some(seq);
                } else {
                    all_ok = false;
                    break;
                }
            }
            let mut tbl = lock(&state.table);
            if let Some(stream) = tbl.streams.get_mut(&batch.key) {
                if stream.owner_id == batch.owner_id {
                    if let Some(seq) = last_sent_seq {
                        stream.sent_seq = seq;
                    }
                    stream.published_seq = stream.sent_seq;
                    stream.acked_seq = stream.acked_seq.min(stream.sent_seq);
                    match batch.kind {
                        BatchKind::Screen {
                            snap_version,
                            offset,
                            snap,
                        } => {
                            if all_ok {
                                stream.last_version = snap_version;
                                stream.last_offset = offset;
                                stream.last_snap = Some(snap);
                                stream.last_push = Some(Instant::now());
                                stream.push_soon = false;
                            } else if last_sent_seq.is_some() {
                                // Partial batch sent; force a full resync snapshot on next tick.
                                stream.last_snap = None;
                            }
                        }
                        BatchKind::Raw { new_cursor } => {
                            if all_ok {
                                if let PtyStreamMode::Raw { compress_zstd, .. } = stream.mode {
                                    stream.mode = PtyStreamMode::Raw {
                                        compress_zstd,
                                        needs_resync: false,
                                        cursor: new_cursor,
                                    };
                                }
                                stream.last_push = Some(Instant::now());
                                stream.push_soon = false;
                            } else if last_sent_seq.is_some() {
                                if let PtyStreamMode::Raw {
                                    compress_zstd,
                                    cursor,
                                    ..
                                } = stream.mode
                                {
                                    stream.mode = PtyStreamMode::Raw {
                                        compress_zstd,
                                        needs_resync: true,
                                        cursor,
                                    };
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::manager::tests::{add_meta, runner};
    use serde_json::json;
    use tmgr_ipc::pty_relay::{encode_input, new_stream_id};

    struct Gate(Mutex<TrustStatus>, Option<PermitSenderKind>);

    impl crate::spawnauth::TrustSource for Gate {
        fn status(&self, _: &str, _: &str) -> TrustStatus {
            *lock(&self.0)
        }

        fn permit_sender_kind(&self, _: &str, _: &str) -> Option<PermitSenderKind> {
            (*lock(&self.0) == TrustStatus::Trusted)
                .then_some(self.1)
                .flatten()
        }
    }

    fn setup_runner_with_auth(
        status: TrustStatus,
        kind: Option<PermitSenderKind>,
    ) -> (tempfile::TempDir, Arc<Runner>, Arc<Mutex<Vec<Value>>>) {
        let dir = tempfile::Builder::new()
            .prefix("ptyr")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(dir.path());
        let identity = crate::spawnauth::Identity::new(
            "00000000-0000-4000-8000-0000000000aa",
            rt.chat.machine(),
            &"b".repeat(64),
        )
        .unwrap();
        let gate = Arc::new(Gate(Mutex::new(status), kind));
        let auth = Arc::new(
            crate::spawnauth::SpawnAuth::open(&dir.path().join("sa"), identity, gate).unwrap(),
        );
        *lock(&rt.spawn_gate.fixed) = Some(auth);
        let sent = Arc::new(Mutex::new(Vec::<Value>::new()));
        let sent_sink = sent.clone();
        rt.chat.set_pty_res_sink(Some(Arc::new(move |_d, _fp, v| {
            lock(&sent_sink).push(v.clone());
            Ok(())
        })));
        (dir, rt, sent)
    }

    #[test]
    fn unauthorized_or_untrusted_sender_is_rejected() {
        let (_d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Revoked, Some(PermitSenderKind::Desktop));
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef {
            kind: RoomKind::Session,
            machine: rt.chat.machine().to_owned(),
            session: Some("sess-1".into()),
        };
        let req = PtyRelayReq::attach(&sid, room, 80, 24, now_ms() + 10_000);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        let replies = lock(&sent);
        assert_eq!(replies.len(), 1);
        let res: PtyRelayRes = serde_json::from_value(replies[0].clone()).unwrap();
        assert!(matches!(
            res,
            PtyRelayRes::Error {
                error: tmgr_ipc::pty_relay::PtyRelayError {
                    code: PtyRelayErrorCode::Forbidden,
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn mismatched_sender_kind_is_rejected() {
        let (_d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Mobile));
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef {
            kind: RoomKind::Session,
            machine: rt.chat.machine().to_owned(),
            session: Some("sess-1".into()),
        };
        let req = PtyRelayReq::attach(&sid, room, 80, 24, now_ms() + 10_000);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        let replies = lock(&sent);
        assert_eq!(replies.len(), 1);
        let res: PtyRelayRes = serde_json::from_value(replies[0].clone()).unwrap();
        assert!(matches!(
            res,
            PtyRelayRes::Error {
                error: tmgr_ipc::pty_relay::PtyRelayError {
                    code: PtyRelayErrorCode::Forbidden,
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn missing_session_returns_not_found() {
        let (_d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef {
            kind: RoomKind::Session,
            machine: rt.chat.machine().to_owned(),
            session: Some("does-not-exist".into()),
        };
        let req = PtyRelayReq::attach(&sid, room, 80, 24, now_ms() + 10_000);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        let replies = lock(&sent);
        assert_eq!(replies.len(), 1);
        let res: PtyRelayRes = serde_json::from_value(replies[0].clone()).unwrap();
        assert!(matches!(
            res,
            PtyRelayRes::Error {
                error: tmgr_ipc::pty_relay::PtyRelayError {
                    code: PtyRelayErrorCode::NotFound,
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn manager_shell_link_and_exited_sessions_are_refused() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "s_mgr",
            json!({"manager": true, "profile": "claude-code"}),
        );
        add_meta(
            &rt,
            d.path(),
            "s_shell",
            json!({"kind": "shell", "profile": "claude-code"}),
        );
        add_meta(
            &rt,
            d.path(),
            "s_link",
            json!({"origin": {"link": "mac1", "generation": 1}, "profile": "claude-code"}),
        );
        add_meta(
            &rt,
            d.path(),
            "s_plain",
            json!({"name": "no-profile", "profile": null}),
        );
        add_meta(
            &rt,
            d.path(),
            "s_exited",
            json!({"name": "old", "profile": "claude-code"}),
        );
        lock(&rt.session("s_exited").unwrap().inner).fixed = Some(State {
            kind: StateKind::Exited,
            since_ms: 0,
            detail: None,
            exit_code: Some(0),
        });
        let state = PtyRelayState::new();
        for sid_name in ["s_mgr", "s_shell", "s_link", "s_plain", "s_exited"] {
            let stream_id = new_stream_id();
            let room = RoomRef::session(rt.chat.machine(), sid_name);
            let req = PtyRelayReq::attach(&stream_id, room, 80, 24, now_ms() + 10_000);
            let item = Item {
                device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
                fp: "a".repeat(64),
                kind: PermitSenderKind::Desktop,
                payload: serde_json::to_value(&req).unwrap(),
            };
            rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
            let replies = lock(&sent);
            let res: PtyRelayRes = serde_json::from_value(replies.last().unwrap().clone()).unwrap();
            assert!(
                matches!(
                    res,
                    PtyRelayRes::Error {
                        error: tmgr_ipc::pty_relay::PtyRelayError {
                            code: PtyRelayErrorCode::Forbidden,
                            ..
                        },
                        ..
                    }
                ),
                "expected Forbidden for {sid_name}, got {res:?}"
            );
        }
    }

    #[test]
    fn expired_attach_is_rejected() {
        let (_d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Mobile));
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef {
            kind: RoomKind::Session,
            machine: rt.chat.machine().to_owned(),
            session: Some("sess-1".into()),
        };
        let now = now_ms();
        let req = PtyRelayReq::attach(&sid, room, 80, 24, now.saturating_sub(1));
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Mobile,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now);
        let replies = lock(&sent);
        assert_eq!(replies.len(), 1);
        let res: PtyRelayRes = serde_json::from_value(replies[0].clone()).unwrap();
        assert!(matches!(
            res,
            PtyRelayRes::Error {
                error: tmgr_ipc::pty_relay::PtyRelayError {
                    code: PtyRelayErrorCode::Expired,
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn input_without_attach_returns_not_attached() {
        let (_d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let req = PtyRelayReq::input(&sid, encode_input(b"hi").unwrap());
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        let replies = lock(&sent);
        assert_eq!(replies.len(), 1);
        let res: PtyRelayRes = serde_json::from_value(replies[0].clone()).unwrap();
        assert!(matches!(
            res,
            PtyRelayRes::Error {
                error: tmgr_ipc::pty_relay::PtyRelayError {
                    code: PtyRelayErrorCode::NotAttached,
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn unknown_ack_resize_scroll_return_not_attached() {
        let (_d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        for req in [
            PtyRelayReq::ack(&sid, 1),
            PtyRelayReq::resize(&sid, 100, 30),
            PtyRelayReq::scroll(&sid, 5),
        ] {
            let item = Item {
                device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
                fp: "a".repeat(64),
                kind: PermitSenderKind::Desktop,
                payload: serde_json::to_value(&req).unwrap(),
            };
            rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        }
        let replies = lock(&sent);
        assert_eq!(replies.len(), 3);
        for raw in replies.iter() {
            let res: PtyRelayRes = serde_json::from_value(raw.clone()).unwrap();
            assert!(matches!(
                res,
                PtyRelayRes::Error {
                    error: tmgr_ipc::pty_relay::PtyRelayError {
                        code: PtyRelayErrorCode::NotAttached,
                        ..
                    },
                    ..
                }
            ));
        }
    }

    #[test]
    fn failed_screen_delivery_does_not_advance_seq_or_snapshot() {
        let (d, rt, _sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "s_live",
            json!({"name": "AGY", "profile": "claude-code"}),
        );
        // Attach succeeds first.
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef::session(rt.chat.machine(), "s_live");
        let req = PtyRelayReq::attach(&sid, room, 80, 24, now_ms() + 10_000);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());

        // Now fail all outbound screen deliveries.
        rt.chat
            .set_pty_res_sink(Some(Arc::new(|_d, _fp, _v| Err("network down".into()))));
        rt.pump_pty_streams_once(&state);
        let tbl = lock(&state.table);
        let stream = tbl
            .streams
            .get(&StreamKey {
                device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
                fp: "a".repeat(64),
                stream_id: sid,
            })
            .unwrap();
        assert_eq!(stream.sent_seq, 0);
        assert!(stream.last_snap.is_none());
    }

    #[test]
    fn failed_attached_delivery_cleans_up_stream_immediately() {
        let (d, rt, _sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "s_fail_attach",
            json!({"name": "AGY", "profile": "claude-code"}),
        );
        rt.chat
            .set_pty_res_sink(Some(Arc::new(|_d, _fp, _v| Err("relay down".into()))));
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef::session(rt.chat.machine(), "s_fail_attach");
        let req = PtyRelayReq::attach(&sid, room, 80, 24, now_ms() + 10_000);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        assert!(lock(&state.table).streams.is_empty());
        assert!(!state.active.load(Ordering::Relaxed));
    }

    #[test]
    fn attaching_from_another_device_replaces_existing_session_stream() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "s_shared",
            json!({"name": "AGY", "profile": "claude-code"}),
        );
        let state = PtyRelayState::new();
        let room = RoomRef::session(rt.chat.machine(), "s_shared");
        let sid1 = new_stream_id();
        let item1 = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(PtyRelayReq::attach(
                &sid1,
                room.clone(),
                80,
                24,
                now_ms() + 10_000,
            ))
            .unwrap(),
        };
        rt.process_pty_relay_req(&state, &item1, &mut HashMap::new(), now_ms());

        let sid2 = new_stream_id();
        let item2 = Item {
            device: "bbbbbbbb-0000-4000-8000-000000000002".into(),
            fp: "b".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(PtyRelayReq::attach(
                &sid2,
                room,
                100,
                30,
                now_ms() + 10_000,
            ))
            .unwrap(),
        };
        rt.process_pty_relay_req(&state, &item2, &mut HashMap::new(), now_ms());

        let tbl = lock(&state.table);
        assert_eq!(tbl.streams.len(), 1);
        assert!(tbl.streams.contains_key(&StreamKey {
            device: "bbbbbbbb-0000-4000-8000-000000000002".into(),
            fp: "b".repeat(64),
            stream_id: sid2,
        }));
        let replies = lock(&sent);
        assert!(replies.iter().any(|v| {
            serde_json::from_value::<PtyRelayRes>(v.clone()).ok()
                == Some(PtyRelayRes::Closed {
                    v: PTY_RELAY_V,
                    stream_id: sid1.clone(),
                    reason: "replaced".into(),
                })
        }));
    }

    #[test]
    fn manager_room_attach_succeeds_when_running_and_blocked() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Mobile));
        add_meta(
            &rt,
            d.path(),
            "s_mgr_live",
            json!({"name": "manager", "manager": true, "profile": "claude-code"}),
        );
        let state = PtyRelayState::new();
        let sid1 = new_stream_id();
        let req1 = PtyRelayReq::attach(
            &sid1,
            RoomRef::manager(rt.chat.machine()),
            80,
            24,
            now_ms() + 10_000,
        );
        let item1 = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Mobile,
            payload: serde_json::to_value(&req1).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item1, &mut HashMap::new(), now_ms());
        {
            let replies = lock(&sent);
            assert_eq!(replies.len(), 1);
            let res: PtyRelayRes = serde_json::from_value(replies[0].clone()).unwrap();
            assert!(
                matches!(
                    res,
                    PtyRelayRes::Attached {
                        ref session,
                        ref name,
                        ..
                    } if session == "s_mgr_live" && name == "manager"
                ),
                "expected Attached for running manager, got {res:?}"
            );
        }

        lock(&rt.session("s_mgr_live").unwrap().inner).fixed = Some(State {
            kind: StateKind::Blocked,
            since_ms: 0,
            detail: Some("approval needed".into()),
            exit_code: None,
        });
        let sid2 = new_stream_id();
        let req2 = PtyRelayReq::attach(
            &sid2,
            RoomRef {
                kind: RoomKind::Manager,
                machine: rt.chat.machine().to_owned(),
                session: Some("s_mgr_live".into()),
            },
            100,
            30,
            now_ms() + 10_000,
        );
        let item2 = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Mobile,
            payload: serde_json::to_value(&req2).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item2, &mut HashMap::new(), now_ms());
        let replies = lock(&sent);
        let last: PtyRelayRes = serde_json::from_value(replies.last().unwrap().clone()).unwrap();
        assert!(
            matches!(
                last,
                PtyRelayRes::Attached {
                    ref session,
                    ref state,
                    ..
                } if session == "s_mgr_live" && state == "blocked"
            ),
            "expected Attached for blocked manager, got {last:?}"
        );
    }

    #[test]
    fn manager_room_attach_returns_not_found_when_no_manager_or_exited() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        let state = PtyRelayState::new();
        let sid1 = new_stream_id();
        let req1 = PtyRelayReq::attach(
            &sid1,
            RoomRef::manager(rt.chat.machine()),
            80,
            24,
            now_ms() + 10_000,
        );
        let item1 = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req1).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item1, &mut HashMap::new(), now_ms());
        {
            let replies = lock(&sent);
            let res: PtyRelayRes = serde_json::from_value(replies[0].clone()).unwrap();
            assert_eq!(
                res,
                PtyRelayRes::err(
                    &sid1,
                    PtyRelayErrorCode::NotFound,
                    "No running manager session on this machine."
                )
            );
        }

        add_meta(
            &rt,
            d.path(),
            "s_mgr_exited",
            json!({"name": "manager", "manager": true, "profile": "claude-code"}),
        );
        lock(&rt.session("s_mgr_exited").unwrap().inner).fixed = Some(State {
            kind: StateKind::Exited,
            since_ms: 0,
            detail: None,
            exit_code: Some(0),
        });
        let sid2 = new_stream_id();
        let req2 = PtyRelayReq::attach(
            &sid2,
            RoomRef::manager(rt.chat.machine()),
            80,
            24,
            now_ms() + 10_000,
        );
        let item2 = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req2).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item2, &mut HashMap::new(), now_ms());
        let replies = lock(&sent);
        let res: PtyRelayRes = serde_json::from_value(replies.last().unwrap().clone()).unwrap();
        assert_eq!(
            res,
            PtyRelayRes::err(
                &sid2,
                PtyRelayErrorCode::NotFound,
                "No running manager session on this machine."
            )
        );
    }

    #[test]
    fn manager_room_attach_refuses_unauthorized_sender() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Revoked, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "s_mgr_live",
            json!({"name": "manager", "manager": true, "profile": "claude-code"}),
        );
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let req = PtyRelayReq::attach(
            &sid,
            RoomRef::manager(rt.chat.machine()),
            80,
            24,
            now_ms() + 10_000,
        );
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        let replies = lock(&sent);
        let res: PtyRelayRes = serde_json::from_value(replies[0].clone()).unwrap();
        assert!(matches!(
            res,
            PtyRelayRes::Error {
                error: tmgr_ipc::pty_relay::PtyRelayError {
                    code: PtyRelayErrorCode::Forbidden,
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn raw_mode_streams_sanitized_vt_and_zstd_compresses_large_chunks() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "sess-raw",
            json!({"name": "RawTest", "profile": "claude-code"}),
        );
        let session = rt.session("sess-raw").unwrap();
        session.feed(b"boot\x1b]52;c;?\x07ok\r\n", true);

        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef {
            kind: RoomKind::Session,
            machine: rt.chat.machine().to_owned(),
            session: Some("sess-raw".into()),
        };
        let req = PtyRelayReq::attach_raw(&sid, room, 80, 24, now_ms() + 10_000, true);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        rt.pump_pty_streams_once(&state);

        // First two messages: Attached, then Raw (uncompressed since <256B, OSC52 stripped).
        {
            let replies = lock(&sent);
            assert!(replies.len() >= 2);
            assert!(matches!(
                serde_json::from_value::<PtyRelayRes>(replies[0].clone()).unwrap(),
                PtyRelayRes::Attached { .. }
            ));
            let PtyRelayRes::Raw {
                seq,
                codec,
                data_b64,
                ..
            } = serde_json::from_value::<PtyRelayRes>(replies[1].clone()).unwrap()
            else {
                panic!("expected Raw frame");
            };
            assert_eq!(seq, 1);
            let decoded = tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap();
            let decoded_str = String::from_utf8(decoded).unwrap();
            assert!(decoded_str.starts_with("\x1b[0m\x1b[2J\x1b[H"));
            assert!(decoded_str.contains("bootok"));
            assert!(!decoded_str.contains("52;c;?"));
        }

        // Feed a large compressible chunk (>= 256 B) and wait > RAW_PUSH_TICK.
        lock(&sent).clear();
        let big = b"\x1b[32mstreaming line\x1b[0m\r\n".repeat(30);
        session.feed(&big, true);
        thread::sleep(Duration::from_millis(15));
        rt.pump_pty_streams_once(&state);

        let replies = lock(&sent);
        assert_eq!(replies.len(), 1);
        let PtyRelayRes::Raw {
            seq,
            codec,
            data_b64,
            ..
        } = serde_json::from_value::<PtyRelayRes>(replies[0].clone()).unwrap()
        else {
            panic!("expected zstd Raw frame");
        };
        assert_eq!(seq, 2);
        assert_eq!(codec, "zstd");
        let decoded = tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap();
        assert_eq!(decoded, big);

        // Even an empty session produces a clean reset resync snapshot atomically with ring head.
        add_meta(
            &rt,
            d.path(),
            "sess-empty-raw",
            json!({"name": "EmptyRaw", "profile": "claude-code"}),
        );
        let empty_session = rt.session("sess-empty-raw").unwrap();
        let (empty_snap, empty_head) = empty_session.raw_vt_resync_snapshot();
        assert_eq!(empty_head, 0);
        assert!(empty_snap.starts_with(b"\x1b[0m\x1b[2J\x1b[H"));
    }

    #[test]
    fn direct_ws_delivers_sealed_pty_res_and_falls_back_to_relay_on_disconnect() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "sess-dir",
            json!({"name": "DirectTest", "profile": "claude-code"}),
        );
        rt.chat.set_pty_direct_hooks(
            Some(Arc::new(|_dev, _fp, payload| {
                Ok(serde_json::to_string(payload).unwrap())
            })),
            None,
        );
        let stop = Arc::new(AtomicBool::new(false));
        let stop_fn = {
            let s = stop.clone();
            Arc::new(move || s.load(Ordering::SeqCst))
        };
        let hub = pty_direct::DirectWsHub::start_on(
            ([127, 0, 0, 1], 0).into(),
            stop_fn,
            Arc::new(|_, _, _, _| Ok(())),
        );
        let port = hub.port();
        let state = PtyRelayState::with_direct(hub.clone());
        let sid = new_stream_id();
        let dev = "aaaaaaaa-0000-4000-8000-000000000001";
        let fp = "a".repeat(64);
        let room = RoomRef {
            kind: RoomKind::Session,
            machine: rt.chat.machine().to_owned(),
            session: Some("sess-dir".into()),
        };
        let req = PtyRelayReq::attach_raw(&sid, room, 80, 24, now_ms() + 10_000, false);
        let item = Item {
            device: dev.into(),
            fp: fp.clone(),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        lock(&sent).clear();

        let (tok, _) = hub.mint_token_raw(&sid, dev, &fp, now_ms());
        let session = rt.session("sess-dir").unwrap();

        let tokio_rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio_rt.block_on(async {
            use futures_util::StreamExt;
            let url = format!("ws://127.0.0.1:{port}/pty?token={tok}");
            let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
            for _ in 0..50 {
                if hub.has_active_conn(&sid, dev, &fp) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(hub.has_active_conn(&sid, dev, &fp));

            // Feed output: MUST arrive via Direct WS, NOT via relay sink.
            session.feed(b"via-direct", true);
            rt.pump_pty_streams_once(&state);
            assert!(lock(&sent).is_empty(), "direct conn should bypass relay");

            let (codec, data_b64) = loop {
                let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                let tokio_tungstenite::tungstenite::Message::Text(txt) = msg else {
                    panic!("expected text");
                };
                let env: Value = serde_json::from_str(&txt).unwrap();
                assert_eq!(env["type"], "ephemeral");
                let res: PtyRelayRes = serde_json::from_str(env["body"].as_str().unwrap()).unwrap();
                match res {
                    PtyRelayRes::State { .. } => continue,
                    PtyRelayRes::Raw {
                        codec, data_b64, ..
                    } => break (codec, data_b64),
                    other => panic!("unexpected frame: {other:?}"),
                }
            };
            let first_decoded = String::from_utf8(
                tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap(),
            )
            .unwrap();
            assert!(first_decoded.starts_with("\x1b[0m\x1b[2J\x1b[H"));
            assert!(first_decoded.contains("via-direct"));

            // Disconnect Direct WS; next output triggers a clean self-contained resync over relay!
            let _ = ws.close(None).await;
            for _ in 0..50 {
                if !hub.has_active_conn(&sid, dev, &fp) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(!hub.has_active_conn(&sid, dev, &fp));

            session.feed(b"via-relay-fallback", true);
            tokio::time::sleep(Duration::from_millis(15)).await;
            rt.pump_pty_streams_once(&state);
            let replies = lock(&sent);
            assert_eq!(replies.len(), 1);
            let PtyRelayRes::Raw {
                codec, data_b64, ..
            } = serde_json::from_value::<PtyRelayRes>(replies[0].clone()).unwrap()
            else {
                panic!("expected fallback Raw via relay");
            };
            let decoded = String::from_utf8(
                tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap(),
            )
            .unwrap();
            assert!(decoded.starts_with("\x1b[0m\x1b[2J\x1b[H"));
            assert!(decoded.contains("via-relay-fallback"));
        });
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn raw_attach_sends_compact_screen_and_tail_snapshot_not_redraw_history() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "sess-agy-redraw",
            json!({"name": "AGY", "profile": "claude-code"}),
        );
        let session = rt.session("sess-agy-redraw").unwrap();
        session.resize(80, 24, None);

        // Emit 300 lines of colored scrollback history.
        let mut history = Vec::new();
        for idx in 0..300 {
            history.extend_from_slice(format!("\x1b[32mhist-line-{idx:03}\x1b[0m\r\n").as_bytes());
        }
        session.feed(&history, true);

        // Emit >250 KiB of Ink/agy-style spinner redraw frames in the primary buffer.
        let mut redraws = Vec::new();
        for step in 0..5000 {
            redraws.extend_from_slice(
                format!("\r\x1b[2K\x1b[33mspinner frame {step:05} working...\x1b[0m").as_bytes(),
            );
        }
        redraws.extend_from_slice(b"\r\x1b[2K\x1b[1;36mfinal live prompt > \x1b[0m\x1b[?2004h");
        assert!(redraws.len() > 200 * 1024);
        session.feed(&redraws, true);

        let expected_head = lock(&session.inner).raw_ring.head();
        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef::session(rt.chat.machine(), "sess-agy-redraw");
        let req = PtyRelayReq::attach_raw(&sid, room, 80, 24, now_ms() + 10_000, true);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        rt.pump_pty_streams_once(&state);

        let mut client = vt100::Parser::new(24, 80, 1000);
        {
            let replies = lock(&sent);
            let raw_frames: Vec<Vec<u8>> = replies
                .iter()
                .filter_map(|v| serde_json::from_value::<PtyRelayRes>(v.clone()).ok())
                .filter_map(|res| match res {
                    PtyRelayRes::Raw {
                        codec, data_b64, ..
                    } => Some(tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap()),
                    _ => None,
                })
                .collect();
            assert_eq!(
                raw_frames.len(),
                1,
                "initial snapshot should fit in one chunk"
            );
            let snap = &raw_frames[0];
            assert!(
                snap.len() < 32 * 1024,
                "snapshot must be compact, got {} bytes",
                snap.len()
            );
            let snap_str = String::from_utf8_lossy(snap);
            assert!(
                !snap_str.contains("spinner frame 00042"),
                "snapshot must not replay intermediate spinner frames"
            );
            client.process(snap);
        }

        // Verify visible screen, cursor, modes, and scrollback tail (~200 lines) match.
        {
            let server = lock(&session.inner);
            assert_eq!(
                client.screen().contents(),
                server.screen.vt_screen().contents()
            );
            assert!(client.screen().contents().contains("final live prompt >"));
            assert_eq!(
                client.screen().cursor_position(),
                server.screen.vt_screen().cursor_position()
            );
            assert_eq!(
                client.screen().hide_cursor(),
                server.screen.vt_screen().hide_cursor()
            );
            assert!(client.screen().bracketed_paste());
        }
        client.screen_mut().set_scrollback(usize::MAX);
        let sb_len = client.screen().scrollback();
        assert_eq!(sb_len, 200, "scrollback tail should be capped at 200 lines");
        client.screen_mut().set_scrollback(1);
        assert!(
            client.screen().contents().contains("hist-line-276")
                || client.screen().contents().contains("hist-line-275"),
            "newest scrollback lines must be immediately above visible screen: {}",
            client.screen().contents()
        );
        // Check color attribute preserved on a scrollback line.
        let green_cell = (0..24)
            .filter_map(|r| client.screen().cell(r, 0))
            .find(|c| c.contents() == "h")
            .expect("expected hist-line cell in scrollback");
        assert_eq!(green_cell.fgcolor(), vt100::Color::Idx(2));
        client.screen_mut().set_scrollback(sb_len);
        assert!(
            !client.screen().contents().contains("hist-line-000"),
            "oldest lines beyond 200-line tail should be excluded"
        );
        client.screen_mut().set_scrollback(0);

        // Verify stream cursor advanced atomically to raw ring head.
        {
            let tbl = lock(&state.table);
            let stream = tbl
                .streams
                .get(&StreamKey {
                    device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
                    fp: "a".repeat(64),
                    stream_id: sid.clone(),
                })
                .unwrap();
            assert_eq!(
                stream.mode,
                PtyStreamMode::Raw {
                    compress_zstd: true,
                    needs_resync: false,
                    cursor: expected_head,
                }
            );
        }

        // Subsequent live output streams incrementally with zero dropped/duplicated bytes.
        lock(&sent).clear();
        session.feed(b"live-delta-ok\r\n", true);
        thread::sleep(Duration::from_millis(15));
        rt.pump_pty_streams_once(&state);
        {
            let replies = lock(&sent);
            assert_eq!(replies.len(), 1);
            let PtyRelayRes::Raw {
                codec, data_b64, ..
            } = serde_json::from_value::<PtyRelayRes>(replies[0].clone()).unwrap()
            else {
                panic!("expected incremental Raw frame");
            };
            let delta = tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap();
            assert_eq!(delta, b"live-delta-ok\r\n");
            client.process(&delta);
        }
        assert_eq!(
            client.screen().contents(),
            lock(&session.inner).screen.vt_screen().contents()
        );
    }

    #[test]
    fn raw_resync_preserves_alternate_screen_and_recovers_on_exit() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "sess-alt-raw",
            json!({"name": "AltRaw", "profile": "claude-code"}),
        );
        let session = rt.session("sess-alt-raw").unwrap();
        session.resize(80, 24, None);
        session.feed(
            b"primary-line-1\r\n\x1b[?1049h\x1b[36mALT-TUI-SCREEN\x1b[0m",
            true,
        );

        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef::session(rt.chat.machine(), "sess-alt-raw");
        let req = PtyRelayReq::attach_raw(&sid, room, 80, 24, now_ms() + 10_000, false);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        rt.pump_pty_streams_once(&state);

        let mut client = vt100::Parser::new(24, 80, 1000);
        {
            let replies = lock(&sent);
            let PtyRelayRes::Raw {
                codec, data_b64, ..
            } = serde_json::from_value::<PtyRelayRes>(replies.last().unwrap().clone()).unwrap()
            else {
                panic!("expected Raw frame");
            };
            let decoded = tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap();
            client.process(&decoded);
        }
        assert!(
            client.screen().alternate_screen(),
            "client must enter alternate screen on snapshot"
        );
        assert!(client.screen().contents().contains("ALT-TUI-SCREEN"));

        // Exit alternate screen on server and force a stall resync on the stream.
        lock(&sent).clear();
        session.feed(b"\x1b[?1049lback-on-primary\r\n", true);
        {
            let mut tbl = lock(&state.table);
            let stream = tbl
                .streams
                .get_mut(&StreamKey {
                    device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
                    fp: "a".repeat(64),
                    stream_id: sid.clone(),
                })
                .unwrap();
            stream.sent_seq = MAX_UNACKED;
            stream.acked_seq = 0;
            stream.last_push =
                Some(Instant::now() - STALL_RESYNC_AFTER - Duration::from_millis(50));
        }
        rt.pump_pty_streams_once(&state);
        {
            let replies = lock(&sent);
            assert_eq!(replies.len(), 1);
            let PtyRelayRes::Raw {
                codec, data_b64, ..
            } = serde_json::from_value::<PtyRelayRes>(replies[0].clone()).unwrap()
            else {
                panic!("expected stall-resync Raw frame");
            };
            let decoded = tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap();
            client.process(&decoded);
        }
        assert!(
            !client.screen().alternate_screen(),
            "client must exit alternate screen on primary resync"
        );
        assert!(client.screen().contents().contains("back-on-primary"));
    }

    #[test]
    fn raw_resync_mid_csi_and_mid_utf8_preserves_split_sequences() {
        let (d, rt, sent) =
            setup_runner_with_auth(TrustStatus::Trusted, Some(PermitSenderKind::Desktop));
        add_meta(
            &rt,
            d.path(),
            "sess-split-seq",
            json!({"name": "SplitSeq", "profile": "claude-code"}),
        );
        let session = rt.session("sess-split-seq").unwrap();
        session.resize(80, 24, None);

        // End stream mid-CSI (`\x1b[`) before attach snapshot.
        session.feed(b"start:\x1b[", true);

        let state = PtyRelayState::new();
        let sid = new_stream_id();
        let room = RoomRef::session(rt.chat.machine(), "sess-split-seq");
        let req = PtyRelayReq::attach_raw(&sid, room, 80, 24, now_ms() + 10_000, false);
        let item = Item {
            device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            fp: "a".repeat(64),
            kind: PermitSenderKind::Desktop,
            payload: serde_json::to_value(&req).unwrap(),
        };
        rt.process_pty_relay_req(&state, &item, &mut HashMap::new(), now_ms());
        rt.pump_pty_streams_once(&state);

        let mut client = vt100::Parser::new(24, 80, 1000);
        {
            let replies = lock(&sent);
            let PtyRelayRes::Raw {
                codec, data_b64, ..
            } = serde_json::from_value::<PtyRelayRes>(replies.last().unwrap().clone()).unwrap()
            else {
                panic!("expected Raw snapshot");
            };
            client.process(&tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap());
        }

        // Complete the CSI (`31mX`) AND start a split UTF-8 rocket (`🚀` = F0 9F 9A 80).
        lock(&sent).clear();
        session.feed(&[b'3', b'1', b'm', b'X', 0xF0, 0x9F], true);
        thread::sleep(Duration::from_millis(15));
        rt.pump_pty_streams_once(&state);
        {
            let replies = lock(&sent);
            assert_eq!(replies.len(), 1);
            let PtyRelayRes::Raw {
                codec, data_b64, ..
            } = serde_json::from_value::<PtyRelayRes>(replies[0].clone()).unwrap()
            else {
                panic!("expected delta Raw frame");
            };
            client.process(&tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap());
        }
        // Client must have rendered red `X` (not literal `31mX`).
        let x_cell = client.screen().cell(0, 6).unwrap();
        assert_eq!(x_cell.contents(), "X");
        assert_eq!(x_cell.fgcolor(), vt100::Color::Idx(1));

        // Force stall resync while mid-UTF-8 (`F0 9F` pending), then send remaining `9A 80`.
        lock(&sent).clear();
        {
            let mut tbl = lock(&state.table);
            let stream = tbl
                .streams
                .get_mut(&StreamKey {
                    device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
                    fp: "a".repeat(64),
                    stream_id: sid.clone(),
                })
                .unwrap();
            stream.sent_seq = MAX_UNACKED;
            stream.acked_seq = 0;
            stream.last_push =
                Some(Instant::now() - STALL_RESYNC_AFTER - Duration::from_millis(50));
        }
        rt.pump_pty_streams_once(&state);
        {
            let replies = lock(&sent);
            let PtyRelayRes::Raw {
                seq,
                codec,
                data_b64,
                ..
            } = serde_json::from_value::<PtyRelayRes>(replies[0].clone()).unwrap()
            else {
                panic!("expected resync Raw frame");
            };
            client.process(&tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap());
            let mut tbl = lock(&state.table);
            tbl.streams
                .get_mut(&StreamKey {
                    device: "aaaaaaaa-0000-4000-8000-000000000001".into(),
                    fp: "a".repeat(64),
                    stream_id: sid,
                })
                .unwrap()
                .acked_seq = seq;
        }
        lock(&sent).clear();
        session.feed(&[0x9A, 0x80, b'!'], true);
        thread::sleep(Duration::from_millis(15));
        rt.pump_pty_streams_once(&state);
        {
            let replies = lock(&sent);
            assert_eq!(replies.len(), 1);
            let PtyRelayRes::Raw {
                codec, data_b64, ..
            } = serde_json::from_value::<PtyRelayRes>(replies[0].clone()).unwrap()
            else {
                panic!("expected trailing UTF-8 Raw frame");
            };
            client.process(&tmgr_ipc::pty_relay::decode_raw_chunk(&codec, &data_b64).unwrap());
        }
        assert_eq!(
            client.screen().contents(),
            lock(&session.inner).screen.vt_screen().contents()
        );
        assert!(client.screen().contents().contains("🚀!"));
    }
}
