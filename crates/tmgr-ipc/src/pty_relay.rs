//! Versioned Manager Chat Remote Agent PTY contract (`chat.pty_relay.v1`),
//! shared by `tmgr-runner`, `tmgr-chat-relay`, Desktop (`src-tauri`), and Mobile.

use std::io::{Cursor, Read};
use std::net::{Ipv4Addr, SocketAddrV4};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chat::{RoomKind, RoomRef};

pub const PTY_RELAY_V: u8 = 1;
pub const RELAY_REQ_KIND: &str = "pty_req";
pub const RELAY_RES_KIND: &str = "pty_res";
pub const MAX_REQ_PAYLOAD_BYTES: usize = 16 * 1024;
pub const MAX_RES_PAYLOAD_BYTES: usize = 256 * 1024;
pub const MAX_INPUT_BYTES: usize = 4096;
pub const MAX_SCROLL: u32 = 1_000_000;
pub const MAX_TTL_MS: u64 = 60_000;
pub const MAX_UNACKED: u64 = 32;
pub const MIN_COLS: u16 = 1;
pub const MAX_COLS: u16 = 500;
pub const MIN_ROWS: u16 = 1;
pub const MAX_ROWS: u16 = 200;
pub const MAX_TEXT_CHARS: usize = 256;

pub const PTY_MODE_SCREEN: &str = "screen";
pub const PTY_MODE_RAW: &str = "raw";
pub const PTY_COMPRESS_NONE: &str = "none";
pub const PTY_COMPRESS_ZSTD: &str = "zstd";
pub const RAW_CODEC_RAW: &str = "raw";
pub const RAW_CODEC_ZSTD: &str = "zstd";
pub const RAW_COMPRESS_THRESHOLD: usize = 256;
pub const MAX_RAW_DECODED_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_DIRECT_ADDRS: usize = 4;

pub fn clamp_size(cols: u16, rows: u16) -> (u16, u16) {
    (
        cols.clamp(MIN_COLS, MAX_COLS),
        rows.clamp(MIN_ROWS, MAX_ROWS),
    )
}

pub fn valid_stream_id(s: &str) -> bool {
    s.strip_prefix("pt_")
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn new_stream_id() -> String {
    let mut r = [0u8; 16];
    getrandom::fill(&mut r).expect("system random source");
    let mut s = String::with_capacity(35);
    s.push_str("pt_");
    for b in r {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn new_direct_token() -> String {
    let mut r = [0u8; 32];
    getrandom::fill(&mut r).expect("system random source");
    let mut s = String::with_capacity(64);
    for b in r {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn valid_direct_token(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (o[1] & 0xC0) == 64
}

pub fn is_rfc1918_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168)
}

pub fn is_allowed_direct_ipv4(ip: Ipv4Addr) -> bool {
    if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    is_tailscale_ipv4(ip) || is_rfc1918_ipv4(ip)
}

pub fn encode_raw_chunk(raw: &[u8], allow_zstd: bool) -> (String, String) {
    if allow_zstd && raw.len() >= RAW_COMPRESS_THRESHOLD {
        if let Ok(compressed) = zstd::bulk::compress(raw, 1) {
            if compressed.len() < raw.len() {
                return (RAW_CODEC_ZSTD.to_owned(), B64.encode(compressed));
            }
        }
    }
    (RAW_CODEC_RAW.to_owned(), B64.encode(raw))
}

pub fn decode_raw_chunk(codec: &str, data_b64: &str) -> Result<Vec<u8>, String> {
    if data_b64.is_empty() || data_b64.len() > MAX_RES_PAYLOAD_BYTES {
        return Err("invalid raw pty payload size".into());
    }
    let decoded = B64
        .decode(data_b64)
        .map_err(|_| "invalid base64 raw pty payload".to_owned())?;
    match codec {
        RAW_CODEC_RAW => {
            if decoded.len() > MAX_RAW_DECODED_BYTES {
                return Err("raw pty payload exceeds size limit".into());
            }
            Ok(decoded)
        }
        RAW_CODEC_ZSTD => {
            let decoder = zstd::stream::read::Decoder::new(Cursor::new(decoded))
                .map_err(|_| "invalid zstd raw pty stream".to_owned())?;
            let mut out = Vec::new();
            let mut limited = decoder.take((MAX_RAW_DECODED_BYTES + 1) as u64);
            limited
                .read_to_end(&mut out)
                .map_err(|_| "failed to decompress zstd raw pty frame".to_owned())?;
            if out.len() > MAX_RAW_DECODED_BYTES {
                return Err("decompressed raw pty frame exceeds size limit".into());
            }
            Ok(out)
        }
        _ => Err("unsupported raw pty codec".into()),
    }
}

const MAX_ESC_BUF: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SanitizeState {
    Ground,
    Esc,
    Osc,
    OscEsc,
    DrainOsc,
    DrainOscEsc,
    Dcs,
    DcsEsc,
    DrainDcs,
    DrainDcsEsc,
}

/// Stateful byte-stream VT sanitizer that strips dangerous query sequences
/// (`OSC 52` clipboard read queries and `DECRQSS`) while preserving all normal
/// ANSI/VT, color, cursor, Mode 2026/2027, OSC 8, and OSC 7501 sequences.
#[derive(Debug, Clone)]
pub struct VtSanitizer {
    state: SanitizeState,
    buf: Vec<u8>,
}

impl Default for VtSanitizer {
    fn default() -> Self {
        Self::new()
    }
}

impl VtSanitizer {
    pub fn new() -> Self {
        Self {
            state: SanitizeState::Ground,
            buf: Vec::new(),
        }
    }

    pub fn push(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len());
        for &b in input {
            match self.state {
                SanitizeState::Ground => match b {
                    0x1b => {
                        self.buf.clear();
                        self.buf.push(b);
                        self.state = SanitizeState::Esc;
                    }
                    0x9d => {
                        self.buf.clear();
                        self.buf.push(b);
                        self.state = SanitizeState::Osc;
                    }
                    0x90 => {
                        self.buf.clear();
                        self.buf.push(b);
                        self.state = SanitizeState::Dcs;
                    }
                    _ => out.push(b),
                },
                SanitizeState::Esc => match b {
                    b']' => {
                        self.buf.push(b);
                        self.state = SanitizeState::Osc;
                    }
                    b'P' => {
                        self.buf.push(b);
                        self.state = SanitizeState::Dcs;
                    }
                    0x1b => {
                        out.extend_from_slice(&self.buf);
                        self.buf.clear();
                        self.buf.push(b);
                    }
                    _ => {
                        out.extend_from_slice(&self.buf);
                        out.push(b);
                        self.buf.clear();
                        self.state = SanitizeState::Ground;
                    }
                },
                SanitizeState::Osc => {
                    self.buf.push(b);
                    if b == 0x07 || b == 0x9c {
                        if !is_osc52_read_query(&self.buf) {
                            out.extend_from_slice(&self.buf);
                        }
                        self.buf.clear();
                        self.state = SanitizeState::Ground;
                    } else if b == 0x1b {
                        self.state = SanitizeState::OscEsc;
                    } else if self.buf.len() >= MAX_ESC_BUF {
                        self.buf.clear();
                        self.state = SanitizeState::DrainOsc;
                    }
                }
                SanitizeState::OscEsc => {
                    if b == b'\\' {
                        self.buf.push(b);
                        if !is_osc52_read_query(&self.buf) {
                            out.extend_from_slice(&self.buf);
                        }
                        self.buf.clear();
                        self.state = SanitizeState::Ground;
                    } else {
                        // Malformed ESC inside OSC: discard the unterminated OSC and start new ESC.
                        self.buf.clear();
                        self.buf.push(0x1b);
                        match b {
                            b']' => {
                                self.buf.push(b);
                                self.state = SanitizeState::Osc;
                            }
                            b'P' => {
                                self.buf.push(b);
                                self.state = SanitizeState::Dcs;
                            }
                            _ => {
                                out.extend_from_slice(&self.buf);
                                out.push(b);
                                self.buf.clear();
                                self.state = SanitizeState::Ground;
                            }
                        }
                    }
                }
                SanitizeState::DrainOsc => {
                    if b == 0x07 || b == 0x9c {
                        self.state = SanitizeState::Ground;
                    } else if b == 0x1b {
                        self.state = SanitizeState::DrainOscEsc;
                    }
                }
                SanitizeState::DrainOscEsc => {
                    if b == b'\\' || b == 0x07 || b == 0x9c {
                        self.state = SanitizeState::Ground;
                    } else if b != 0x1b {
                        self.state = SanitizeState::DrainOsc;
                    }
                }
                SanitizeState::Dcs => {
                    self.buf.push(b);
                    if b == 0x07 || b == 0x9c {
                        if !is_decrqss(&self.buf) {
                            out.extend_from_slice(&self.buf);
                        }
                        self.buf.clear();
                        self.state = SanitizeState::Ground;
                    } else if b == 0x1b {
                        self.state = SanitizeState::DcsEsc;
                    } else if is_decrqss_prefix(&self.buf) || self.buf.len() >= MAX_ESC_BUF {
                        self.buf.clear();
                        self.state = SanitizeState::DrainDcs;
                    }
                }
                SanitizeState::DcsEsc => {
                    if b == b'\\' {
                        self.buf.push(b);
                        if !is_decrqss(&self.buf) {
                            out.extend_from_slice(&self.buf);
                        }
                        self.buf.clear();
                        self.state = SanitizeState::Ground;
                    } else {
                        self.buf.clear();
                        self.buf.push(0x1b);
                        match b {
                            b']' => {
                                self.buf.push(b);
                                self.state = SanitizeState::Osc;
                            }
                            b'P' => {
                                self.buf.push(b);
                                self.state = SanitizeState::Dcs;
                            }
                            _ => {
                                out.extend_from_slice(&self.buf);
                                out.push(b);
                                self.buf.clear();
                                self.state = SanitizeState::Ground;
                            }
                        }
                    }
                }
                SanitizeState::DrainDcs => {
                    if b == 0x07 || b == 0x9c {
                        self.state = SanitizeState::Ground;
                    } else if b == 0x1b {
                        self.state = SanitizeState::DrainDcsEsc;
                    }
                }
                SanitizeState::DrainDcsEsc => {
                    if b == b'\\' || b == 0x07 || b == 0x9c {
                        self.state = SanitizeState::Ground;
                    } else if b != 0x1b {
                        self.state = SanitizeState::DrainDcs;
                    }
                }
            }
        }
        out
    }
}

fn strip_osc_framing(seq: &[u8]) -> Option<&[u8]> {
    let body = seq
        .strip_prefix(b"\x1b]")
        .or_else(|| seq.strip_prefix(&[0x9d]))?;
    body.strip_suffix(b"\x1b\\")
        .or_else(|| body.strip_suffix(&[0x07]))
        .or_else(|| body.strip_suffix(&[0x9c]))
}

fn is_osc52_read_query(seq: &[u8]) -> bool {
    let Some(body) = strip_osc_framing(seq) else {
        return false;
    };
    let Some(rest) = body.strip_prefix(b"52;") else {
        return false;
    };
    let Some(semi) = rest.iter().position(|&b| b == b';') else {
        return false;
    };
    let data = &rest[semi + 1..];
    data.trim_ascii() == b"?"
}

fn strip_dcs_framing(seq: &[u8]) -> Option<&[u8]> {
    let body = seq
        .strip_prefix(b"\x1bP")
        .or_else(|| seq.strip_prefix(&[0x90]))?;
    body.strip_suffix(b"\x1b\\")
        .or_else(|| body.strip_suffix(&[0x07]))
        .or_else(|| body.strip_suffix(&[0x9c]))
}

fn is_decrqss(seq: &[u8]) -> bool {
    strip_dcs_framing(seq).is_some_and(|body| body.starts_with(b"$q"))
}

fn is_decrqss_prefix(seq: &[u8]) -> bool {
    seq.strip_prefix(b"\x1bP")
        .or_else(|| seq.strip_prefix(&[0x90]))
        .is_some_and(|body| body.starts_with(b"$q"))
}

pub fn encode_input(bytes: &[u8]) -> Result<String, String> {
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
        return Err("invalid input size".into());
    }
    Ok(B64.encode(bytes))
}

pub fn decode_input(b64: &str) -> Result<Vec<u8>, String> {
    let max_b64 = MAX_INPUT_BYTES.div_ceil(3) * 4;
    if b64.is_empty() || b64.len() > max_b64 {
        return Err("invalid input encoding".into());
    }
    let bytes = B64
        .decode(b64)
        .map_err(|_| "invalid base64 input".to_owned())?;
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
        return Err("invalid decoded input size".into());
    }
    Ok(bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PtyRelayOp {
    Attach,
    Input,
    Resize,
    Scroll,
    Ack,
    Detach,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PtyRelayReq {
    pub v: u8,
    pub stream_id: String,
    pub op: PtyRelayOp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exp_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compress: Option<String>,
}

impl PtyRelayReq {
    pub fn attach(
        stream_id: impl Into<String>,
        room: RoomRef,
        cols: u16,
        rows: u16,
        exp_ms: u64,
    ) -> Self {
        let (cols, rows) = clamp_size(cols, rows);
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Attach,
            room: Some(room),
            cols: Some(cols),
            rows: Some(rows),
            data_b64: None,
            offset: None,
            seq: None,
            exp_ms: Some(exp_ms),
            mode: None,
            compress: None,
        }
    }

    pub fn attach_raw(
        stream_id: impl Into<String>,
        room: RoomRef,
        cols: u16,
        rows: u16,
        exp_ms: u64,
        compress: bool,
    ) -> Self {
        let mut req = Self::attach(stream_id, room, cols, rows, exp_ms);
        req.mode = Some(PTY_MODE_RAW.to_owned());
        req.compress = Some(if compress {
            PTY_COMPRESS_ZSTD.to_owned()
        } else {
            PTY_COMPRESS_NONE.to_owned()
        });
        req
    }

    pub fn input(stream_id: impl Into<String>, data_b64: String) -> Self {
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Input,
            room: None,
            cols: None,
            rows: None,
            data_b64: Some(data_b64),
            offset: None,
            seq: None,
            exp_ms: None,
            mode: None,
            compress: None,
        }
    }

    pub fn resize(stream_id: impl Into<String>, cols: u16, rows: u16) -> Self {
        let (cols, rows) = clamp_size(cols, rows);
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Resize,
            room: None,
            cols: Some(cols),
            rows: Some(rows),
            data_b64: None,
            offset: None,
            seq: None,
            exp_ms: None,
            mode: None,
            compress: None,
        }
    }

    pub fn scroll(stream_id: impl Into<String>, offset: u32) -> Self {
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Scroll,
            room: None,
            cols: None,
            rows: None,
            data_b64: None,
            offset: Some(offset.min(MAX_SCROLL)),
            seq: None,
            exp_ms: None,
            mode: None,
            compress: None,
        }
    }

    pub fn ack(stream_id: impl Into<String>, seq: u64) -> Self {
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Ack,
            room: None,
            cols: None,
            rows: None,
            data_b64: None,
            offset: None,
            seq: Some(seq),
            exp_ms: None,
            mode: None,
            compress: None,
        }
    }

    pub fn detach(stream_id: impl Into<String>) -> Self {
        Self {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            op: PtyRelayOp::Detach,
            room: None,
            cols: None,
            rows: None,
            data_b64: None,
            offset: None,
            seq: None,
            exp_ms: None,
            mode: None,
            compress: None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.v != PTY_RELAY_V {
            return Err("unsupported pty relay version".into());
        }
        if !valid_stream_id(&self.stream_id) {
            return Err("invalid pty stream id".into());
        }
        match self.op {
            PtyRelayOp::Attach => {
                let Some(room) = &self.room else {
                    return Err("attach requires room".into());
                };
                match room.kind {
                    RoomKind::Session => room.validate()?,
                    RoomKind::Manager => {
                        if !crate::chat::valid_token(&room.machine) {
                            return Err(
                                "room.machine must be 1 to 64 characters of A-Za-z0-9._-".into()
                            );
                        }
                        if let Some(session) = room.session.as_deref() {
                            if !crate::chat::valid_token(session) {
                                return Err("invalid manager session id".into());
                            }
                        }
                    }
                }
                let Some(cols) = self.cols else {
                    return Err("attach requires cols".into());
                };
                let Some(rows) = self.rows else {
                    return Err("attach requires rows".into());
                };
                if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows)
                {
                    return Err("invalid terminal size".into());
                }
                if self.exp_ms.is_none_or(|e| e == 0) {
                    return Err("attach requires exp_ms".into());
                }
                if let Some(mode) = self.mode.as_deref() {
                    if !matches!(mode, PTY_MODE_RAW | PTY_MODE_SCREEN) {
                        return Err("invalid pty mode".into());
                    }
                }
                if let Some(compress) = self.compress.as_deref() {
                    if !matches!(compress, PTY_COMPRESS_ZSTD | PTY_COMPRESS_NONE) {
                        return Err("invalid pty compression".into());
                    }
                }
                if self.data_b64.is_some() || self.offset.is_some() || self.seq.is_some() {
                    return Err("unexpected fields for attach".into());
                }
            }
            PtyRelayOp::Input => {
                let Some(data) = self.data_b64.as_deref() else {
                    return Err("input requires data_b64".into());
                };
                decode_input(data)?;
                if self.room.is_some()
                    || self.cols.is_some()
                    || self.rows.is_some()
                    || self.offset.is_some()
                    || self.seq.is_some()
                    || self.exp_ms.is_some()
                    || self.mode.is_some()
                    || self.compress.is_some()
                {
                    return Err("unexpected fields for input".into());
                }
            }
            PtyRelayOp::Resize => {
                let Some(cols) = self.cols else {
                    return Err("resize requires cols".into());
                };
                let Some(rows) = self.rows else {
                    return Err("resize requires rows".into());
                };
                if !(MIN_COLS..=MAX_COLS).contains(&cols) || !(MIN_ROWS..=MAX_ROWS).contains(&rows)
                {
                    return Err("invalid terminal size".into());
                }
                if self.room.is_some()
                    || self.data_b64.is_some()
                    || self.offset.is_some()
                    || self.seq.is_some()
                    || self.exp_ms.is_some()
                    || self.mode.is_some()
                    || self.compress.is_some()
                {
                    return Err("unexpected fields for resize".into());
                }
            }
            PtyRelayOp::Scroll => {
                let Some(offset) = self.offset else {
                    return Err("scroll requires offset".into());
                };
                if offset > MAX_SCROLL {
                    return Err("scroll offset too large".into());
                }
                if self.room.is_some()
                    || self.cols.is_some()
                    || self.rows.is_some()
                    || self.data_b64.is_some()
                    || self.seq.is_some()
                    || self.exp_ms.is_some()
                    || self.mode.is_some()
                    || self.compress.is_some()
                {
                    return Err("unexpected fields for scroll".into());
                }
            }
            PtyRelayOp::Ack => {
                if self.seq.is_none() {
                    return Err("ack requires seq".into());
                }
                if self.room.is_some()
                    || self.cols.is_some()
                    || self.rows.is_some()
                    || self.data_b64.is_some()
                    || self.offset.is_some()
                    || self.exp_ms.is_some()
                    || self.mode.is_some()
                    || self.compress.is_some()
                {
                    return Err("unexpected fields for ack".into());
                }
            }
            PtyRelayOp::Detach => {
                if self.room.is_some()
                    || self.cols.is_some()
                    || self.rows.is_some()
                    || self.data_b64.is_some()
                    || self.offset.is_some()
                    || self.seq.is_some()
                    || self.exp_ms.is_some()
                    || self.mode.is_some()
                    || self.compress.is_some()
                {
                    return Err("unexpected fields for detach".into());
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PtyRelayErrorCode {
    NotFound,
    Forbidden,
    Invalid,
    Limit,
    Expired,
    NotAttached,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PtyRelayError {
    pub code: PtyRelayErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PtyDirectHint {
    pub addrs: Vec<String>,
    pub token: String,
    pub exp_ms: u64,
}

impl PtyDirectHint {
    pub fn validate(&self) -> Result<(), String> {
        if self.addrs.is_empty() || self.addrs.len() > MAX_DIRECT_ADDRS {
            return Err("invalid direct hint address list".into());
        }
        for addr in &self.addrs {
            let parsed: SocketAddrV4 = addr
                .parse()
                .map_err(|_| "invalid direct hint address".to_owned())?;
            if parsed.port() == 0 || !is_allowed_direct_ipv4(*parsed.ip()) {
                return Err("disallowed direct hint address".into());
            }
        }
        if !valid_direct_token(&self.token) {
            return Err("invalid direct hint token".into());
        }
        if self.exp_ms == 0 {
            return Err("direct hint requires exp_ms".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PtyRelayRes {
    Attached {
        v: u8,
        stream_id: String,
        session: String,
        name: String,
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<crate::api::TaskRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direct: Option<PtyDirectHint>,
    },
    Screen {
        v: u8,
        stream_id: String,
        seq: u64,
        push: Value,
    },
    Raw {
        v: u8,
        stream_id: String,
        seq: u64,
        codec: String,
        data_b64: String,
    },
    State {
        v: u8,
        stream_id: String,
        state: String,
    },
    Closed {
        v: u8,
        stream_id: String,
        reason: String,
    },
    Error {
        v: u8,
        stream_id: String,
        error: PtyRelayError,
    },
}

fn valid_short_text(s: &str) -> bool {
    let n = s.chars().count();
    n <= MAX_TEXT_CHARS && !s.chars().any(char::is_control)
}

fn valid_state(s: &str) -> bool {
    matches!(
        s,
        "starting" | "working" | "waiting" | "blocked" | "idle" | "exited" | "unknown"
    )
}

impl PtyRelayRes {
    pub fn stream_id(&self) -> &str {
        match self {
            Self::Attached { stream_id, .. }
            | Self::Screen { stream_id, .. }
            | Self::Raw { stream_id, .. }
            | Self::State { stream_id, .. }
            | Self::Closed { stream_id, .. }
            | Self::Error { stream_id, .. } => stream_id,
        }
    }

    pub fn version(&self) -> u8 {
        match self {
            Self::Attached { v, .. }
            | Self::Screen { v, .. }
            | Self::Raw { v, .. }
            | Self::State { v, .. }
            | Self::Closed { v, .. }
            | Self::Error { v, .. } => *v,
        }
    }

    pub fn err(
        stream_id: impl Into<String>,
        code: PtyRelayErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self::Error {
            v: PTY_RELAY_V,
            stream_id: stream_id.into(),
            error: PtyRelayError {
                code,
                message: message.into(),
            },
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version() != PTY_RELAY_V {
            return Err("unsupported pty relay response version".into());
        }
        if !valid_stream_id(self.stream_id()) {
            return Err("invalid pty stream id".into());
        }
        match self {
            Self::Attached {
                session,
                name,
                state,
                direct,
                ..
            } => {
                if session.is_empty() || session.len() > 128 || !valid_short_text(name) {
                    return Err("invalid attached metadata".into());
                }
                if !valid_state(state) {
                    return Err("invalid attached state".into());
                }
                if let Some(hint) = direct {
                    hint.validate()?;
                }
            }
            Self::Screen { seq, push, .. } => {
                if *seq == 0 || !push.is_object() {
                    return Err("invalid screen frame".into());
                }
            }
            Self::Raw {
                seq,
                codec,
                data_b64,
                ..
            } => {
                if *seq == 0
                    || !matches!(codec.as_str(), RAW_CODEC_RAW | RAW_CODEC_ZSTD)
                    || data_b64.is_empty()
                    || data_b64.len() > MAX_RES_PAYLOAD_BYTES
                {
                    return Err("invalid raw frame".into());
                }
            }
            Self::State { state, .. } => {
                if !valid_state(state) {
                    return Err("invalid state value".into());
                }
            }
            Self::Closed { reason, .. } => {
                if reason.is_empty() || !valid_short_text(reason) {
                    return Err("invalid closed reason".into());
                }
            }
            Self::Error { error, .. } => {
                if error.message.is_empty() || !valid_short_text(&error.message) {
                    return Err("invalid error message".into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_room() -> RoomRef {
        RoomRef {
            kind: RoomKind::Session,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: Some("sess-123".into()),
        }
    }

    #[test]
    fn stream_id_round_trips_and_rejects_bad_ids() {
        let id = new_stream_id();
        assert!(valid_stream_id(&id));
        assert!(!valid_stream_id("sc_0123456789abcdef0123456789abcdef"));
        assert!(!valid_stream_id("pt_0123"));
        assert!(!valid_stream_id("pt_0123456789ABCDEF0123456789abcdef"));
    }

    #[test]
    fn attach_and_control_requests_validate() {
        let sid = new_stream_id();
        let attach = PtyRelayReq::attach(&sid, sample_room(), 120, 40, 1_800_000_000_000);
        assert!(attach.validate().is_ok());

        let mut mgr_room = attach.clone();
        mgr_room.room = Some(RoomRef {
            kind: RoomKind::Manager,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: None,
        });
        assert!(mgr_room.validate().is_ok());

        let mut mgr_with_sid = attach.clone();
        mgr_with_sid.room = Some(RoomRef {
            kind: RoomKind::Manager,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: Some("s_mgr123".into()),
        });
        assert!(mgr_with_sid.validate().is_ok());

        let mut bad_mgr_sid = attach.clone();
        bad_mgr_sid.room = Some(RoomRef {
            kind: RoomKind::Manager,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: Some("bad session!".into()),
        });
        assert!(bad_mgr_sid.validate().is_err());

        let mut bad_mgr_machine = attach.clone();
        bad_mgr_machine.room = Some(RoomRef {
            kind: RoomKind::Manager,
            machine: "".into(),
            session: None,
        });
        assert!(bad_mgr_machine.validate().is_err());

        let mut bad_session_room = attach.clone();
        bad_session_room.room = Some(RoomRef {
            kind: RoomKind::Session,
            machine: "aaaaaaaa-0000-4000-8000-000000000001".into(),
            session: None,
        });
        assert!(bad_session_room.validate().is_err());

        let input = PtyRelayReq::input(&sid, encode_input(b"hello\r").unwrap());
        assert!(input.validate().is_ok());
        assert_eq!(
            decode_input(input.data_b64.as_deref().unwrap()).unwrap(),
            b"hello\r"
        );

        assert!(PtyRelayReq::resize(&sid, 80, 24).validate().is_ok());
        assert!(PtyRelayReq::scroll(&sid, 12).validate().is_ok());
        assert!(PtyRelayReq::ack(&sid, 3).validate().is_ok());
        assert!(PtyRelayReq::detach(&sid).validate().is_ok());
    }

    #[test]
    fn oversized_or_malformed_input_is_rejected() {
        assert!(encode_input(&[]).is_err());
        assert!(encode_input(&vec![b'a'; MAX_INPUT_BYTES + 1]).is_err());
        assert!(decode_input("not valid base64!!!").is_err());
    }

    #[test]
    fn responses_round_trip_and_validate() {
        let sid = new_stream_id();
        let attached = PtyRelayRes::Attached {
            v: PTY_RELAY_V,
            stream_id: sid.clone(),
            session: "sess-123".into(),
            name: "TMGR-AGY".into(),
            state: "working".into(),
            task: Some(crate::api::TaskRef {
                workspace_id: 1,
                task_id: 42,
            }),
            direct: None,
        };
        let encoded = serde_json::to_value(&attached).unwrap();
        let decoded: PtyRelayRes = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, attached);
        assert!(decoded.validate().is_ok());

        let screen = PtyRelayRes::Screen {
            v: PTY_RELAY_V,
            stream_id: sid.clone(),
            seq: 1,
            push: json!({"full": true}),
        };
        assert!(screen.validate().is_ok());

        let (codec, data_b64) = encode_raw_chunk(b"\x1b[32mhello\x1b[0m", true);
        let raw = PtyRelayRes::Raw {
            v: PTY_RELAY_V,
            stream_id: sid.clone(),
            seq: 2,
            codec,
            data_b64,
        };
        assert!(raw.validate().is_ok());

        let err = PtyRelayRes::err(&sid, PtyRelayErrorCode::Forbidden, "not allowed");
        assert!(err.validate().is_ok());
    }

    #[test]
    fn raw_attach_and_direct_hint_validation() {
        let sid = new_stream_id();
        let attach = PtyRelayReq::attach_raw(&sid, sample_room(), 120, 40, 1_800_000_000_000, true);
        assert_eq!(attach.mode.as_deref(), Some("raw"));
        assert_eq!(attach.compress.as_deref(), Some("zstd"));
        assert!(attach.validate().is_ok());

        let mut bad_mode = attach.clone();
        bad_mode.mode = Some("bogus".into());
        assert!(bad_mode.validate().is_err());

        let mut bad_compress = attach.clone();
        bad_compress.compress = Some("gzip".into());
        assert!(bad_compress.validate().is_err());

        let token = new_direct_token();
        assert!(valid_direct_token(&token));
        let valid_hint = PtyDirectHint {
            addrs: vec![
                format!("{}:41234", Ipv4Addr::new(100, 64, 1, 2)),
                format!("{}:41234", Ipv4Addr::new(192, 168, 1, 50)),
            ],
            token: token.clone(),
            exp_ms: 1_800_000_030_000,
        };
        assert!(valid_hint.validate().is_ok());

        let loopback_hint = PtyDirectHint {
            addrs: vec!["127.0.0.1:41234".into()],
            token: token.clone(),
            exp_ms: 1_800_000_030_000,
        };
        assert!(loopback_hint.validate().is_err());

        let link_local_hint = PtyDirectHint {
            addrs: vec!["169.254.1.2:41234".into()],
            token,
            exp_ms: 1_800_000_030_000,
        };
        assert!(link_local_hint.validate().is_err());
    }

    #[test]
    fn zstd_threshold_round_trip_and_zip_bomb_cap() {
        // Below 256 bytes: never compressed (CRIME/BREACH protection).
        let small = vec![b'A'; RAW_COMPRESS_THRESHOLD - 1];
        let (codec, b64) = encode_raw_chunk(&small, true);
        assert_eq!(codec, RAW_CODEC_RAW);
        assert_eq!(decode_raw_chunk(&codec, &b64).unwrap(), small);

        // At/above 256 bytes compressible data: zstd compressed.
        let large = b"\x1b[32mhello world\x1b[0m\r\n".repeat(40);
        assert!(large.len() >= RAW_COMPRESS_THRESHOLD);
        let (codec, b64) = encode_raw_chunk(&large, true);
        assert_eq!(codec, RAW_CODEC_ZSTD);
        assert_eq!(decode_raw_chunk(&codec, &b64).unwrap(), large);

        // Disabled compression stays raw.
        let (codec_raw, b64_raw) = encode_raw_chunk(&large, false);
        assert_eq!(codec_raw, RAW_CODEC_RAW);
        assert_eq!(decode_raw_chunk(&codec_raw, &b64_raw).unwrap(), large);

        // Zip-bomb (> 2 MiB decompressed) is rejected cleanly.
        let bomb_raw = vec![0u8; MAX_RAW_DECODED_BYTES + 1024];
        let bomb_zstd = zstd::bulk::compress(&bomb_raw, 1).unwrap();
        let bomb_b64 = B64.encode(bomb_zstd);
        assert!(decode_raw_chunk(RAW_CODEC_ZSTD, &bomb_b64).is_err());
    }

    #[test]
    fn vt_sanitizer_strips_osc52_reads_and_decrqss_while_preserving_normal_sequences() {
        let mut s = VtSanitizer::new();
        let input = concat!(
            "\x1b[?2026h",
            "\x1b[38;5;42mHello\x1b[0m",
            "\x1b]52;c;?\x07",
            "\x1b]52;p;?\x1b\\",
            "\x1b]52;c;SGVsbG8=\x07",
            "\x1bP$qm\x1b\\",
            "\x1b]8;;https://example.com\x07link\x1b]8;;\x07",
            "\x1b]7501;ok\x07",
            "\x1b[?2026l",
        );
        let out = s.push(input.as_bytes());
        let expected = concat!(
            "\x1b[?2026h",
            "\x1b[38;5;42mHello\x1b[0m",
            "\x1b]52;c;SGVsbG8=\x07",
            "\x1b]8;;https://example.com\x07link\x1b]8;;\x07",
            "\x1b]7501;ok\x07",
            "\x1b[?2026l",
        );
        assert_eq!(String::from_utf8(out).unwrap(), expected);

        // Split across arbitrary chunk boundaries byte-by-byte.
        let mut s2 = VtSanitizer::new();
        let mut out2 = Vec::new();
        for &b in input.as_bytes() {
            out2.extend_from_slice(&s2.push(&[b]));
        }
        assert_eq!(String::from_utf8(out2).unwrap(), expected);

        // Overlong OSC (> MAX_ESC_BUF) and overlong DECRQSS are drained silently, never flushed.
        let mut s3 = VtSanitizer::new();
        let mut overlong = Vec::new();
        overlong.extend_from_slice(b"before:");
        overlong.extend_from_slice(b"\x1b]52;");
        overlong.extend_from_slice(&vec![b'c'; MAX_ESC_BUF + 512]);
        overlong.extend_from_slice(b";?\x07");
        overlong.extend_from_slice(b"mid:");
        overlong.extend_from_slice(b"\x1bP$q");
        overlong.extend_from_slice(&vec![b'm'; MAX_ESC_BUF + 512]);
        overlong.extend_from_slice(b"\x1b\\");
        overlong.extend_from_slice(b"after");
        let cleaned = s3.push(&overlong);
        assert_eq!(String::from_utf8(cleaned).unwrap(), "before:mid:after");
    }
}
