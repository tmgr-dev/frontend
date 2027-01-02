use crate::osc::{self, OscEvent};
use crate::sanitize::sanitize_text;
use std::io::Write as _;
use tmgr_ipc::api::{
    Attr, Color, Line, Modes, MouseEncoding, MouseLevel, MouseMode, Snapshot, Span, BOLD, DIM,
    INVERSE, ITALIC, UNDERLINE,
};

pub const RAW_RESYNC_SCROLLBACK_LINES: usize = 200;
pub const RAW_RESYNC_SCROLLBACK_MAX_BYTES: usize = 96 * 1024;
pub use tmgr_ipc::api::limits::{MAX_BLOCK_OUTPUT_BYTES, MAX_BLOCK_OUTPUT_LINES};

const CAPTURE_SCROLLBACK: usize = MAX_BLOCK_OUTPUT_LINES + 64;
const MAX_CSI_LEN: usize = 16;
const MAX_STRING: usize = 4096;
const MAX_OSC_EVENTS: usize = 256;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct FeedResult {
    pub replies: Vec<Vec<u8>>,
    pub bell: bool,
    pub notify: bool,
    pub sync_active: bool,
    pub sync_opened: bool,
    pub cursor_hidden: bool,
    pub cursor_hidden_opened: bool,
    pub osc: Vec<OscEvent>,
}

#[derive(Default)]
struct Signals {
    bell: bool,
    notify: bool,
    nonce: Option<String>,
    osc: Vec<OscEvent>,
}

impl vt100::Callbacks for Signals {
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.bell = true;
    }

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if params.first() == Some(&&b"9"[..]) {
            self.notify = true;
        }
        if let Some(event) = osc::parse(params, self.nonce.as_deref()) {
            if self.osc.len() < MAX_OSC_EVENTS {
                self.osc.push(event);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Query {
    Dsr,
    Status,
    Da1,
    Da2,
    Decrqm2026,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScanEvent {
    Query(Query),
    SyncUpdate(bool),
    HideCursor(bool),
    Cbt(u16),
    Cht(u16),
    Hvp(u16, u16),
    Hpr(u16),
    Vpr(u16),
    Hpa(u16),
    Scosc,
    Scorc,
    Ind,
    Nel,
    CancelPendingWrap,
    Ris,
    OscEnd,
    AltScreenEnter,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StrKind {
    Osc,
    Dcs,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DcsSub {
    Entry,
    Param,
    Inter,
    Ignore,
}

#[derive(Default)]
enum ScanState {
    #[default]
    Ground,
    Esc,
    OscEsc,
    EscInter,
    Csi(Vec<u8>),
    DcsHeader(DcsSub),
    Str {
        kind: StrKind,
        len: usize,
    },
}

fn scan_esc(b: u8, pos: usize, found: &mut Vec<(usize, ScanEvent)>) -> ScanState {
    match b {
        0x18 | 0x1a => ScanState::Ground,
        0x20..=0x2f => ScanState::EscInter,
        b'[' => ScanState::Csi(Vec::new()),
        b']' => ScanState::Str {
            kind: StrKind::Osc,
            len: 0,
        },
        b'P' => ScanState::DcsHeader(DcsSub::Entry),
        b'X' | b'^' | b'_' => ScanState::Str {
            kind: StrKind::Other,
            len: 0,
        },
        b'D' => {
            found.push((pos, ScanEvent::Ind));
            ScanState::Ground
        }
        b'E' => {
            found.push((pos, ScanEvent::Nel));
            ScanState::Ground
        }
        b'M' | b'8' => {
            found.push((pos, ScanEvent::CancelPendingWrap));
            ScanState::Ground
        }
        b'c' => {
            found.push((pos, ScanEvent::Ris));
            ScanState::Ground
        }
        0x30..=0x7e => ScanState::Ground,
        _ => ScanState::Esc,
    }
}

#[derive(Default)]
struct Scanner {
    state: ScanState,
    dropped: u64,
}

impl Scanner {
    fn scan(&mut self, bytes: &[u8]) -> (Vec<u8>, Vec<(usize, ScanEvent)>) {
        let mut found = Vec::new();
        let mut kept = Vec::with_capacity(bytes.len());
        for &b in bytes {
            let state = std::mem::take(&mut self.state);
            let mut drop = false;
            self.state = match state {
                ScanState::Ground => {
                    if b == 0x1b {
                        ScanState::Esc
                    } else {
                        if matches!(b, 0x0a..=0x0c) {
                            found.push((kept.len(), ScanEvent::CancelPendingWrap));
                        }
                        ScanState::Ground
                    }
                }
                ScanState::Esc => scan_esc(b, kept.len(), &mut found),
                ScanState::OscEsc => {
                    if b == b'\\' {
                        found.push((kept.len(), ScanEvent::OscEnd));
                        ScanState::Ground
                    } else {
                        scan_esc(b, kept.len(), &mut found)
                    }
                }
                ScanState::EscInter => match b {
                    0x1b => ScanState::Esc,
                    0x18 | 0x1a | 0x30..=0x7e => ScanState::Ground,
                    _ => ScanState::EscInter,
                },
                ScanState::Csi(mut buf) => match b {
                    0x1b => ScanState::Esc,
                    0x18 | 0x1a => ScanState::Ground,
                    0x20..=0x3f => {
                        if buf.len() < MAX_CSI_LEN {
                            buf.push(b);
                        }
                        ScanState::Csi(buf)
                    }
                    0x40..=0x7e => {
                        classify(&buf, b, kept.len(), &mut found);
                        ScanState::Ground
                    }
                    _ => ScanState::Csi(buf),
                },
                ScanState::DcsHeader(sub) => match (b, sub) {
                    (0x1b, _) => ScanState::Esc,
                    (0x18 | 0x1a, _) => ScanState::Ground,
                    (0x40..=0x7e, DcsSub::Ignore) => ScanState::DcsHeader(sub),
                    (0x40..=0x7e, _) => ScanState::Str {
                        kind: StrKind::Dcs,
                        len: 0,
                    },
                    (0x20..=0x2f, DcsSub::Ignore) => ScanState::DcsHeader(sub),
                    (0x20..=0x2f, _) => ScanState::DcsHeader(DcsSub::Inter),
                    (0x30..=0x3b, DcsSub::Entry | DcsSub::Param) => {
                        ScanState::DcsHeader(DcsSub::Param)
                    }
                    (0x3c..=0x3f, DcsSub::Entry) => ScanState::DcsHeader(DcsSub::Param),
                    (0x30..=0x3f, DcsSub::Param | DcsSub::Inter) => {
                        ScanState::DcsHeader(DcsSub::Ignore)
                    }
                    _ => ScanState::DcsHeader(sub),
                },
                ScanState::Str { kind, len } => match b {
                    0x1b if kind == StrKind::Osc => ScanState::OscEsc,
                    0x1b => ScanState::Esc,
                    0x18 | 0x1a => ScanState::Ground,
                    0x07 if kind == StrKind::Osc => {
                        found.push((kept.len(), ScanEvent::OscEnd));
                        ScanState::Ground
                    }
                    0x9c if kind == StrKind::Dcs => ScanState::Ground,
                    _ if len >= MAX_STRING => {
                        drop = true;
                        ScanState::Str { kind, len }
                    }
                    _ => ScanState::Str { kind, len: len + 1 },
                },
            };
            if drop {
                self.dropped += 1;
            } else {
                kept.push(b);
            }
        }
        (kept, found)
    }
}

fn parse_csi_count(params: &[u8]) -> Option<u16> {
    if params.len() >= MAX_CSI_LEN || !params.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if params.is_empty() {
        return Some(1);
    }
    let n = std::str::from_utf8(params)
        .ok()?
        .parse::<u16>()
        .unwrap_or(u16::MAX);
    Some(n.max(1))
}

fn parse_csi_pair(params: &[u8]) -> Option<(u16, u16)> {
    if params.len() >= MAX_CSI_LEN {
        return None;
    }
    let mut parts = params.split(|&b| b == b';');
    let first = parse_csi_count(parts.next().unwrap_or_default())?;
    let second = match parts.next() {
        Some(p) => parse_csi_count(p)?,
        None => 1,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((first, second))
}

fn classify(params: &[u8], fin: u8, pos: usize, out: &mut Vec<(usize, ScanEvent)>) {
    match (params, fin) {
        (b"6", b'n') => out.push((pos, ScanEvent::Query(Query::Dsr))),
        (b"5", b'n') => out.push((pos, ScanEvent::Query(Query::Status))),
        (b"" | b"0", b'c') => out.push((pos, ScanEvent::Query(Query::Da1))),
        (b">" | b">0", b'c') => out.push((pos, ScanEvent::Query(Query::Da2))),
        (b"?2026$", b'p') => out.push((pos, ScanEvent::Query(Query::Decrqm2026))),
        (p, b'Z') => {
            if let Some(n) = parse_csi_count(p) {
                out.push((pos, ScanEvent::Cbt(n)));
            }
        }
        (p, b'I') => {
            if let Some(n) = parse_csi_count(p) {
                out.push((pos, ScanEvent::Cht(n)));
            }
        }
        (p, b'f') => {
            if let Some((r, c)) = parse_csi_pair(p) {
                out.push((pos, ScanEvent::Hvp(r, c)));
            }
        }
        (p, b'a') => {
            if let Some(n) = parse_csi_count(p) {
                out.push((pos, ScanEvent::Hpr(n)));
            }
        }
        (p, b'e') => {
            if let Some(n) = parse_csi_count(p) {
                out.push((pos, ScanEvent::Vpr(n)));
            }
        }
        (p, b'`') => {
            if let Some(n) = parse_csi_count(p) {
                out.push((pos, ScanEvent::Hpa(n)));
            }
        }
        (b"", b's') => out.push((pos, ScanEvent::Scosc)),
        (b"", b'u') => out.push((pos, ScanEvent::Scorc)),
        (p, b'A' | b'B' | b'd') => {
            if parse_csi_count(p).is_some() {
                out.push((pos, ScanEvent::CancelPendingWrap));
            }
        }
        (p, b'h' | b'l') if p.starts_with(b"?") => {
            let set = fin == b'h';
            for item in p[1..].split(|&b| b == b';') {
                match item {
                    b"2026" => out.push((pos, ScanEvent::SyncUpdate(set))),
                    b"25" => out.push((pos, ScanEvent::HideCursor(!set))),
                    b"47" | b"1047" | b"1049" if set => out.push((pos, ScanEvent::AltScreenEnter)),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

struct BlockCapture {
    parser: Option<vt100::Parser>,
    interactive: bool,
}

impl BlockCapture {
    fn new(rows: u16, cols: u16, already_alt: bool) -> Self {
        if already_alt {
            return Self {
                parser: None,
                interactive: true,
            };
        }
        Self {
            parser: Some(vt100::Parser::new(rows, cols, CAPTURE_SCROLLBACK)),
            interactive: false,
        }
    }

    fn mark_interactive(&mut self) {
        self.interactive = true;
        self.parser = None;
    }

    fn process(&mut self, bytes: &[u8]) {
        if self.interactive {
            return;
        }
        if let Some(parser) = self.parser.as_mut() {
            parser.process(bytes);
            if parser.screen().alternate_screen() {
                self.mark_interactive();
            }
        }
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        if let Some(parser) = self.parser.as_mut() {
            parser.screen_mut().set_size(rows, cols);
        }
    }

    fn finish(self) -> crate::osc::CommandCapture {
        if self.interactive {
            return crate::osc::CommandCapture {
                output: None,
                output_truncated: false,
                interactive: true,
            };
        }
        let Some(mut parser) = self.parser else {
            return crate::osc::CommandCapture {
                output: Some(String::new()),
                output_truncated: false,
                interactive: false,
            };
        };
        let (output, output_truncated) = extract_capture_output(parser.screen_mut());
        crate::osc::CommandCapture {
            output: Some(output),
            output_truncated,
            interactive: false,
        }
    }
}

fn join_capped_tail(lines: &[String], max_bytes: usize) -> (String, bool) {
    if lines.is_empty() {
        return (String::new(), false);
    }
    let total: usize = lines.iter().map(String::len).sum::<usize>() + lines.len().saturating_sub(1);
    if total <= max_bytes {
        return (lines.join("\n"), false);
    }
    let mut kept_bytes = 0usize;
    let mut start = lines.len();
    for (idx, line) in lines.iter().enumerate().rev() {
        let add = line.len() + usize::from(start < lines.len());
        if kept_bytes + add > max_bytes {
            break;
        }
        kept_bytes += add;
        start = idx;
    }
    if start < lines.len() {
        return (lines[start..].join("\n"), true);
    }
    let last = &lines[lines.len() - 1];
    let mut cut = last.len().saturating_sub(max_bytes);
    while cut < last.len() && !last.is_char_boundary(cut) {
        cut += 1;
    }
    (last[cut..].to_string(), true)
}

fn extract_capture_output(screen: &mut vt100::Screen) -> (String, bool) {
    screen.set_scrollback(usize::MAX);
    let scroll_max = screen.scrollback();
    let (rows, cols) = screen.size();
    let rows_usize = usize::from(rows);
    let mut truncated = scroll_max >= CAPTURE_SCROLLBACK;

    let mut logical: Vec<String> = Vec::new();
    let mut prev_wrapped = false;
    let mut push_row = |text: String, wrapped: bool| {
        if prev_wrapped {
            if let Some(last) = logical.last_mut() {
                last.push_str(&text);
            } else {
                logical.push(text);
            }
        } else {
            logical.push(text);
        }
        prev_wrapped = wrapped;
    };

    let mut offset = scroll_max;
    while offset > 0 {
        let take = offset.min(rows_usize);
        screen.set_scrollback(offset);
        for (text, wrapped) in row_texts(screen, cols).take(take) {
            push_row(text, wrapped);
        }
        offset -= take;
    }
    screen.set_scrollback(0);
    for (text, wrapped) in row_texts(screen, cols) {
        push_row(text, wrapped);
    }

    while logical.last().is_some_and(String::is_empty) {
        logical.pop();
    }

    if logical.len() > MAX_BLOCK_OUTPUT_LINES {
        truncated = true;
        let drop_count = logical.len() - MAX_BLOCK_OUTPUT_LINES;
        logical.drain(..drop_count);
    }

    let (output, byte_truncated) = join_capped_tail(&logical, MAX_BLOCK_OUTPUT_BYTES);
    (output, truncated || byte_truncated)
}

pub struct ScreenModel {
    parser: vt100::Parser<Signals>,
    scanner: Scanner,
    sync_update: bool,
    osc_status_reply: bool,
    capture: Option<BlockCapture>,
}

fn clamp_dims(rows: u16, cols: u16) -> (u16, u16) {
    let (cols, rows) = crate::wire::clamp_size(cols, rows);
    (rows, cols)
}

fn clamp_cursor(screen: &vt100::Screen) -> (u16, u16) {
    let (rows, cols) = screen.size();
    let (row, col) = screen.cursor_position();
    (
        row.min(rows.saturating_sub(1)),
        col.min(cols.saturating_sub(1)),
    )
}

impl ScreenModel {
    pub fn new(rows: u16, cols: u16, scrollback: usize) -> Self {
        let (rows, cols) = clamp_dims(rows, cols);
        Self {
            parser: vt100::Parser::new_with_callbacks(rows, cols, scrollback, Signals::default()),
            scanner: Scanner::default(),
            sync_update: false,
            osc_status_reply: false,
            capture: None,
        }
    }

    pub fn set_osc_status_reply(&mut self, on: bool) {
        self.osc_status_reply = on;
    }

    pub fn set_shell_nonce(&mut self, nonce: Option<String>) {
        self.parser.callbacks_mut().nonce = nonce;
    }

    pub fn sync_update(&self) -> bool {
        self.sync_update
    }

    pub fn vt_screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    fn normalize_pending_wrap(&mut self) {
        let (_, cols) = self.parser.screen().size();
        let (_, col) = self.parser.screen().cursor_position();
        if col >= cols && cols > 0 {
            let seq = format!("\x1b[{cols}G");
            self.parser.process(seq.as_bytes());
        }
    }

    fn process_vt(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.parser.process(bytes);
        if let Some(cap) = self.capture.as_mut() {
            cap.process(bytes);
        }
    }

    fn sync_capture_from_osc(&mut self, osc_cursor: &mut usize) {
        let (rows, cols) = self.parser.screen().size();
        let alt = self.parser.screen().alternate_screen();
        let osc = &mut self.parser.callbacks_mut().osc;
        while *osc_cursor < osc.len() {
            match &mut osc[*osc_cursor] {
                OscEvent::Mark(crate::osc::Mark::CommandStart { .. }) => {
                    self.capture = Some(BlockCapture::new(rows, cols, alt));
                }
                OscEvent::Mark(crate::osc::Mark::CommandEnd { capture, .. }) => {
                    if let Some(cap) = self.capture.take() {
                        *capture = Some(cap.finish());
                    }
                }
                OscEvent::Mark(crate::osc::Mark::PromptStart { .. }) => {
                    self.capture = None;
                }
                _ => {}
            }
            *osc_cursor += 1;
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> FeedResult {
        let mut result = FeedResult::default();
        let (bytes, events) = self.scanner.scan(bytes);
        let mut start = 0;
        let mut osc_cursor = 0;
        let mut sync_opened = false;
        let mut cursor_hidden = self.parser.screen().hide_cursor();
        let mut cursor_hidden_opened = false;
        for (end, event) in events {
            if start <= end {
                self.process_vt(&bytes[start..=end]);
                start = end + 1;
            }
            match event {
                ScanEvent::Query(query) => {
                    let (row, col) = clamp_cursor(self.parser.screen());
                    result.replies.push(match query {
                        Query::Dsr => format!("\x1b[{};{}R", row + 1, col + 1).into_bytes(),
                        Query::Status => b"\x1b[0n".to_vec(),
                        Query::Da1 => b"\x1b[?62;22c".to_vec(),
                        Query::Da2 => b"\x1b[>1;10;0c".to_vec(),
                        Query::Decrqm2026 => {
                            if self.sync_update {
                                b"\x1b[?2026;1$y".to_vec()
                            } else {
                                b"\x1b[?2026;2$y".to_vec()
                            }
                        }
                    });
                }
                ScanEvent::SyncUpdate(on) => {
                    if on && !self.sync_update {
                        sync_opened = true;
                    } else if !on {
                        sync_opened = false;
                    }
                    self.sync_update = on;
                }
                ScanEvent::HideCursor(hidden) => {
                    if hidden && !cursor_hidden {
                        cursor_hidden_opened = true;
                    } else if !hidden {
                        cursor_hidden_opened = false;
                    }
                    cursor_hidden = hidden;
                }
                ScanEvent::Cbt(n) => {
                    let (_, cols) = self.parser.screen().size();
                    let (_, col) = self.parser.screen().cursor_position();
                    let col = col.min(cols.saturating_sub(1));
                    let target = if col == 0 {
                        0
                    } else {
                        let first = ((col - 1) / 8) * 8;
                        first.saturating_sub((n - 1).saturating_mul(8))
                    };
                    let seq = format!("\x1b[{}G", target + 1);
                    self.parser.process(seq.as_bytes());
                }
                ScanEvent::Cht(n) => {
                    let (_, cols) = self.parser.screen().size();
                    let (_, col) = self.parser.screen().cursor_position();
                    let col = col.min(cols.saturating_sub(1));
                    let target = ((col / 8).saturating_add(n))
                        .saturating_mul(8)
                        .min(cols.saturating_sub(1));
                    let seq = format!("\x1b[{}G", target + 1);
                    self.parser.process(seq.as_bytes());
                }
                ScanEvent::Hvp(row, col) => {
                    let seq = format!("\x1b[{row};{col}H");
                    self.parser.process(seq.as_bytes());
                }
                ScanEvent::Hpr(n) => {
                    let seq = format!("\x1b[{n}C");
                    self.parser.process(seq.as_bytes());
                }
                ScanEvent::Vpr(n) => {
                    let seq = format!("\x1b[{n}B");
                    self.parser.process(seq.as_bytes());
                    self.normalize_pending_wrap();
                }
                ScanEvent::Hpa(n) => {
                    let seq = format!("\x1b[{n}G");
                    self.parser.process(seq.as_bytes());
                }
                ScanEvent::Scosc => {
                    self.parser.process(b"\x1b7");
                }
                ScanEvent::Scorc => {
                    self.parser.process(b"\x1b8");
                    self.normalize_pending_wrap();
                }
                ScanEvent::Ind => {
                    self.parser.process(b"\n");
                    self.normalize_pending_wrap();
                }
                ScanEvent::Nel => {
                    self.parser.process(b"\r\n");
                }
                ScanEvent::CancelPendingWrap => {
                    self.normalize_pending_wrap();
                }
                ScanEvent::Ris => {
                    self.sync_update = false;
                    sync_opened = false;
                    cursor_hidden = false;
                    cursor_hidden_opened = false;
                }
                ScanEvent::OscEnd => {
                    self.sync_capture_from_osc(&mut osc_cursor);
                }
                ScanEvent::AltScreenEnter => {
                    if let Some(cap) = self.capture.as_mut() {
                        cap.mark_interactive();
                    }
                }
            }
        }
        self.process_vt(&bytes[start..]);
        self.sync_capture_from_osc(&mut osc_cursor);
        let signals = self.parser.callbacks_mut();
        result.bell = std::mem::take(&mut signals.bell);
        result.notify = std::mem::take(&mut signals.notify);
        result.osc = std::mem::take(&mut signals.osc);
        if self.osc_status_reply {
            for _ in result.osc.iter().filter(|e| **e == OscEvent::StatusQuery) {
                result.replies.push(osc::STATUS_REPLY.to_vec());
            }
        }
        result.sync_active = self.sync_update;
        result.sync_opened = self.sync_update && sync_opened;
        result.cursor_hidden = self.parser.screen().hide_cursor();
        result.cursor_hidden_opened = result.cursor_hidden && cursor_hidden_opened;
        result
    }

    pub fn seed_scrollback(&mut self, text: &str) {
        let (rows, _) = self.parser.screen().size();
        let mut bytes = Vec::with_capacity(text.len() + 64);
        for line in text.lines() {
            bytes.extend_from_slice(sanitize_text(line).as_bytes());
            bytes.extend_from_slice(b"\r\n");
        }
        bytes.resize(bytes.len() + usize::from(rows), b'\n');
        bytes.extend_from_slice(b"\x1b[H\x1b[2m-- resumed --\x1b[0m\r\n");
        self.parser.process(&bytes);
    }

    pub fn dropped_string_bytes(&self) -> u64 {
        self.scanner.dropped
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = clamp_dims(rows, cols);
        self.parser.screen_mut().set_size(rows, cols);
        if let Some(cap) = self.capture.as_mut() {
            cap.resize(rows, cols);
        }
    }

    pub fn cursor_position(&self) -> (u16, u16) {
        self.parser.screen().cursor_position()
    }

    pub fn snapshot(&mut self, scroll_offset: usize) -> Snapshot {
        let screen = self.parser.screen_mut();
        screen.set_scrollback(usize::MAX);
        let scroll_max = screen.scrollback();
        let offset = scroll_offset.min(scroll_max);
        screen.set_scrollback(offset);
        let (rows, cols) = screen.size();
        let lines = (0..rows).map(|r| build_line(screen, r, cols)).collect();
        let modes = Modes {
            app_cursor: screen.application_cursor(),
            bracketed_paste: screen.bracketed_paste(),
            alt_screen: screen.alternate_screen(),
            hide_cursor: screen.hide_cursor(),
            mouse: mouse_mode(screen),
        };
        let cursor = (offset == 0 && !modes.hide_cursor).then(|| clamp_cursor(screen));
        screen.set_scrollback(0);
        Snapshot {
            rows,
            cols,
            lines,
            cursor,
            modes,
            scroll_offset: offset,
            scroll_max,
        }
    }

    pub fn raw_resync_snapshot(
        &mut self,
        max_scrollback_lines: usize,
        max_scrollback_bytes: usize,
    ) -> Vec<u8> {
        let screen = self.parser.screen_mut();
        screen.set_scrollback(0);
        let alt_screen = screen.alternate_screen();
        let (rows, cols) = screen.size();

        let mut out = Vec::new();
        out.extend_from_slice(
            b"\x1b[0m\x1b[2J\x1b[H\x1b[?1049l\x1b[0m\x0f\x1b(B\x1b)B\x1b[r\x1b[3J\x1b[2J\x1b[H\x1b>\x1b[?1l\x1b[?2004l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[?1015l",
        );

        if alt_screen {
            let mut primary_parser = vt100::Parser::new(rows, cols, 0);
            *primary_parser.screen_mut() = screen.clone();
            primary_parser.process(b"\x1b[?1049l");
            append_scrollback_tail(
                primary_parser.screen_mut(),
                max_scrollback_lines,
                max_scrollback_bytes,
                &mut out,
            );
            out.extend_from_slice(&primary_parser.screen().contents_formatted());
            out.extend_from_slice(b"\x1b[?1049h");
            out.extend_from_slice(&screen.state_formatted());
            return out;
        }

        append_scrollback_tail(screen, max_scrollback_lines, max_scrollback_bytes, &mut out);
        out.extend_from_slice(&screen.state_formatted());
        out
    }

    pub fn text_lines(&mut self, n: Option<usize>) -> (u16, u16, u32, Vec<String>, Vec<bool>) {
        let screen = self.parser.screen_mut();
        screen.set_scrollback(usize::MAX);
        let scroll_max = screen.scrollback();
        let (rows, cols) = screen.size();
        let n = n.unwrap_or(rows as usize);
        let mut offset = n.saturating_sub(rows as usize).min(scroll_max);
        let keep = n.min(rows as usize);
        let mut out = Vec::new();
        while offset > 0 {
            let take = offset.min(rows as usize);
            screen.set_scrollback(offset);
            out.extend(row_texts(screen, cols).take(take));
            offset -= take;
        }
        screen.set_scrollback(0);
        let bottom: Vec<(String, bool)> = row_texts(screen, cols).collect();
        out.extend(bottom[bottom.len() - keep..].iter().cloned());
        let (lines, wrapped) = out.into_iter().unzip();
        (rows, cols, scroll_max as u32, lines, wrapped)
    }

    pub fn bottom_text(&self, n: usize) -> Vec<String> {
        let screen = self.parser.screen();
        let (_, cols) = screen.size();
        let mut lines: Vec<String> = screen
            .rows(0, cols)
            .map(|l| sanitize_text(l.trim_end()).into_owned())
            .collect();
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        let skip = lines.len().saturating_sub(n);
        lines.split_off(skip)
    }

    pub fn bottom_text_without_ghosts(&self, n: usize) -> Vec<String> {
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let mut lines: Vec<String> = (0..rows)
            .map(|r| sanitize_text(row_without_ghost(screen, r, cols).trim_end()).into_owned())
            .collect();
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        let skip = lines.len().saturating_sub(n);
        lines.split_off(skip)
    }

    pub fn row_leading_cell_dim(&self, row: usize) -> bool {
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let Ok(row) = u16::try_from(row) else {
            return false;
        };
        if row >= rows {
            return false;
        }
        (0..cols)
            .filter_map(|c| screen.cell(row, c))
            .find(|c| c.has_contents() && !c.contents().trim().is_empty())
            .is_some_and(vt100::Cell::dim)
    }
}

// Drops trailing dim placeholder text (e.g. a prompt suggestion), its first cell inverse under the cursor.
fn row_without_ghost(screen: &vt100::Screen, row: u16, cols: u16) -> String {
    let cells: Vec<&vt100::Cell> = (0..cols)
        .filter_map(|c| screen.cell(row, c))
        .filter(|c| !c.is_wide_continuation())
        .collect();
    let blank = |c: &vt100::Cell| !c.has_contents() || c.contents().trim().is_empty();
    let mut cut = cells.len();
    while cut > 0 && (blank(cells[cut - 1]) || cells[cut - 1].dim()) {
        cut -= 1;
    }
    let ghost = cells[cut..].iter().any(|c| c.dim() && !blank(c));
    if ghost && cut > 0 && cells[cut - 1].inverse() && !blank(cells[cut - 1]) {
        cut -= 1;
    }
    let keep = if ghost && cells[..cut].iter().any(|c| !blank(c)) {
        cut
    } else {
        cells.len()
    };
    cells[..keep]
        .iter()
        .map(|c| if c.has_contents() { c.contents() } else { " " })
        .collect()
}

fn row_texts(screen: &vt100::Screen, cols: u16) -> impl Iterator<Item = (String, bool)> + '_ {
    screen.rows(0, cols).enumerate().map(move |(r, l)| {
        let wrapped = screen.row_wrapped(r as u16);
        let text = if wrapped { l.as_str() } else { l.trim_end() };
        (sanitize_text(text).into_owned(), wrapped)
    })
}

fn mouse_mode(screen: &vt100::Screen) -> MouseMode {
    let level = match screen.mouse_protocol_mode() {
        vt100::MouseProtocolMode::None => MouseLevel::Off,
        vt100::MouseProtocolMode::Press | vt100::MouseProtocolMode::PressRelease => {
            MouseLevel::Press
        }
        vt100::MouseProtocolMode::ButtonMotion => MouseLevel::Drag,
        vt100::MouseProtocolMode::AnyMotion => MouseLevel::Any,
    };
    let encoding = match screen.mouse_protocol_encoding() {
        vt100::MouseProtocolEncoding::Default => MouseEncoding::Default,
        vt100::MouseProtocolEncoding::Utf8 => MouseEncoding::Utf8,
        vt100::MouseProtocolEncoding::Sgr => MouseEncoding::Sgr,
    };
    MouseMode { level, encoding }
}

fn convert_color(c: vt100::Color) -> Color {
    match c {
        vt100::Color::Default => Color::Default,
        vt100::Color::Idx(i) => Color::Idx(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

fn build_line(screen: &vt100::Screen, row: u16, cols: u16) -> Line {
    let mut spans: Vec<Span> = Vec::new();
    for col in 0..cols {
        let Some(cell) = screen.cell(row, col) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let mut flags = 0;
        for (on, bit) in [
            (cell.bold(), BOLD),
            (cell.dim(), DIM),
            (cell.italic(), ITALIC),
            (cell.underline(), UNDERLINE),
            (cell.inverse(), INVERSE),
        ] {
            if on {
                flags |= bit;
            }
        }
        let attr = Attr {
            fg: convert_color(cell.fgcolor()),
            bg: convert_color(cell.bgcolor()),
            flags,
        };
        let text = if cell.has_contents() {
            sanitize_text(cell.contents())
        } else {
            " ".into()
        };
        match spans.last_mut() {
            Some(last) if last.a == attr => last.t.push_str(&text),
            _ => spans.push(Span {
                a: attr,
                t: text.into_owned(),
            }),
        }
    }
    Line { spans }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CellStyle {
    fg: vt100::Color,
    bg: vt100::Color,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Default for CellStyle {
    fn default() -> Self {
        Self {
            fg: vt100::Color::Default,
            bg: vt100::Color::Default,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            inverse: false,
        }
    }
}

fn write_cell_style(out: &mut Vec<u8>, style: CellStyle) {
    if style == CellStyle::default() {
        out.extend_from_slice(b"\x1b[0m");
        return;
    }
    out.extend_from_slice(b"\x1b[0");
    if style.bold {
        out.extend_from_slice(b";1");
    }
    if style.dim {
        out.extend_from_slice(b";2");
    }
    if style.italic {
        out.extend_from_slice(b";3");
    }
    if style.underline {
        out.extend_from_slice(b";4");
    }
    if style.inverse {
        out.extend_from_slice(b";7");
    }
    match style.fg {
        vt100::Color::Default => {}
        vt100::Color::Idx(i) if i < 8 => {
            let _ = write!(out, ";{}", 30 + i);
        }
        vt100::Color::Idx(i) if i < 16 => {
            let _ = write!(out, ";{}", 90 + (i - 8));
        }
        vt100::Color::Idx(i) => {
            let _ = write!(out, ";38;5;{i}");
        }
        vt100::Color::Rgb(r, g, b) => {
            let _ = write!(out, ";38;2;{r};{g};{b}");
        }
    }
    match style.bg {
        vt100::Color::Default => {}
        vt100::Color::Idx(i) if i < 8 => {
            let _ = write!(out, ";{}", 40 + i);
        }
        vt100::Color::Idx(i) if i < 16 => {
            let _ = write!(out, ";{}", 100 + (i - 8));
        }
        vt100::Color::Idx(i) => {
            let _ = write!(out, ";48;5;{i}");
        }
        vt100::Color::Rgb(r, g, b) => {
            let _ = write!(out, ";48;2;{r};{g};{b}");
        }
    }
    out.push(b'm');
}

fn append_scrollback_tail(
    screen: &mut vt100::Screen,
    max_scrollback_lines: usize,
    max_scrollback_bytes: usize,
    out: &mut Vec<u8>,
) {
    let (rows, cols) = screen.size();
    let rows_usize = usize::from(rows);
    if rows_usize == 0 || cols == 0 || max_scrollback_lines == 0 || max_scrollback_bytes == 0 {
        return;
    }
    screen.set_scrollback(usize::MAX);
    let scroll_max = screen.scrollback();
    let target = scroll_max.min(max_scrollback_lines);
    let mut rev_lines: Vec<Vec<u8>> = Vec::new();
    let mut used_bytes = 0usize;
    let mut pos = 0usize;
    while pos < target {
        let take = (target - pos).min(rows_usize);
        let offset = pos + take;
        screen.set_scrollback(offset);
        let mut budget_hit = false;
        for r in (0..take).rev() {
            let line = format_scrollback_row(screen, r as u16, cols);
            if used_bytes + line.len() > max_scrollback_bytes {
                budget_hit = true;
                break;
            }
            used_bytes += line.len();
            rev_lines.push(line);
        }
        if budget_hit {
            break;
        }
        pos += take;
    }
    screen.set_scrollback(0);

    if !rev_lines.is_empty() {
        out.extend_from_slice(b"\x1b[?25l");
        for line in rev_lines.iter().rev() {
            out.extend_from_slice(line);
        }
        out.resize(out.len() + rows_usize.saturating_sub(1), b'\n');
    }
}

fn format_scrollback_row(screen: &vt100::Screen, row: u16, cols: u16) -> Vec<u8> {
    let mut end_col = 0u16;
    for col in 0..cols {
        let Some(cell) = screen.cell(row, col) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        if cell.has_contents()
            || cell.bgcolor() != vt100::Color::Default
            || cell.inverse()
            || cell.underline()
        {
            end_col = col + 1;
        }
    }
    let mut out = Vec::with_capacity(usize::from(end_col) + 8);
    let mut cur_style = CellStyle::default();
    for col in 0..end_col {
        let Some(cell) = screen.cell(row, col) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let style = CellStyle {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        };
        if style != cur_style {
            write_cell_style(&mut out, style);
            cur_style = style;
        }
        if cell.has_contents() {
            out.extend_from_slice(cell.contents().as_bytes());
        } else {
            out.push(b' ');
        }
    }
    if cur_style != CellStyle::default() {
        out.extend_from_slice(b"\x1b[0m");
    }
    out.extend_from_slice(b"\r\n");
    out
}

pub fn changed_lines(prev: &Snapshot, next: &Snapshot) -> Vec<usize> {
    if prev.rows != next.rows || prev.cols != next.cols || prev.lines.len() != next.lines.len() {
        return (0..next.lines.len()).collect();
    }
    (0..next.lines.len())
        .filter(|&i| prev.lines[i] != next.lines[i])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span_width(s: &Span) -> usize {
        unicode_width::UnicodeWidthStr::width(s.t.as_str())
    }

    fn model() -> ScreenModel {
        ScreenModel::new(10, 40, 5000)
    }

    #[test]
    fn seeded_text_goes_to_scrollback_and_leaves_a_dim_marker() {
        let mut m = model();
        m.seed_scrollback("one\ntwo\x1b[31m\nthree");
        let (_, _, scroll_max, lines, _) = m.text_lines(Some(500));
        assert!(scroll_max >= 3);
        let text = lines.join("\n");
        assert!(text.contains("one\ntwo?[31m\nthree"), "{text}");
        assert_eq!(m.bottom_text(10), vec!["-- resumed --"]);
        let snap = m.snapshot(0);
        let marker = &snap.lines[0].spans[0];
        assert!(marker.a.flags & DIM != 0);
        assert_clean(&snap);
    }

    fn row_text(snap: &Snapshot, r: usize) -> String {
        snap.lines[r].spans.iter().map(|s| s.t.as_str()).collect()
    }

    fn assert_clean(snap: &Snapshot) {
        for line in &snap.lines {
            for span in &line.spans {
                for c in span.t.chars() {
                    assert!(
                        !matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{feff}'),
                        "unsafe char {:?} in {:?}",
                        c,
                        span.t
                    );
                }
            }
        }
    }

    const ADVERSARIAL: &[u8] = b"hi\x1b]52;c;aGVsbG8=\x07 a\x1b]8;;http://x\x07link\x1b]8;;\x07 \x1b]0;title\x07\x1bPq#0;2;0;0;0\x1b\\ \xc2\x9b31m raw\x9b31m \xe2\x80\xaeevil\xe2\x80\xac e\xcc\x81\x01 \x1b[99999999999;99999999999H end";

    #[test]
    fn plain_text() {
        let mut m = model();
        m.feed(b"hello\r\nworld");
        let s = m.snapshot(0);
        assert_eq!(row_text(&s, 0).trim_end(), "hello");
        assert_eq!(row_text(&s, 1).trim_end(), "world");
        assert_eq!(s.lines.len(), 10);
        assert_eq!(row_text(&s, 0).chars().count(), 40);
        assert_eq!(s.cursor, Some((1, 5)));
    }

    #[test]
    fn colours_16_256_truecolor() {
        let mut m = model();
        m.feed(b"\x1b[31ma\x1b[38;5;200mb\x1b[38;2;1;2;3mc\x1b[44md");
        let s = m.snapshot(0);
        let sp = &s.lines[0].spans;
        assert_eq!(sp[0].a.fg, Color::Idx(1));
        assert_eq!(sp[1].a.fg, Color::Idx(200));
        assert_eq!(sp[2].a.fg, Color::Rgb(1, 2, 3));
        assert_eq!(sp[3].a.bg, Color::Idx(4));
        assert_eq!(sp[3].t, "d");
    }

    #[test]
    fn attrs_merge_into_spans() {
        let mut m = model();
        m.feed(b"\x1b[1mab\x1b[7mcd\x1b[0mef");
        let s = m.snapshot(0);
        let sp = &s.lines[0].spans;
        assert_eq!(sp[0].t, "ab");
        assert_eq!(sp[0].a.flags, BOLD);
        assert_eq!(sp[1].t, "cd");
        assert_eq!(sp[1].a.flags, BOLD | INVERSE);
        assert_eq!(sp[2].a.flags, 0);
        assert!(sp[2].t.starts_with("ef "));
        assert_eq!(sp.len(), 3);
    }

    #[test]
    fn wide_chars_keep_cell_count() {
        let mut m = model();
        m.feed("世界x".as_bytes());
        let s = m.snapshot(0);
        let text = row_text(&s, 0);
        assert!(text.starts_with("世界x"));
        let width: usize = s.lines[0].spans.iter().map(span_width).sum();
        assert_eq!(width, 40);
    }

    #[test]
    fn adversarial_input_is_sanitized() {
        let mut m = model();
        m.feed(ADVERSARIAL);
        let s = m.snapshot(0);
        assert_clean(&s);
        let all: String = (0..10).map(|r| row_text(&s, r)).collect();
        assert!(!all.contains("aGVsbG8"));
        assert!(!all.contains("title"));
    }

    #[test]
    fn fragmentation_does_not_change_snapshot() {
        let mut whole = model();
        whole.feed(ADVERSARIAL);
        let mut bytewise = model();
        for b in ADVERSARIAL {
            bytewise.feed(&[*b]);
        }
        assert_eq!(whole.snapshot(0), bytewise.snapshot(0));
    }

    #[test]
    fn c1_csi_is_not_a_csi_for_the_parser() {
        let mut m = model();
        let r = m.feed(b"\x9b6n\xc2\x9b6n");
        assert!(r.replies.is_empty());
        assert_clean(&m.snapshot(0));
    }

    #[test]
    fn dsr_uses_cursor_after_preceding_bytes() {
        let mut m = model();
        let r = m.feed(b"\r\n\r\nabc\x1b[6n");
        assert_eq!(r.replies, vec![b"\x1b[3;4R".to_vec()]);
    }

    #[test]
    fn dsr_midstream_sees_only_earlier_bytes() {
        let mut m = model();
        let r = m.feed(b"ab\x1b[6ncdef\x1b[6n");
        assert_eq!(
            r.replies,
            vec![b"\x1b[1;3R".to_vec(), b"\x1b[1;7R".to_vec()]
        );
    }

    #[test]
    fn split_query_answered_once() {
        let mut m = model();
        let a = m.feed(b"x\x1b[");
        let b = m.feed(b"6n");
        assert!(a.replies.is_empty());
        assert_eq!(b.replies, vec![b"\x1b[1;2R".to_vec()]);
    }

    #[test]
    fn device_queries() {
        let mut m = model();
        assert_eq!(m.feed(b"\x1b[5n").replies, vec![b"\x1b[0n".to_vec()]);
        assert_eq!(m.feed(b"\x1b[c").replies, vec![b"\x1b[?62;22c".to_vec()]);
        assert_eq!(m.feed(b"\x1b[0c").replies, vec![b"\x1b[?62;22c".to_vec()]);
        assert_eq!(m.feed(b"\x1b[>c").replies, vec![b"\x1b[>1;10;0c".to_vec()]);
        assert_eq!(m.feed(b"\x1b[>0c").replies, vec![b"\x1b[>1;10;0c".to_vec()]);
        assert!(m.feed(b"\x1b[7n\x1b[?6n\x1b[1c").replies.is_empty());
    }

    #[test]
    fn queries_inside_strings_are_ignored() {
        let mut m = model();
        assert!(m.feed(b"\x1b]0;x[6n\x07\x1bPx[6n\x1b\\").replies.is_empty());
        let mut m = model();
        let r = m.feed(b"\x1bP1;2\x1b\\\x1b[6n");
        assert_eq!(r.replies.len(), 1);
    }

    #[test]
    fn osc_color_query_gets_no_reply() {
        let mut m = model();
        let r = m.feed(b"\x1b]11;?\x07\x1b]10;?\x1b\\");
        assert!(r.replies.is_empty());
        assert!(!r.bell);
    }

    #[test]
    fn bell_and_notify_flags() {
        let mut m = model();
        assert!(!m.feed(b"\x1b]0;t\x07").bell);
        assert!(m.feed(b"x\x07").bell);
        assert!(!m.feed(b"y").bell);
        let r = m.feed(b"\x1b]9;done\x07");
        assert!(r.notify && !r.bell);
        let r = m.feed(b"\x1b]9;done\x1b\\");
        assert!(r.notify && !r.bell);
        let mut m = model();
        m.feed(b"\x1b]9;sp");
        assert!(m.feed(b"lit\x07").notify);
    }

    #[test]
    fn scrollback_snapshot() {
        let mut m = ScreenModel::new(10, 40, 5000);
        for i in 0..100 {
            m.feed(format!("line {i}\r\n").as_bytes());
        }
        let live = m.snapshot(0);
        let back = m.snapshot(20);
        assert!(back.scroll_max >= 90);
        assert_eq!(back.scroll_offset, 20);
        assert_eq!(back.cursor, None);
        assert_ne!(row_text(&back, 0), row_text(&live, 0));
        assert!(
            row_text(&back, 0).starts_with("line 7"),
            "{}",
            row_text(&back, 0)
        );
        assert_eq!(m.snapshot(0), live);
        assert_eq!(m.snapshot(1_000_000).scroll_offset, back.scroll_max);
    }

    #[test]
    fn text_lines_flag_soft_wraps_only() {
        let mut m = ScreenModel::new(5, 4, 100);
        m.feed(b"abcdefghij\r\nwxyz\r\nq");
        let (_, _, _, lines, wrapped) = m.text_lines(None);
        assert_eq!(lines, ["abcd", "efgh", "ij", "wxyz", "q"]);
        assert_eq!(wrapped, [true, true, false, false, false]);
    }

    #[test]
    fn a_space_at_the_wrap_point_stays_in_the_wrapped_row() {
        let mut m = ScreenModel::new(5, 4, 100);
        m.feed(b"abc def");
        let (_, _, _, lines, wrapped) = m.text_lines(None);
        assert_eq!(lines[..2], ["abc ", "def"]);
        assert_eq!(wrapped[..2], [true, false]);
        m.feed(b"\r\nxyz \r\nq");
        let (_, _, _, lines, _) = m.text_lines(None);
        assert!(lines.contains(&"xyz".to_string()));
    }

    #[test]
    fn modes_from_parser() {
        let mut m = model();
        assert_eq!(
            m.snapshot(0).modes,
            Modes {
                app_cursor: false,
                bracketed_paste: false,
                alt_screen: false,
                hide_cursor: false,
                mouse: Default::default()
            }
        );
        m.feed(b"\x1b[?1049h\x1b[?1h\x1b[?2004h\x1b[?25l");
        let s = m.snapshot(0);
        assert_eq!(
            s.modes,
            Modes {
                app_cursor: true,
                bracketed_paste: true,
                alt_screen: true,
                hide_cursor: true,
                mouse: Default::default()
            }
        );
        assert_eq!(s.cursor, None);
    }

    #[test]
    fn resize_clamps() {
        let mut m = ScreenModel::new(0, 0, 10);
        let s = m.snapshot(0);
        assert_eq!((s.rows, s.cols), (24, 80));
        m.resize(9999, 9999);
        let s = m.snapshot(0);
        assert_eq!((s.rows, s.cols), (200, 500));
        m.resize(0, 0);
        assert_eq!((m.snapshot(0).rows, m.snapshot(0).cols), (24, 80));
        m.resize(1, 1);
        assert_eq!((m.snapshot(0).rows, m.snapshot(0).cols), (2, 2));
        let big = ScreenModel::new(1000, 1000, 0).snapshot(0);
        assert_eq!((big.rows, big.cols), (200, 500));
    }

    #[test]
    fn wide_chars_do_not_panic_on_degenerate_sizes() {
        for (rows, cols) in [(0, 0), (1, 1), (0, 1), (1, 0), (24, 0), (0, 80)] {
            let mut m = ScreenModel::new(rows, cols, 10);
            m.feed("世界\u{1f600}x\r\n".repeat(50).as_bytes());
            m.snapshot(0);
            m.resize(rows, cols);
            m.feed("世界".as_bytes());
            m.snapshot(0);
        }
    }

    #[test]
    fn huge_params_do_not_panic() {
        let mut m = model();
        m.feed(b"\x1b[99999999999;99999999999H\x1b[99999999999A\x1b[99999999999@x\x1b[99999999999;99999999999r");
        m.snapshot(0);
        m.resize(3, 3);
        m.feed(b"\x1b[99999999999;1H\x1b[6n");
        m.snapshot(0);
    }

    #[test]
    fn changed_lines_diff() {
        let mut m = model();
        m.feed(b"one\r\ntwo");
        let a = m.snapshot(0);
        m.feed(b"\x1b[2;1Hxyz");
        let b = m.snapshot(0);
        assert_eq!(changed_lines(&a, &b), vec![1]);
        m.resize(5, 40);
        let c = m.snapshot(0);
        assert_eq!(changed_lines(&b, &c), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn dim_placeholder_after_the_prompt_is_not_input() {
        let mut m = model();
        m.feed(
            "\x1b[38;5;246m\u{276f}\u{a0}\x1b[39m\x1b[7mh\x1b[27m\x1b[2mow to restart?\x1b[22m\r\n"
                .as_bytes(),
        );
        m.feed("\x1b[2m  status line\x1b[22m".as_bytes());
        assert_eq!(
            m.bottom_text_without_ghosts(10),
            vec!["\u{276f}".to_string(), "  status line".to_string()]
        );
        assert_eq!(m.bottom_text(10)[0], "\u{276f}\u{a0}how to restart?");
    }

    #[test]
    fn typed_text_after_the_prompt_stays() {
        let mut m = model();
        m.feed("\x1b[38;5;246m\u{276f}\u{a0}\x1b[38;5;231mreal draft\x1b[7m \x1b[27m".as_bytes());
        assert_eq!(
            m.bottom_text_without_ghosts(10),
            vec!["\u{276f}\u{a0}real draft".to_string()]
        );
    }

    #[test]
    fn bottom_text_trims_and_sanitizes() {
        let mut m = model();
        m.feed("a   \r\n\r\nb\u{202e}c\u{61c}d  \r\nlast".as_bytes());
        assert_eq!(
            m.bottom_text(2),
            vec!["b?c?d".to_string(), "last".to_string()]
        );
        assert_eq!(m.bottom_text(100).len(), 4);
    }

    #[test]
    fn compact_serde_roundtrip() {
        let mut m = model();
        m.feed(b"\x1b[31mhi\x1b[38;2;1;2;3mx");
        let s = m.snapshot(0);
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"f\":1"), "{json}");
        assert!(json.contains("\"f\":[1,2,3]"), "{json}");
        assert!(json.contains("\"b\":null"), "{json}");
        let back: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    fn feed_endless(m: &mut ScreenModel, head: &[u8], term: &[u8]) {
        let chunk = vec![b'a'; 64 * 1024];
        m.feed(head);
        for _ in 0..(50 * 16) {
            m.feed(&chunk);
        }
        m.feed(term);
        m.feed(b"hello");
    }

    fn assert_hello_and_bounded(m: &mut ScreenModel) {
        let s = m.snapshot(0);
        assert_eq!(row_text(&s, 0).trim_end(), "hello");
        let dropped = m.dropped_string_bytes();
        assert!(dropped >= 50 * 1024 * 1024 - MAX_STRING as u64, "{dropped}");
    }

    #[test]
    fn endless_osc_is_cut_and_terminated_by_bel() {
        let mut m = model();
        feed_endless(&mut m, b"\x1b]0;", b"\x07");
        assert_hello_and_bounded(&mut m);
    }

    #[test]
    fn endless_osc_is_cut_and_terminated_by_st() {
        let mut m = model();
        feed_endless(&mut m, b"\x1b]0;", b"\x1b\\");
        assert_hello_and_bounded(&mut m);
    }

    #[test]
    fn endless_dcs_is_cut_and_terminated_by_st() {
        let mut m = model();
        feed_endless(&mut m, b"\x1bPq", b"\x1b\\");
        assert_hello_and_bounded(&mut m);
    }

    #[test]
    fn endless_apc_is_cut_and_terminated_by_st() {
        let mut m = model();
        feed_endless(&mut m, b"\x1b_G", b"\x1b\\");
        assert_hello_and_bounded(&mut m);
    }

    #[test]
    fn endless_dcs_is_terminated_by_raw_9c() {
        let mut m = model();
        feed_endless(&mut m, b"\x1bPq", b"\x9c");
        assert_hello_and_bounded(&mut m);
    }

    #[test]
    fn short_strings_are_untouched_and_long_ones_do_not_swallow_the_next() {
        let mut m = model();
        let mut long = b"\x1b]9;".to_vec();
        long.extend(std::iter::repeat_n(b'a', MAX_STRING * 2));
        long.push(0x07);
        assert!(m.feed(&long).notify);
        assert_eq!(m.dropped_string_bytes(), MAX_STRING as u64 + 2);
        let r = m.feed(b"\x1b]9;hi\x07");
        assert!(r.notify);
        assert!(m.feed(b"\x1b[6n").replies.len() == 1);
    }

    #[test]
    fn endless_osc_after_esc_c0_is_cut() {
        let mut m = model();
        feed_endless(&mut m, b"\x1b\x00]0;", b"\x07");
        assert_hello_and_bounded(&mut m);
    }

    #[test]
    fn endless_osc_after_double_esc_is_cut() {
        let mut m = model();
        feed_endless(&mut m, b"\x1b\x1b]0;", b"\x07");
        assert_hello_and_bounded(&mut m);
    }

    #[test]
    fn endless_dcs_with_c0_in_entry_is_cut() {
        let mut m = model();
        feed_endless(&mut m, b"\x1bP\x00\x01q", b"\x1b\\");
        assert_hello_and_bounded(&mut m);
    }

    #[test]
    fn can_and_sub_cancel_a_pending_escape() {
        for cancel in [0x18u8, 0x1a] {
            let mut m = model();
            let mut head = vec![0x1b, cancel];
            head.extend_from_slice(b"]0;");
            m.feed(&head);
            m.feed(&vec![b'a'; MAX_STRING * 4]);
            assert_eq!(m.dropped_string_bytes(), 0);
        }
    }

    #[test]
    fn can_ends_a_string_and_following_osc_is_cut_again() {
        let mut m = model();
        let mut v = b"\x1b]0;x\x18".to_vec();
        v.extend_from_slice(b"\x1b]0;");
        v.extend(std::iter::repeat_n(b'a', MAX_STRING * 4));
        m.feed(&v);
        assert!(m.dropped_string_bytes() >= (MAX_STRING * 3) as u64);
    }

    #[derive(Default)]
    struct Recorder {
        osc_bytes: usize,
        puts: usize,
        max_in_string: usize,
        queries: usize,
    }

    impl vte::Perform for Recorder {
        fn osc_dispatch(&mut self, params: &[&[u8]], _: bool) {
            let n: usize = params.iter().map(|p| p.len()).sum();
            self.osc_bytes = self.osc_bytes.max(n);
            self.max_in_string = self.max_in_string.max(n);
        }
        fn hook(&mut self, _: &vte::Params, _: &[u8], _: bool, _: char) {
            self.puts = 0;
        }
        fn put(&mut self, _: u8) {
            self.puts += 1;
            self.max_in_string = self.max_in_string.max(self.puts);
        }
        fn csi_dispatch(&mut self, params: &vte::Params, inter: &[u8], ignore: bool, action: char) {
            let p: Vec<Vec<u16>> = params.iter().map(|g| g.to_vec()).collect();
            let hit = !ignore
                && (matches!(
                    (inter, p.as_slice(), action),
                    ([], [x], 'n') if x == &[6] || x == &[5]
                ) || matches!((inter, p.as_slice(), action), ([] | [b'>'], [x], 'c') if x == &[0]));
            if hit {
                self.queries += 1;
            }
        }
    }

    struct Xorshift(u64);

    impl Xorshift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    #[test]
    fn filter_bounds_strings_as_seen_by_an_independent_vte() {
        const DANGEROUS: &[u8] = b"\x1b[]PX^_\\\x07\x00\x18\x1a\x9c\x90 0123;a\x7f!?";
        let mut rng = Xorshift(0x9e37_79b9_7f4a_7c15);
        let run = vec![b'a'; 1024 * 1024];
        for _ in 0..300 {
            let n = 1 + (rng.next() % 10) as usize;
            let mut head: Vec<u8> = (0..n)
                .map(|_| DANGEROUS[(rng.next() % DANGEROUS.len() as u64) as usize])
                .collect();
            head.extend_from_slice(&run);
            head.extend_from_slice(b"\x07\x1b\\");
            let mut scanner = Scanner::default();
            let (kept, _) = scanner.scan(&head);
            let mut rec = Recorder::default();
            let mut parser = vte::Parser::new();
            parser.advance(&mut rec, &kept);
            assert!(
                rec.max_in_string <= MAX_STRING + 16,
                "{:?}: {}",
                &head[..n],
                rec.max_in_string
            );
        }
    }

    #[test]
    fn query_detection_agrees_with_an_independent_vte() {
        const ALPHA: &[u8] = b"\x1b[]PX^_\\\x07\x00\x18\x1a\x9c\x90 0156;>?ncA\x7f";
        let mut rng = Xorshift(0x1234_5678_9abc_def1);
        for _ in 0..20000 {
            let n = 1 + (rng.next() % 24) as usize;
            let v: Vec<u8> = (0..n)
                .map(|_| ALPHA[(rng.next() % ALPHA.len() as u64) as usize])
                .collect();
            let (_, found) = Scanner::default().scan(&v);
            let queries = found
                .iter()
                .filter(|(_, e)| matches!(e, ScanEvent::Query(_)))
                .count();
            let mut rec = Recorder::default();
            vte::Parser::new().advance(&mut rec, &v);
            assert_eq!(queries, rec.queries, "{v:?}");
        }
    }

    #[test]
    fn decrqm_2026_and_sync_update_stream_order() {
        let mut m = model();
        assert!(!m.sync_update());
        assert_eq!(
            m.feed(b"\x1b[?2026$p").replies,
            vec![b"\x1b[?2026;2$y".to_vec()]
        );

        let r = m.feed(b"\x1b[?2026h\x1b[?2026$p");
        assert!(m.sync_update());
        assert!(r.sync_active && r.sync_opened);
        assert_eq!(r.replies, vec![b"\x1b[?2026;1$y".to_vec()]);

        let r = m.feed(b"\x1b[?2026lmid\x1b[?2026h");
        assert!(m.sync_update());
        assert!(r.sync_active && r.sync_opened);

        let r = m.feed(b"\x1b[?2026l\x1b[?2026$p");
        assert!(!m.sync_update());
        assert!(!r.sync_active && !r.sync_opened);
        assert_eq!(r.replies, vec![b"\x1b[?2026;2$y".to_vec()]);
    }

    #[test]
    fn sync_and_hide_cursor_compound_split_and_ris() {
        let mut m = model();
        let a = m.feed(b"\x1b[?25;");
        assert!(!a.cursor_hidden && !a.sync_active);
        let b = m.feed(b"2026l");
        assert!(b.cursor_hidden && b.cursor_hidden_opened);
        assert!(!b.sync_active && !b.sync_opened);

        let c = m.feed(b"\x1b[?2026;25h");
        assert!(c.sync_active && c.sync_opened);
        assert!(!c.cursor_hidden && !c.cursor_hidden_opened);

        let d = m.feed(b"\x1b[?25l\x1bc");
        assert!(!m.sync_update());
        assert!(!d.sync_active && !d.sync_opened);
        assert!(!d.cursor_hidden && !d.cursor_hidden_opened);

        // Repeated ?2026h / ?25l without an intervening off-transition do not re-open.
        let e = m.feed(b"\x1b[?2026h\x1b[?25l");
        assert!(e.sync_active && e.sync_opened);
        assert!(e.cursor_hidden && e.cursor_hidden_opened);
        let f = m.feed(b"\x1b[?2026h\x1b[?25l");
        assert!(f.sync_active && !f.sync_opened);
        assert!(f.cursor_hidden && !f.cursor_hidden_opened);
    }

    #[test]
    fn cbt_moves_cursor_back_to_tab_stop_and_prevents_stale_right_tail() {
        let mut m = ScreenModel::new(10, 80, 100);
        // Exact agy mid-line Russian edit sequence from live capture:
        // Prompt has 75 chars (cols 0..75), cursor positioned at col 55.
        let prefix = "a".repeat(55);
        let tail = "направо и буквы спра"; // 20 chars -> cols 55..75
        m.feed(format!("{prefix}{tail}").as_bytes());
        m.feed(b"\x1b[1;56H"); // 1-based col 56 == 0-based col 55
        assert_eq!(m.cursor_position(), (0, 55));

        // Event 351: insert 'п', rewrite tail (cursor reaches col 76), then CBT 3 -> col 56.
        m.feed("\x1b[?25lпнаправо и буквы спра\x1b[3Z\x1b[?25h".as_bytes());
        assert_eq!(m.cursor_position(), (0, 56));

        // Event 353: next keystroke inserts 'р' at col 56 and rewrites tail with CUB 20.
        m.feed("\x1b[?25lрнаправо и буквы спра\x1b[20D\x1b[?25h".as_bytes());
        assert_eq!(m.cursor_position(), (0, 57));

        let snap = m.snapshot(0);
        let expected = format!("{prefix}пр{tail}");
        assert_eq!(row_text(&snap, 0).trim_end(), expected);
    }

    #[test]
    fn cbt_and_cht_edge_cases_and_bytewise_splits() {
        // Default/zero/huge counts, pending-wrap, inline following text, and malformed CSI ignored.
        let mut m = ScreenModel::new(4, 80, 10);
        m.feed(b"\x1b[1;20H\x1b[Z"); // col 19 -> 16
        assert_eq!(m.cursor_position(), (0, 16));
        m.feed(b"\x1b[0Z"); // col 16 -> 8
        assert_eq!(m.cursor_position(), (0, 8));
        m.feed(b"\x1b[999999Z"); // clamps to 0
        assert_eq!(m.cursor_position(), (0, 0));
        m.feed(b"\x1b[Z"); // stays at 0
        assert_eq!(m.cursor_position(), (0, 0));

        // CHT forward tab stops
        m.feed(b"\x1b[I"); // 0 -> 8
        assert_eq!(m.cursor_position(), (0, 8));
        m.feed(b"\x1b[2I"); // 8 -> 24
        assert_eq!(m.cursor_position(), (0, 24));
        m.feed(b"\x1b[999999I"); // clamps to cols-1 (79)
        assert_eq!(m.cursor_position(), (0, 79));

        // Pending-wrap at final column (col 80 on 80-col screen) tabs back to col 72.
        let mut wrap = ScreenModel::new(4, 80, 10);
        wrap.feed("x".repeat(80).as_bytes());
        wrap.feed(b"\x1b[Z");
        assert_eq!(wrap.cursor_position(), (0, 72));

        // Inline text immediately after CBT in same chunk lands at the tab stop, not old col.
        let mut inline = ScreenModel::new(4, 80, 10);
        inline.feed(b"0123456789ABCDEF\x1b[Z!");
        assert_eq!(inline.cursor_position(), (0, 9));
        assert_eq!(
            row_text(&inline.snapshot(0), 0).trim_end(),
            "01234567!9ABCDEF"
        );

        // Split across every byte boundary produces identical result.
        let stream = b"0123456789ABCDEF\x1b[2ZXY\x1b[2IZ";
        let mut whole = ScreenModel::new(4, 80, 10);
        whole.feed(stream);
        let mut bytewise = ScreenModel::new(4, 80, 10);
        for &b in stream {
            bytewise.feed(&[b]);
        }
        assert_eq!(whole.snapshot(0), bytewise.snapshot(0));

        // Malformed / private / multi-param CSI Z or I are ignored.
        let mut bad = ScreenModel::new(4, 80, 10);
        bad.feed(b"\x1b[1;20H\x1b[?3Z\x1b[1;2Z\x1b[ 2Z\x1b[?2I\x1b[1;2I");
        assert_eq!(bad.cursor_position(), (0, 19));
    }

    #[test]
    fn pending_wrap_normalized_on_vertical_moves_and_clamped_in_snapshot_and_dsr() {
        // Core 1-line-drop repro: abcd\nX on a 4-col screen must place X on row 1, not row 2.
        let mut m = ScreenModel::new(5, 4, 10);
        m.feed(b"abcd\nX");
        let snap = m.snapshot(0);
        assert_eq!(row_text(&snap, 0).trim_end(), "abcd");
        assert_eq!(row_text(&snap, 1).trim_end(), "   X");
        assert_eq!(row_text(&snap, 2).trim_end(), "");
        assert_eq!(snap.cursor, Some((1, 3)));

        // Pending wrap MUST survive across chunk boundaries so printable text still wraps normally.
        let mut split = ScreenModel::new(5, 4, 10);
        split.feed(b"abcd");
        assert_eq!(split.snapshot(0).cursor, Some((0, 3)));
        assert_eq!(split.feed(b"\x1b[6n").replies, vec![b"\x1b[1;4R".to_vec()]);
        split.feed(b"X");
        let s2 = split.snapshot(0);
        assert_eq!(row_text(&s2, 0), "abcd");
        assert_eq!(row_text(&s2, 1).trim_end(), "X");
        assert_eq!(s2.cursor, Some((1, 1)));

        // VT (0x0b), FF (0x0c), IND (ESC D), CUD (CSI B), CUU (CSI A), VPA (CSI d), VPR (CSI e),
        // RI (ESC M), DECRC (ESC 8), and SCORC (CSI u) all cancel pending wrap.
        for seq in [
            &b"abcd\x0bX"[..],
            &b"abcd\x0cX"[..],
            &b"abcd\x1bDX"[..],
            &b"abcd\x1b[BX"[..],
            &b"abcd\x1b[2dX"[..],
            &b"abcd\x1b[eX"[..],
        ] {
            let mut t = ScreenModel::new(5, 4, 10);
            t.feed(seq);
            let s = t.snapshot(0);
            assert_eq!(row_text(&s, 1).trim_end(), "   X", "seq={seq:?}");
            assert_eq!(row_text(&s, 2).trim_end(), "", "seq={seq:?}");
        }

        // CUU and RI from row 1 with pending wrap place X at row 0 col 3, not row 1 col 0.
        for seq in [&b"\x1b[2;1Habcd\x1b[AX"[..], &b"\x1b[2;1Habcd\x1bMX"[..]] {
            let mut t = ScreenModel::new(5, 4, 10);
            t.feed(seq);
            let s = t.snapshot(0);
            assert_eq!(row_text(&s, 0).trim_end(), "   X", "seq={seq:?}");
        }

        // DECRC (ESC 8) and SCORC (CSI u) after saving in pending-wrap cancel wrap pending.
        for (save, restore) in [
            (&b"\x1b7"[..], &b"\x1b8"[..]),
            (&b"\x1b[s"[..], &b"\x1b[u"[..]),
        ] {
            let mut t = ScreenModel::new(5, 4, 10);
            t.feed(b"abcd");
            t.feed(save);
            t.feed(b"\x1b[3;1Hfoo");
            t.feed(restore);
            t.feed(b"Z");
            let s = t.snapshot(0);
            assert_eq!(row_text(&s, 0), "abcZ");
            assert_eq!(row_text(&s, 1).trim_end(), "");
        }
    }

    #[test]
    fn missing_vt100_cursor_csi_and_esc_sequences_and_strict_scosc_scorc() {
        let mut m = ScreenModel::new(6, 20, 10);
        // HVP (CSI r;c f), HPR (CSI n a), VPR (CSI n e), HPA (CSI n `)
        m.feed(b"\x1b[2;5fA\x1b[2aB\x1b[2eC\x1b[1`D");
        let snap = m.snapshot(0);
        assert_eq!(row_text(&snap, 1).trim_end(), "    A  B");
        assert_eq!(row_text(&snap, 3).trim_end(), "D       C");

        // NEL (ESC E) moves to col 0 of next row.
        m.feed(b"\x1b[1;10H\x1bE!");
        assert_eq!(row_text(&m.snapshot(0), 1).chars().next(), Some('!'));

        // Strict empty CSI s / CSI u must NOT trigger on Kitty (>5u, <u, ?u) or DEC margins (1;10s).
        let mut strict = ScreenModel::new(6, 20, 10);
        strict.feed(b"\x1b[2;4H\x1b[s\x1b[4;8H\x1b[1;10s\x1b[>5u\x1b[<u\x1b[?u");
        assert_eq!(strict.snapshot(0).cursor, Some((3, 7)));
        strict.feed(b"\x1b[u");
        assert_eq!(strict.snapshot(0).cursor, Some((1, 3)));

        // Bytewise split equivalence.
        let stream = b"\x1b[2;3fX\x1b[s\x1b[2aY\x1b[1eZ\x1b[u\x1b[5`W\x1bD!\x1bE?";
        let mut whole = ScreenModel::new(6, 20, 10);
        whole.feed(stream);
        let mut bytewise = ScreenModel::new(6, 20, 10);
        for &b in stream {
            bytewise.feed(&[b]);
        }
        assert_eq!(whole.snapshot(0), bytewise.snapshot(0));
    }

    #[test]
    fn osc_status_events_arrive_with_either_terminator() {
        use crate::osc::{State, StatusReport};
        let mut m = model();
        let fr = m.feed(b"\x1b]7501;state=working:app=npm\x1b\\x\x1b]7501;state=done\x07");
        assert_eq!(fr.osc.len(), 2);
        let OscEvent::Status(StatusReport { state, app, .. }) = &fr.osc[0] else {
            panic!("{:?}", fr.osc)
        };
        assert_eq!(*state, Some(State::Working));
        assert_eq!(app.as_deref(), Some("npm"));
        assert!(m.feed(b"plain").osc.is_empty());
    }

    #[test]
    fn osc_marks_need_the_nonce() {
        let mut m = model();
        assert!(m.feed(b"\x1b]133;B;tmgr=7\x1b\\").osc.is_empty());
        m.set_shell_nonce(Some("7".into()));
        assert_eq!(
            m.feed(b"\x1b]133;B;tmgr=7\x07\x1b]133;B;tmgr=8\x07").osc,
            vec![OscEvent::Mark(crate::osc::Mark::InputStart)]
        );
        let fr = m.feed(b"\x1b]133;D;3;tmgr=7\x1b\\");
        assert_eq!(
            fr.osc,
            vec![OscEvent::Mark(crate::osc::Mark::CommandEnd {
                exit: Some(3),
                capture: None,
            })]
        );
    }

    #[test]
    fn osc_status_query_is_answered_only_when_enabled() {
        let mut m = model();
        let fr = m.feed(b"\x1b]7501;?\x1b\\");
        assert!(fr.replies.is_empty());
        assert_eq!(fr.osc, vec![OscEvent::StatusQuery]);
        m.set_osc_status_reply(true);
        let fr = m.feed(b"\x1b]7501;?\x07");
        assert_eq!(fr.replies, vec![osc::STATUS_REPLY.to_vec()]);
    }

    #[test]
    fn osc_notify_still_works_and_split_feeds_parse() {
        let mut m = model();
        assert!(m.feed(b"\x1b]9;hi\x07").notify);
        assert!(m.feed(b"\x1b]7501;state=id").osc.is_empty());
        assert_eq!(m.feed(b"le\x07").osc.len(), 1);
    }

    #[test]
    fn raw_resync_snapshot_preserves_scrollback_tail_sgr_wide_and_modes() {
        let mut m = ScreenModel::new(6, 20, 500);
        // Line 0: standard 8-color + bright + bold/italic/underline/inverse
        m.feed(b"\x1b[1;3;4;7;31;102mS0\x1b[0m\r\n");
        // Line 1: 256-color + RGB + dim
        m.feed(b"\x1b[2;38;5;208;48;2;10;20;30mS1\x1b[0m\r\n");
        // Line 2: full-width 20-col row (must not emit spurious blank row)
        m.feed(b"12345678901234567890\r\n");
        // Line 3: wide CJK characters
        m.feed("日本語ok\r\n".as_bytes());
        // Push 10 more lines so lines 0..8 are in scrollback and 8..14 are visible.
        for i in 4..14 {
            m.feed(format!("line-{i:02}\r\n").as_bytes());
        }
        m.feed(b"\x1b[?1h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?25lLIVE>");

        let snap =
            m.raw_resync_snapshot(RAW_RESYNC_SCROLLBACK_LINES, RAW_RESYNC_SCROLLBACK_MAX_BYTES);
        assert_eq!(m.vt_screen().scrollback(), 0);

        let mut client = vt100::Parser::new(6, 20, 500);
        client.process(&snap);

        assert_eq!(client.screen().contents(), m.vt_screen().contents());
        assert_eq!(
            client.screen().cursor_position(),
            m.vt_screen().cursor_position()
        );
        assert!(client.screen().hide_cursor());
        assert!(client.screen().application_cursor());
        assert!(client.screen().bracketed_paste());
        assert_eq!(
            client.screen().mouse_protocol_mode(),
            vt100::MouseProtocolMode::PressRelease
        );
        assert_eq!(
            client.screen().mouse_protocol_encoding(),
            vt100::MouseProtocolEncoding::Sgr
        );

        client.screen_mut().set_scrollback(usize::MAX);
        let sb_len = client.screen().scrollback();
        assert_eq!(
            sb_len, 9,
            "all 9 scrolled-off rows must appear with zero gaps"
        );
        let c0 = client.screen().cell(0, 0).unwrap();
        assert_eq!(c0.contents(), "S");
        assert!(c0.bold() && c0.italic() && c0.underline() && c0.inverse());
        assert_eq!(c0.fgcolor(), vt100::Color::Idx(1));
        assert_eq!(c0.bgcolor(), vt100::Color::Idx(10));

        let c1 = client.screen().cell(1, 0).unwrap();
        assert_eq!(c1.contents(), "S");
        assert!(c1.dim());
        assert_eq!(c1.fgcolor(), vt100::Color::Idx(208));
        assert_eq!(c1.bgcolor(), vt100::Color::Rgb(10, 20, 30));

        assert_eq!(
            client.screen().rows(0, 20).nth(2).unwrap(),
            "12345678901234567890"
        );
        assert_eq!(client.screen().rows(0, 20).nth(3).unwrap(), "日本語ok");
        assert_eq!(client.screen().rows(0, 20).nth(4).unwrap(), "line-04");
        client.screen_mut().set_scrollback(0);

        // Byte budget cap keeps only the newest scrollback rows that fit.
        let capped = m.raw_resync_snapshot(RAW_RESYNC_SCROLLBACK_LINES, 25);
        let mut client_cap = vt100::Parser::new(6, 20, 500);
        client_cap.process(&capped);
        assert_eq!(client_cap.screen().contents(), m.vt_screen().contents());
        client_cap.screen_mut().set_scrollback(usize::MAX);
        let cap_sb = client_cap.screen().scrollback();
        assert!(
            (1..9).contains(&cap_sb),
            "expected byte-capped scrollback, got {cap_sb}"
        );
        assert!(client_cap.screen().rows(0, 20).any(|r| r == "line-08"));
        assert!(!client_cap.screen().rows(0, 20).any(|r| r == "S0"));
    }

    #[test]
    fn raw_resync_snapshot_preserves_primary_under_alt_screen_and_resets_stale_modes() {
        // 1. Server has primary scrollback + primary screen with cursor mid-screen
        //    and non-default SGR, then enters alternate screen.
        let mut m = ScreenModel::new(6, 20, 500);
        for i in 0..8 {
            m.feed(format!("prim-{i:02}\r\n").as_bytes());
        }
        m.feed(b"shell$ \r\nabcdef\x1b[4;3H\x1b[31m\x1b[?1049h\x1b[36mALT-VIEW\x1b[0m");

        let snap =
            m.raw_resync_snapshot(RAW_RESYNC_SCROLLBACK_LINES, RAW_RESYNC_SCROLLBACK_MAX_BYTES);
        assert!(m.vt_screen().alternate_screen());

        // Client starts with stale primary SGR + DEC Special Graphics charset saved under
        // alt screen + stale input modes, then receives only the snapshot.
        let mut client = vt100::Parser::new(6, 20, 500);
        client.process(
            b"\x1b[33;41m\x1b(0\x1b)0\x0e\x1b[?1049h\x1b=\x1b[?1h\x1b[?2004h\x1b[?1003h\x1b[?1006h",
        );
        client.process(&snap);

        assert!(client.screen().alternate_screen());
        assert!(client.screen().contents().contains("ALT-VIEW"));
        assert!(!client.screen().application_keypad());
        assert!(!client.screen().application_cursor());
        assert!(!client.screen().bracketed_paste());
        assert_eq!(
            client.screen().mouse_protocol_mode(),
            vt100::MouseProtocolMode::None
        );
        assert_eq!(
            client.screen().mouse_protocol_encoding(),
            vt100::MouseProtocolEncoding::Default
        );

        // Live exit from alternate screen (NO second resync) reveals preserved primary,
        // cursor position, rendition, and scrollback.
        m.feed(b"\x1b[?1049lX");
        client.process(b"\x1b[?1049lX");
        assert!(!client.screen().alternate_screen());
        assert_eq!(client.screen().contents(), m.vt_screen().contents());
        assert_eq!(
            client.screen().cursor_position(),
            m.vt_screen().cursor_position()
        );
        let written = client.screen().cell(3, 2).unwrap();
        assert_eq!(written.contents(), "X");
        assert_eq!(written.fgcolor(), vt100::Color::Idx(1));
        client.screen_mut().set_scrollback(usize::MAX);
        assert!(
            client.screen().scrollback() > 0,
            "primary scrollback must survive live alt-screen exit"
        );
        assert!(client.screen().rows(0, 20).any(|r| r == "prim-00"));
        let sb_cell = client.screen().cell(0, 0).unwrap();
        assert_eq!(sb_cell.fgcolor(), vt100::Color::Default);
        assert_eq!(sb_cell.bgcolor(), vt100::Color::Default);
        client.screen_mut().set_scrollback(0);
    }

    fn extract_command_end(
        events: &[OscEvent],
    ) -> Option<(Option<i32>, Option<crate::osc::CommandCapture>)> {
        events.iter().find_map(|e| match e {
            OscEvent::Mark(crate::osc::Mark::CommandEnd { exit, capture }) => {
                Some((*exit, capture.clone()))
            }
            _ => None,
        })
    }

    #[test]
    fn block_output_captures_fast_80_line_command_in_single_feed() {
        let mut m = ScreenModel::new(24, 80, 5000);
        m.set_shell_nonce(Some("nonce1".into()));

        let mut payload = String::from("\x1b]133;A;tmgr=nonce1;cwd=/tmp\x1b\\$ ls -la\r\n");
        payload.push_str("\x1b]133;C;tmgr=nonce1;cmdline_url=ls%20-la\x1b\\");
        let expected: Vec<String> = (1..=80)
            .map(|i| format!("entry-{i:03} file_{i}.txt"))
            .collect();
        for line in &expected {
            payload.push_str(line);
            payload.push_str("\r\n");
        }
        payload.push_str("\x1b]133;D;0;tmgr=nonce1\x1b\\\x1b]133;A;tmgr=nonce1;cwd=/tmp\x1b\\$ ");

        let fr = m.feed(payload.as_bytes());
        let (exit, cap) = extract_command_end(&fr.osc).expect("CommandEnd expected");
        assert_eq!(exit, Some(0));
        let cap = cap.expect("CommandCapture expected");
        assert!(!cap.interactive);
        assert!(!cap.output_truncated);
        assert_eq!(cap.output.as_deref(), Some(expected.join("\n").as_str()));
    }

    #[test]
    fn block_output_captures_identical_80_line_command_twice_in_a_row() {
        let mut m = ScreenModel::new(24, 80, 5000);
        m.set_shell_nonce(Some("nonce2".into()));

        let expected: Vec<String> = (1..=80)
            .map(|i| format!("-rw-r--r-- file_{i:02}.rs"))
            .collect();
        let expected_text = expected.join("\n");

        for run in 0..2 {
            let mut payload = String::from("\x1b]133;C;tmgr=nonce2;cmdline_url=ls%20-la\x1b\\");
            for line in &expected {
                payload.push_str(line);
                payload.push_str("\r\n");
            }
            payload
                .push_str("\x1b]133;D;0;tmgr=nonce2\x1b\\\x1b]133;A;tmgr=nonce2;cwd=/tmp\x1b\\$ ");

            let fr = m.feed(payload.as_bytes());
            let (_, cap) = extract_command_end(&fr.osc).expect("CommandEnd expected");
            let cap = cap.expect("CommandCapture expected");
            assert!(!cap.interactive, "run {run}");
            assert!(!cap.output_truncated, "run {run}");
            assert_eq!(
                cap.output.as_deref(),
                Some(expected_text.as_str()),
                "run {run}"
            );
        }
    }

    #[test]
    fn block_output_captures_silent_command_as_some_empty() {
        let mut m = ScreenModel::new(24, 80, 5000);
        m.set_shell_nonce(Some("nonce3".into()));

        let fr =
            m.feed(b"\x1b]133;C;tmgr=nonce3;cmdline_url=true\x1b\\\x1b]133;D;0;tmgr=nonce3\x1b\\");
        let (exit, cap) = extract_command_end(&fr.osc).expect("CommandEnd expected");
        assert_eq!(exit, Some(0));
        let cap = cap.expect("CommandCapture expected");
        assert!(!cap.interactive);
        assert!(!cap.output_truncated);
        assert_eq!(cap.output.as_deref(), Some(""));
    }

    #[test]
    fn block_output_marks_alt_screen_command_interactive_with_no_output() {
        let mut m = ScreenModel::new(24, 80, 5000);
        m.set_shell_nonce(Some("nonce4".into()));

        let fr = m.feed(
            b"\x1b]133;C;tmgr=nonce4;cmdline_url=vim\x1b\\\x1b[?1049hTUI FRAME\r\n\x1b[?1049l\x1b]133;D;0;tmgr=nonce4\x1b\\",
        );
        let (exit, cap) = extract_command_end(&fr.osc).expect("CommandEnd expected");
        assert_eq!(exit, Some(0));
        let cap = cap.expect("CommandCapture expected");
        assert!(cap.interactive);
        assert!(!cap.output_truncated);
        assert_eq!(cap.output, None);
    }

    #[test]
    fn block_output_caps_huge_output_within_line_and_byte_limits() {
        let mut m = ScreenModel::new(24, 120, 5000);
        m.set_shell_nonce(Some("nonce5".into()));

        let mut payload = String::from("\x1b]133;C;tmgr=nonce5;cmdline_url=seq\x1b\\");
        for i in 1..=3000 {
            payload.push_str(&format!("line-{i:04} {}\r\n", "x".repeat(90)));
        }
        payload.push_str("\x1b]133;D;0;tmgr=nonce5\x1b\\");

        let fr = m.feed(payload.as_bytes());
        let (_, cap) = extract_command_end(&fr.osc).expect("CommandEnd expected");
        let cap = cap.expect("CommandCapture expected");
        assert!(!cap.interactive);
        assert!(cap.output_truncated);
        let out = cap.output.expect("capped output expected");
        assert!(out.len() <= MAX_BLOCK_OUTPUT_BYTES, "len={}", out.len());
        assert!(out.lines().count() <= MAX_BLOCK_OUTPUT_LINES);
        assert!(out.ends_with(&format!("line-3000 {}", "x".repeat(90))));
    }
}
