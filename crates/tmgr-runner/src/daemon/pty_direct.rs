use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{Ipv4Addr, SocketAddr, TcpListener as StdTcpListener};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use subtle::ConstantTimeEq;
use tmgr_ipc::pty_relay::{
    is_rfc1918_ipv4, is_tailscale_ipv4, new_direct_token, valid_direct_token, PtyDirectHint,
    VtSanitizer, MAX_DIRECT_ADDRS,
};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::Message;
use url::Url;

pub(super) const RAW_RING_CAP: usize = 128 * 1024;
pub(super) const DIRECT_TOKEN_TTL_MS: u64 = 30_000;
const MAX_PENDING_TOKENS: usize = 32;
const DIRECT_OUTBOX_CAP: usize = 64;
const DIRECT_WRITE_CONFIRM_TIMEOUT: Duration = Duration::from_millis(250);
const MAX_DIRECT_WS_FRAME_BYTES: usize = 512 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RawRead {
    UpToDate,
    Bytes { data: Vec<u8>, next_cursor: u64 },
    Underrun { next_cursor: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VtBoundary {
    Ground,
    Esc,
    EscInter,
    Csi,
    Osc,
    OscEsc,
    Str,
    StrEsc,
}

pub(super) struct RawVtRing {
    buf: VecDeque<u8>,
    total_written: u64,
    safe_head: u64,
    vt_boundary: VtBoundary,
    utf8_rem: u8,
    sanitizer: VtSanitizer,
}

impl RawVtRing {
    pub(super) fn new() -> Self {
        Self {
            buf: VecDeque::with_capacity(4096),
            total_written: 0,
            safe_head: 0,
            vt_boundary: VtBoundary::Ground,
            utf8_rem: 0,
            sanitizer: VtSanitizer::new(),
        }
    }

    fn advance_boundary(&mut self, bytes: &[u8], base_offset: u64) {
        for (idx, &b) in bytes.iter().enumerate() {
            let next_pos = base_offset.saturating_add(idx as u64 + 1);
            if self.vt_boundary == VtBoundary::Ground && self.utf8_rem > 0 {
                if (b & 0xC0) == 0x80 {
                    self.utf8_rem -= 1;
                    if self.utf8_rem == 0 {
                        self.safe_head = next_pos;
                    }
                    continue;
                }
                self.utf8_rem = 0;
            }
            match self.vt_boundary {
                VtBoundary::Ground => match b {
                    0x1b => self.vt_boundary = VtBoundary::Esc,
                    0x9b => self.vt_boundary = VtBoundary::Csi,
                    0x9d => self.vt_boundary = VtBoundary::Osc,
                    0x90 | 0x98 | 0x9e | 0x9f => self.vt_boundary = VtBoundary::Str,
                    0xC2..=0xDF => self.utf8_rem = 1,
                    0xE0..=0xEF => self.utf8_rem = 2,
                    0xF0..=0xF4 => self.utf8_rem = 3,
                    _ => self.safe_head = next_pos,
                },
                VtBoundary::Esc => match b {
                    b'[' => self.vt_boundary = VtBoundary::Csi,
                    b']' => self.vt_boundary = VtBoundary::Osc,
                    b'P' | b'X' | b'^' | b'_' => self.vt_boundary = VtBoundary::Str,
                    0x20..=0x2f => self.vt_boundary = VtBoundary::EscInter,
                    0x1b => {}
                    _ => {
                        self.vt_boundary = VtBoundary::Ground;
                        self.safe_head = next_pos;
                    }
                },
                VtBoundary::EscInter => match b {
                    0x20..=0x2f => {}
                    0x1b => self.vt_boundary = VtBoundary::Esc,
                    _ => {
                        self.vt_boundary = VtBoundary::Ground;
                        self.safe_head = next_pos;
                    }
                },
                VtBoundary::Csi => match b {
                    0x40..=0x7e | 0x18 | 0x1a => {
                        self.vt_boundary = VtBoundary::Ground;
                        self.safe_head = next_pos;
                    }
                    0x1b => self.vt_boundary = VtBoundary::Esc,
                    _ => {}
                },
                VtBoundary::Osc => match b {
                    0x07 | 0x9c | 0x18 | 0x1a => {
                        self.vt_boundary = VtBoundary::Ground;
                        self.safe_head = next_pos;
                    }
                    0x1b => self.vt_boundary = VtBoundary::OscEsc,
                    _ => {}
                },
                VtBoundary::OscEsc => match b {
                    b'\\' | 0x07 | 0x9c | 0x18 | 0x1a => {
                        self.vt_boundary = VtBoundary::Ground;
                        self.safe_head = next_pos;
                    }
                    0x1b => {}
                    _ => self.vt_boundary = VtBoundary::Osc,
                },
                VtBoundary::Str => match b {
                    0x9c | 0x18 | 0x1a => {
                        self.vt_boundary = VtBoundary::Ground;
                        self.safe_head = next_pos;
                    }
                    0x1b => self.vt_boundary = VtBoundary::StrEsc,
                    _ => {}
                },
                VtBoundary::StrEsc => match b {
                    b'\\' | 0x9c | 0x18 | 0x1a => {
                        self.vt_boundary = VtBoundary::Ground;
                        self.safe_head = next_pos;
                    }
                    0x1b => {}
                    _ => self.vt_boundary = VtBoundary::Str,
                },
            }
        }
    }

    pub(super) fn push(&mut self, raw: &[u8]) {
        if raw.is_empty() {
            return;
        }
        let clean = self.sanitizer.push(raw);
        if clean.is_empty() {
            return;
        }
        let base_offset = self.total_written;
        if clean.len() >= RAW_RING_CAP {
            self.buf.clear();
            self.buf.extend(&clean[clean.len() - RAW_RING_CAP..]);
        } else {
            let overflow = (self.buf.len() + clean.len()).saturating_sub(RAW_RING_CAP);
            if overflow > 0 {
                self.buf.drain(..overflow);
            }
            self.buf.extend(&clean);
        }
        self.total_written = self.total_written.saturating_add(clean.len() as u64);
        self.advance_boundary(&clean, base_offset);
    }

    #[cfg(test)]
    pub(super) fn head(&self) -> u64 {
        self.total_written
    }

    pub(super) fn safe_head(&self) -> u64 {
        let oldest = self.total_written.saturating_sub(self.buf.len() as u64);
        if self.safe_head < oldest {
            self.total_written
        } else {
            self.safe_head
        }
    }

    pub(super) fn read_since(&self, cursor: u64) -> RawRead {
        if cursor >= self.total_written {
            return RawRead::UpToDate;
        }
        let oldest = self.total_written.saturating_sub(self.buf.len() as u64);
        if cursor < oldest {
            return RawRead::Underrun {
                next_cursor: self.total_written,
            };
        }
        let skip = (cursor - oldest) as usize;
        let count = self.buf.len().saturating_sub(skip);
        if count == 0 {
            return RawRead::UpToDate;
        }
        let mut out = Vec::with_capacity(count);
        let (a, b) = self.buf.as_slices();
        if skip < a.len() {
            out.extend_from_slice(&a[skip..]);
            out.extend_from_slice(b);
        } else {
            out.extend_from_slice(&b[skip - a.len()..]);
        }
        RawRead::Bytes {
            data: out,
            next_cursor: self.total_written,
        }
    }
}

pub(super) fn prioritize_direct_ipv4s(
    ips: impl IntoIterator<Item = Ipv4Addr>,
    port: u16,
) -> Vec<String> {
    if port == 0 {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut tailscale = Vec::new();
    let mut lan = Vec::new();
    for ip in ips {
        if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() {
            continue;
        }
        if !seen.insert(ip) {
            continue;
        }
        if is_tailscale_ipv4(ip) {
            tailscale.push(format!("{ip}:{port}"));
        } else if is_rfc1918_ipv4(ip) {
            lan.push(format!("{ip}:{port}"));
        }
    }
    tailscale.sort();
    lan.sort();
    tailscale.extend(lan);
    tailscale.truncate(MAX_DIRECT_ADDRS);
    tailscale
}

#[cfg(unix)]
pub(super) fn discover_direct_addrs(port: u16) -> Vec<String> {
    let mut ips = Vec::new();
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return Vec::new();
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            let flags = ifa.ifa_flags as i32;
            let is_up = (flags & libc::IFF_UP) != 0;
            let is_loopback = (flags & libc::IFF_LOOPBACK) != 0;
            if is_up && !is_loopback && !ifa.ifa_addr.is_null() {
                let sa = &*ifa.ifa_addr;
                if sa.sa_family as i32 == libc::AF_INET {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                    ips.push(ip);
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
    }
    prioritize_direct_ipv4s(ips, port)
}

#[cfg(not(unix))]
pub(super) fn discover_direct_addrs(_port: u16) -> Vec<String> {
    Vec::new()
}

#[derive(Clone)]
struct PendingToken {
    token: String,
    stream_id: String,
    device: String,
    fp: String,
    exp_ms: u64,
}

type DirectOutMsg = (String, std::sync::mpsc::SyncSender<bool>);

struct DirectConn {
    conn_id: u64,
    device: String,
    fp: String,
    tx: mpsc::Sender<DirectOutMsg>,
}

pub(super) type DirectInboundFn =
    Arc<dyn Fn(&str, &str, &str, String) -> Result<(), String> + Send + Sync>;

pub(super) struct DirectWsHub {
    port: u16,
    tokens: Mutex<Vec<PendingToken>>,
    conns: Mutex<HashMap<String, DirectConn>>,
    disconnected: Mutex<HashSet<String>>,
    next_conn_id: AtomicU64,
}

impl DirectWsHub {
    pub(super) fn disabled() -> Arc<Self> {
        Arc::new(Self {
            port: 0,
            tokens: Mutex::new(Vec::new()),
            conns: Mutex::new(HashMap::new()),
            disconnected: Mutex::new(HashSet::new()),
            next_conn_id: AtomicU64::new(1),
        })
    }

    pub(super) fn start(
        stop: Arc<dyn Fn() -> bool + Send + Sync>,
        on_inbound: DirectInboundFn,
    ) -> Arc<Self> {
        let bind_addr: SocketAddr = ([0, 0, 0, 0], 0).into();
        Self::start_on(bind_addr, stop, on_inbound)
    }

    pub(super) fn start_on(
        bind_addr: SocketAddr,
        stop: Arc<dyn Fn() -> bool + Send + Sync>,
        on_inbound: DirectInboundFn,
    ) -> Arc<Self> {
        let std_listener = match StdTcpListener::bind(bind_addr) {
            Ok(l) => l,
            Err(_) => return Self::disabled(),
        };
        let port = match std_listener.local_addr() {
            Ok(a) => a.port(),
            Err(_) => return Self::disabled(),
        };
        if std_listener.set_nonblocking(true).is_err() {
            return Self::disabled();
        }
        let hub = Arc::new(Self {
            port,
            tokens: Mutex::new(Vec::new()),
            conns: Mutex::new(HashMap::new()),
            disconnected: Mutex::new(HashSet::new()),
            next_conn_id: AtomicU64::new(1),
        });
        let hub_thread = hub.clone();
        let _ = std::thread::Builder::new()
            .name("pty-direct-ws".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let Ok(listener) = TcpListener::from_std(std_listener) else {
                        return;
                    };
                    while !stop() {
                        match tokio::time::timeout(Duration::from_millis(200), listener.accept())
                            .await
                        {
                            Ok(Ok((stream, _peer))) => {
                                let _ = stream.set_nodelay(true);
                                let hub_conn = hub_thread.clone();
                                let inbound = on_inbound.clone();
                                tokio::spawn(async move {
                                    hub_conn.handle_connection(stream, inbound).await;
                                });
                            }
                            Ok(Err(_)) => {
                                tokio::time::sleep(Duration::from_millis(50)).await;
                            }
                            Err(_) => {}
                        }
                    }
                    let mut conns = hub_thread.conns.lock().unwrap_or_else(|e| e.into_inner());
                    conns.clear();
                });
            });
        hub
    }

    #[cfg(test)]
    pub(super) fn port(&self) -> u16 {
        self.port
    }

    pub(super) fn mint_hint(
        &self,
        stream_id: &str,
        device: &str,
        fp: &str,
        now_ms: u64,
    ) -> Option<PtyDirectHint> {
        if self.port == 0 {
            return None;
        }
        let addrs = discover_direct_addrs(self.port);
        if addrs.is_empty() {
            return None;
        }
        let (token, exp_ms) = self.mint_token_raw(stream_id, device, fp, now_ms);
        Some(PtyDirectHint {
            addrs,
            token,
            exp_ms,
        })
    }

    pub(super) fn mint_token_raw(
        &self,
        stream_id: &str,
        device: &str,
        fp: &str,
        now_ms: u64,
    ) -> (String, u64) {
        let token = new_direct_token();
        let exp_ms = now_ms.saturating_add(DIRECT_TOKEN_TTL_MS);
        let mut g = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|t| t.exp_ms > now_ms && t.stream_id != stream_id);
        while g.len() >= MAX_PENDING_TOKENS {
            g.remove(0);
        }
        g.push(PendingToken {
            token: token.clone(),
            stream_id: stream_id.to_owned(),
            device: device.to_owned(),
            fp: fp.to_owned(),
            exp_ms,
        });
        (token, exp_ms)
    }

    fn consume_token(&self, candidate: &str, now_ms: u64) -> Option<PendingToken> {
        if !valid_direct_token(candidate) {
            return None;
        }
        let mut g = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|t| t.exp_ms > now_ms);
        let cand_bytes = candidate.as_bytes();
        let mut matched_idx: Option<usize> = None;
        for (idx, entry) in g.iter().enumerate() {
            if entry.token.as_bytes().ct_eq(cand_bytes).into() {
                matched_idx = Some(idx);
            }
        }
        matched_idx.map(|idx| g.remove(idx))
    }

    pub(super) fn has_active_conn(&self, stream_id: &str, device: &str, fp: &str) -> bool {
        let g = self.conns.lock().unwrap_or_else(|e| e.into_inner());
        g.get(stream_id)
            .is_some_and(|c| c.device == device && c.fp == fp)
    }

    pub(super) fn drop_active_conn(&self, stream_id: &str, device: &str, fp: &str) {
        let removed = {
            let mut g = self.conns.lock().unwrap_or_else(|e| e.into_inner());
            if g.get(stream_id)
                .is_some_and(|c| c.device == device && c.fp == fp)
            {
                g.remove(stream_id).is_some()
            } else {
                false
            }
        };
        if removed {
            self.disconnected
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(stream_id.to_owned());
        }
    }

    pub(super) fn take_disconnected(&self, stream_id: &str) -> bool {
        self.disconnected
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(stream_id)
    }

    pub(super) fn try_send_sealed(
        &self,
        stream_id: &str,
        device: &str,
        fp: &str,
        sealed_body: &str,
    ) -> bool {
        let tx = {
            let g = self.conns.lock().unwrap_or_else(|e| e.into_inner());
            match g.get(stream_id) {
                Some(c) if c.device == device && c.fp == fp => c.tx.clone(),
                _ => return false,
            }
        };
        let frame = json!({
            "type": "ephemeral",
            "body": sealed_body,
        })
        .to_string();
        let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        if tx.try_send((frame, ack_tx)).is_ok()
            && matches!(ack_rx.recv_timeout(DIRECT_WRITE_CONFIRM_TIMEOUT), Ok(true))
        {
            return true;
        }
        self.drop_active_conn(stream_id, device, fp);
        false
    }

    pub(super) fn drop_stream(&self, stream_id: &str) {
        {
            let mut g = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
            g.retain(|t| t.stream_id != stream_id);
        }
        {
            let mut g = self.conns.lock().unwrap_or_else(|e| e.into_inner());
            g.remove(stream_id);
        }
        {
            let mut g = self.disconnected.lock().unwrap_or_else(|e| e.into_inner());
            g.remove(stream_id);
        }
    }

    #[allow(clippy::result_large_err)]
    async fn handle_connection(
        self: Arc<Self>,
        stream: tokio::net::TcpStream,
        on_inbound: DirectInboundFn,
    ) {
        let verified: Arc<Mutex<Option<PendingToken>>> = Arc::new(Mutex::new(None));
        let verified_cb = verified.clone();
        let hub_cb = self.clone();
        let ws = tokio_tungstenite::accept_hdr_async(
            stream,
            move |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
                let uri_str = format!("http://localhost{}", req.uri());
                let parsed = Url::parse(&uri_str).ok();
                let valid_path = parsed.as_ref().is_some_and(|u| u.path() == "/pty");
                let token = parsed.and_then(|u| {
                    u.query_pairs()
                        .find(|(k, _)| k == "token")
                        .map(|(_, v)| v.into_owned())
                });
                let now = super::now_ms();
                if valid_path {
                    if let Some(tok) = token {
                        if let Some(pt) = hub_cb.consume_token(&tok, now) {
                            *verified_cb.lock().unwrap_or_else(|e| e.into_inner()) = Some(pt);
                            return Ok(resp);
                        }
                    }
                }
                let mut err_resp = ErrorResponse::new(Some("forbidden".into()));
                *err_resp.status_mut() = StatusCode::FORBIDDEN;
                Err(err_resp)
            },
        )
        .await;

        let Ok(ws_stream) = ws else {
            return;
        };
        let Some(token_info) = verified.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };

        let conn_id = self.next_conn_id.fetch_add(1, Ordering::SeqCst);
        let (tx, mut rx) = mpsc::channel::<DirectOutMsg>(DIRECT_OUTBOX_CAP);
        {
            let mut g = self.conns.lock().unwrap_or_else(|e| e.into_inner());
            g.insert(
                token_info.stream_id.clone(),
                DirectConn {
                    conn_id,
                    device: token_info.device.clone(),
                    fp: token_info.fp.clone(),
                    tx,
                },
            );
        }
        self.disconnected
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&token_info.stream_id);

        let (mut ws_sink, mut ws_read) = ws_stream.split();
        loop {
            tokio::select! {
                outbound = rx.recv() => {
                    match outbound {
                        Some((text, ack_tx)) => {
                            if ws_sink.send(Message::Text(text.into())).await.is_ok() {
                                let _ = ack_tx.try_send(true);
                            } else {
                                let _ = ack_tx.try_send(false);
                                break;
                            }
                        }
                        None => {
                            let _ = ws_sink.send(Message::Close(None)).await;
                            break;
                        }
                    }
                }
                inbound = ws_read.next() => {
                    match inbound {
                        Some(Ok(Message::Text(text))) => {
                            if text.len() > MAX_DIRECT_WS_FRAME_BYTES {
                                break;
                            }
                            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                                if v.get("type").and_then(Value::as_str) == Some("ephemeral") {
                                    if let Some(body) = v.get("body").and_then(Value::as_str) {
                                        if !body.is_empty()
                                            && body.len() <= MAX_DIRECT_WS_FRAME_BYTES
                                            && (on_inbound)(
                                                &token_info.device,
                                                &token_info.fp,
                                                &token_info.stream_id,
                                                body.to_owned(),
                                            )
                                            .is_err()
                                        {
                                            let _ = ws_sink.send(Message::Close(None)).await;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            if ws_sink.send(Message::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Pong(_))) => {}
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                        Some(Ok(_)) => {}
                    }
                }
            }
        }

        let removed = {
            let mut g = self.conns.lock().unwrap_or_else(|e| e.into_inner());
            if g.get(&token_info.stream_id)
                .is_some_and(|c| c.conn_id == conn_id)
            {
                g.remove(&token_info.stream_id).is_some()
            } else {
                false
            }
        };
        if removed {
            self.disconnected
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(token_info.stream_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use tokio_tungstenite::connect_async;

    #[test]
    fn raw_vt_ring_sanitizes_tracks_cursor_and_reports_underrun() {
        let mut ring = RawVtRing::new();
        ring.push(b"hello\x1b]52;c;?\x07world\x1bP$qm\x1b\\!");
        let cur1 = ring.head();
        assert_eq!(cur1, 11);
        assert_eq!(
            ring.read_since(0),
            RawRead::Bytes {
                data: b"helloworld!".to_vec(),
                next_cursor: 11,
            }
        );
        assert_eq!(ring.read_since(cur1), RawRead::UpToDate);

        ring.push(b"\x1b[32mgreen\x1b[0m");
        let RawRead::Bytes {
            data: inc,
            next_cursor: cur2,
        } = ring.read_since(cur1)
        else {
            panic!("expected incremental bytes");
        };
        assert_eq!(inc, b"\x1b[32mgreen\x1b[0m");
        assert!(cur2 > cur1);

        // Overflow ring beyond 128 KiB reports Underrun instead of silently clamping mid-stream.
        let big = vec![b'X'; RAW_RING_CAP + 100];
        ring.push(&big);
        assert_eq!(
            ring.read_since(0),
            RawRead::Underrun {
                next_cursor: ring.head(),
            }
        );
    }

    #[test]
    fn prioritize_direct_ipv4s_orders_tailscale_first_and_filters_unsafe() {
        let addrs = prioritize_direct_ipv4s(
            [
                Ipv4Addr::new(127, 0, 0, 1),
                Ipv4Addr::new(169, 254, 1, 2),
                Ipv4Addr::new(0, 0, 0, 0),
                Ipv4Addr::new(8, 8, 8, 8),
                Ipv4Addr::new(192, 168, 1, 10),
                Ipv4Addr::new(100, 100, 1, 5),
                Ipv4Addr::new(10, 0, 0, 2),
                Ipv4Addr::new(100, 64, 0, 1),
                Ipv4Addr::new(172, 16, 5, 1),
            ],
            44444,
        );
        assert_eq!(
            addrs,
            vec![
                format!("{}:44444", Ipv4Addr::new(100, 100, 1, 5)),
                format!("{}:44444", Ipv4Addr::new(100, 64, 0, 1)),
                format!("{}:44444", Ipv4Addr::new(10, 0, 0, 2)),
                format!("{}:44444", Ipv4Addr::new(172, 16, 5, 1)),
            ]
        );
    }

    #[test]
    fn direct_ws_valid_token_round_trip_and_invalid_reused_expired_rejected() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_fn = {
            let s = stop.clone();
            Arc::new(move || s.load(Ordering::SeqCst))
        };
        type InboundLog = Arc<Mutex<Vec<(String, String, String, String)>>>;
        let received: InboundLog = Arc::new(Mutex::new(Vec::new()));
        let recv_cb = received.clone();
        let hub = DirectWsHub::start_on(
            ([127, 0, 0, 1], 0).into(),
            stop_fn,
            Arc::new(move |dev, fp, sid, body| {
                recv_cb
                    .lock()
                    .unwrap()
                    .push((dev.to_owned(), fp.to_owned(), sid.to_owned(), body));
                Ok(())
            }),
        );
        let port = hub.port();
        assert!(port > 0);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            // 1. Invalid token is rejected.
            let bad_url = format!("ws://127.0.0.1:{port}/pty?token={}", "0".repeat(64));
            assert!(connect_async(&bad_url).await.is_err());

            // 2. Expired token is rejected.
            let (exp_tok, _) =
                hub.mint_token_raw("pt_00000000000000000000000000000001", "dev-1", "fp-1", 1);
            let exp_url = format!("ws://127.0.0.1:{port}/pty?token={exp_tok}");
            assert!(connect_async(&exp_url).await.is_err());

            // 3. Valid token succeeds, exchanges sealed envelopes, and cannot be reused.
            let sid = "pt_00000000000000000000000000000002";
            let (tok, _) = hub.mint_token_raw(sid, "dev-1", "fp-1", super::super::now_ms());
            let url = format!("ws://127.0.0.1:{port}/pty?token={tok}");
            let (mut ws, _) = connect_async(&url).await.expect("valid direct ws connect");

            // Wait briefly for server registration.
            for _ in 0..50 {
                if hub.has_active_conn(sid, "dev-1", "fp-1") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(hub.has_active_conn(sid, "dev-1", "fp-1"));

            // Reusing the same single-use token is rejected.
            assert!(connect_async(&url).await.is_err());

            // Outbound sealed frame arrives on Direct WS.
            assert!(hub.try_send_sealed(sid, "dev-1", "fp-1", "{\"sealed\":\"out\"}"));
            let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let Message::Text(txt) = msg else {
                panic!("expected text frame");
            };
            let v: Value = serde_json::from_str(&txt).unwrap();
            assert_eq!(v["type"], "ephemeral");
            assert_eq!(v["body"], "{\"sealed\":\"out\"}");

            // Inbound sealed frame reaches on_inbound callback.
            ws.send(Message::Text(
                json!({"type": "ephemeral", "body": "{\"sealed\":\"in\"}"})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            for _ in 0..50 {
                if !received.lock().unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(
                received.lock().unwrap().as_slice(),
                &[(
                    "dev-1".to_owned(),
                    "fp-1".to_owned(),
                    sid.to_owned(),
                    "{\"sealed\":\"in\"}".to_owned()
                )]
            );

            // Closing WS clears active conn and flags stream as disconnected for resync.
            let _ = ws.close(None).await;
            for _ in 0..50 {
                if !hub.has_active_conn(sid, "dev-1", "fp-1") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(!hub.has_active_conn(sid, "dev-1", "fp-1"));
            assert!(hub.take_disconnected(sid));
        });
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn direct_ws_closes_immediately_when_inbound_hook_returns_err() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_fn = {
            let s = stop.clone();
            Arc::new(move || s.load(Ordering::SeqCst))
        };
        let hub = DirectWsHub::start_on(
            ([127, 0, 0, 1], 0).into(),
            stop_fn,
            Arc::new(|_, _, _, _| Err("relay unavailable".into())),
        );
        let port = hub.port();
        let sid = "pt_00000000000000000000000000000003";
        let (tok, _) = hub.mint_token_raw(sid, "dev-1", "fp-1", super::super::now_ms());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let url = format!("ws://127.0.0.1:{port}/pty?token={tok}");
            let (mut ws, _) = connect_async(&url).await.unwrap();
            for _ in 0..50 {
                if hub.has_active_conn(sid, "dev-1", "fp-1") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(hub.has_active_conn(sid, "dev-1", "fp-1"));
            ws.send(Message::Text(
                json!({"type": "ephemeral", "body": "{\"sealed\":\"in\"}"})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
            for _ in 0..50 {
                if !hub.has_active_conn(sid, "dev-1", "fp-1") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(!hub.has_active_conn(sid, "dev-1", "fp-1"));
            assert!(hub.take_disconnected(sid));
        });
        stop.store(true, Ordering::SeqCst);
    }
}
