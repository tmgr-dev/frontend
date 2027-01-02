use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;

pub const STATUS_REPLY: &[u8] = b"\x1b]7501;?:states=idle,working,done,blocked,error,clear\x1b\\";

pub const MAX_RECORDS: usize = 16;
const MAX_TEXT: usize = 256;
const MAX_PATH: usize = 4096;
const MAX_COMMAND: usize = 4096;
const MAX_SEGMENTS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Permission,
    Question,
    Auth,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusReport {
    pub id: Option<String>,
    /// `None` means `clear`.
    pub state: Option<State>,
    pub kind: Option<Kind>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandCapture {
    pub output: Option<String>,
    pub output_truncated: bool,
    pub interactive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    PromptStart {
        cwd: Option<String>,
        native: bool,
    },
    InputStart,
    CommandStart {
        command: String,
    },
    CommandEnd {
        exit: Option<i32>,
        capture: Option<CommandCapture>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OscEvent {
    Status(StatusReport),
    StatusQuery,
    Mark(Mark),
}

pub fn parse(params: &[&[u8]], nonce: Option<&str>) -> Option<OscEvent> {
    match *params.first()? {
        b"7501" => parse_status(&params[1..]),
        b"133" => parse_mark(&params[1..], nonce?),
        _ => None,
    }
}

fn value_charset_ok(v: &str) -> bool {
    v.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b',' | b'+' | b'/' | b'=' | b'-')
    })
}

fn segment_ok(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-'))
}

fn id_ok(id: &str) -> bool {
    let n = id.split('/').count();
    n <= MAX_SEGMENTS && id.split('/').all(segment_ok)
}

fn decode_text(v: &str) -> Option<Result<String, ()>> {
    let bytes = STANDARD
        .decode(v)
        .or_else(|_| STANDARD_NO_PAD.decode(v))
        .ok()?;
    if bytes.len() > MAX_TEXT {
        return None;
    }
    let s = String::from_utf8(bytes).ok()?;
    if s.chars().any(char::is_control) {
        return Some(Err(()));
    }
    Some(Ok(s))
}

fn parse_status(rest: &[&[u8]]) -> Option<OscEvent> {
    let payload = rest.join(&b';');
    if payload == b"?" {
        return Some(OscEvent::StatusQuery);
    }
    let payload = std::str::from_utf8(&payload).ok()?;
    let mut state: Option<Option<State>> = None;
    let mut id = None;
    let mut kind = None;
    let mut progress = None;
    let mut app = None;
    let mut title = None;
    let mut msg = None;
    for pair in payload.split(':') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if !value_charset_ok(value) {
            if key == "id" {
                return None;
            }
            continue;
        }
        match key {
            "state" => {
                state = match value {
                    "idle" => Some(Some(State::Idle)),
                    "working" => Some(Some(State::Working)),
                    "done" => Some(Some(State::Done)),
                    "blocked" => Some(Some(State::Blocked)),
                    "error" => Some(Some(State::Error)),
                    "clear" => Some(None),
                    _ => state,
                }
            }
            "id" => {
                if !id_ok(value) {
                    return None;
                }
                id = Some(value.to_string());
            }
            "kind" => {
                kind = match value {
                    "permission" => Some(Kind::Permission),
                    "question" => Some(Kind::Question),
                    "auth" => Some(Kind::Auth),
                    _ => kind,
                }
            }
            "progress" => {
                if let Ok(p) = value.parse::<u8>() {
                    if p <= 100 {
                        progress = Some(p);
                    }
                }
            }
            "app" => {
                if segment_ok(value) {
                    app = Some(value.to_string());
                }
            }
            "title" | "msg" => match decode_text(value) {
                Some(Ok(s)) => {
                    if key == "title" {
                        title = Some(s);
                    } else {
                        msg = Some(s);
                    }
                }
                Some(Err(())) => return None,
                None => {}
            },
            _ => {}
        }
    }
    let state = state?;
    if state != Some(State::Blocked) {
        kind = None;
    }
    Some(OscEvent::Status(StatusReport {
        id,
        state,
        kind,
        progress,
        app,
        title,
        msg,
    }))
}

fn nonce_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn percent_decode(s: &[u8]) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn parse_mark(rest: &[&[u8]], nonce: &str) -> Option<OscEvent> {
    if nonce.is_empty() {
        return None;
    }
    let kind = match *rest.first()? {
        b"A" => b'A',
        b"B" => b'B',
        b"C" => b'C',
        b"D" => b'D',
        _ => return None,
    };
    let mut authed = false;
    let mut cwd = None;
    let mut command = None;
    let mut exit = None;
    let mut native = false;
    for p in &rest[1..] {
        if let Some(n) = p.strip_prefix(b"tmgr=") {
            authed = nonce_eq(n, nonce.as_bytes());
        } else if kind == b'A' && *p == b"sugg=1" {
            native = true;
        } else if let Some(v) = p.strip_prefix(b"cwd=") {
            let path = percent_decode(v)?;
            if path.len() > MAX_PATH || !path.starts_with('/') || path.contains('\0') {
                return None;
            }
            cwd = Some(path);
        } else if let Some(v) = p.strip_prefix(b"cmdline_url=") {
            let cmd = percent_decode(v)?;
            if cmd.len() > MAX_COMMAND
                || cmd
                    .chars()
                    .any(|c| c.is_control() && c != '\t' && c != '\n')
            {
                return None;
            }
            command = Some(cmd);
        } else if kind == b'D' && !p.contains(&b'=') {
            exit = std::str::from_utf8(p)
                .ok()
                .and_then(|s| s.parse::<i32>().ok());
        }
    }
    if !authed {
        return None;
    }
    Some(OscEvent::Mark(match kind {
        b'A' => Mark::PromptStart { cwd, native },
        b'B' => Mark::InputStart,
        b'C' => Mark::CommandStart {
            command: command.unwrap_or_default(),
        },
        _ => Mark::CommandEnd {
            exit,
            capture: None,
        },
    }))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: Option<String>,
    pub state: State,
    pub kind: Option<Kind>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
    pub updated_ms: u64,
}

impl Record {
    fn same_content(&self, o: &Record) -> bool {
        self.id == o.id
            && self.state == o.state
            && self.kind == o.kind
            && self.progress == o.progress
            && self.app == o.app
            && self.title == o.title
            && self.msg == o.msg
    }
}

#[derive(Debug, Default)]
pub struct ProgramStatus {
    records: Vec<Record>,
}

fn is_child(id: &Option<String>, parent: &str) -> bool {
    id.as_deref()
        .is_some_and(|i| i.strip_prefix(parent).is_some_and(|r| r.starts_with('/')))
}

impl ProgramStatus {
    pub fn apply(&mut self, report: StatusReport, now_ms: u64) -> bool {
        let Some(state) = report.state else {
            let before = self.records.len();
            match &report.id {
                None => self.records.clear(),
                Some(id) => self
                    .records
                    .retain(|r| r.id.as_deref() != Some(id) && !is_child(&r.id, id)),
            }
            return self.records.len() != before;
        };
        let rec = Record {
            id: report.id,
            state,
            kind: report.kind,
            progress: report.progress,
            app: report.app,
            title: report.title,
            msg: report.msg,
            updated_ms: now_ms,
        };
        match self.records.iter_mut().find(|r| r.id == rec.id) {
            Some(existing) => {
                if existing.same_content(&rec) {
                    false
                } else {
                    *existing = rec;
                    true
                }
            }
            None => {
                if self.records.len() >= MAX_RECORDS {
                    return false;
                }
                self.records.push(rec);
                true
            }
        }
    }

    fn drop_active(&mut self) -> bool {
        let before = self.records.len();
        self.records
            .retain(|r| !matches!(r.state, State::Working | State::Blocked));
        self.records.len() != before
    }

    pub fn on_prompt(&mut self) -> bool {
        self.drop_active()
    }

    pub fn on_exit(&mut self) -> bool {
        self.drop_active()
    }

    pub fn blocked(&self) -> Option<Record> {
        self.records()
            .into_iter()
            .find(|r| r.state == State::Blocked)
    }

    pub fn records(&self) -> Vec<Record> {
        let mut out = self.records.clone();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub command: String,
    pub cwd: Option<String>,
    pub started_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedCmd {
    pub command: String,
    pub cwd: Option<String>,
    pub exit: Option<i32>,
    pub started_ms: u64,
    pub duration_ms: u64,
    pub output: Option<String>,
    pub output_truncated: bool,
    pub interactive: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ShellTracker {
    pub at_prompt: bool,
    pub cwd: Option<String>,
    pub running: Option<Cmd>,
    pub last: Option<FinishedCmd>,
    pub last_seq: u64,
    pub integration: bool,
    pub native_suggest: bool,
    pub input_anchor: Option<(u16, u16)>,
}

impl ShellTracker {
    pub fn new(cwd: Option<String>) -> Self {
        Self {
            cwd,
            ..Self::default()
        }
    }

    pub fn set_input_anchor(&mut self, anchor: Option<(u16, u16)>) {
        self.input_anchor = anchor;
    }

    pub fn on_mark(&mut self, mark: Mark, now_ms: u64) -> Option<FinishedCmd> {
        self.integration = true;
        match mark {
            Mark::PromptStart { cwd, native } => {
                if cwd.is_some() {
                    self.cwd = cwd;
                }
                self.native_suggest = native;
                self.at_prompt = false;
                self.input_anchor = None;
                self.running = None;
                None
            }
            Mark::InputStart => {
                self.at_prompt = true;
                None
            }
            Mark::CommandStart { command } => {
                self.at_prompt = false;
                self.input_anchor = None;
                self.running = Some(Cmd {
                    command,
                    cwd: self.cwd.clone(),
                    started_ms: now_ms,
                });
                None
            }
            Mark::CommandEnd { exit, capture } => {
                self.at_prompt = false;
                self.input_anchor = None;
                let cmd = self.running.take()?;
                let cap = capture.unwrap_or_default();
                let fin = FinishedCmd {
                    duration_ms: now_ms.saturating_sub(cmd.started_ms),
                    command: cmd.command,
                    cwd: cmd.cwd,
                    exit,
                    started_ms: cmd.started_ms,
                    output: cap.output,
                    output_truncated: cap.output_truncated,
                    interactive: cap.interactive,
                };
                self.last_seq = self.last_seq.wrapping_add(1);
                self.last = Some(fin.clone());
                Some(fin)
            }
        }
    }
}

pub fn input_line(screen: &vt100::Screen, anchor: (u16, u16)) -> String {
    let (rows, cols) = screen.size();
    let (crow, ccol) = screen.cursor_position();
    let (arow, acol) = anchor;
    if arow >= rows || (crow, ccol) < (arow, acol) {
        return String::new();
    }
    let mut out = String::new();
    for row in arow..=crow.min(rows - 1) {
        let from = if row == arow { acol } else { 0 };
        let to = if row == crow { ccol.min(cols) } else { cols };
        let mut line = String::new();
        for col in from..to {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            if cell.has_contents() {
                line.push_str(cell.contents());
            } else {
                line.push(' ');
            }
        }
        let wrapped = row != crow && screen.row_wrapped(row);
        if !wrapped {
            line.truncate(line.trim_end_matches(' ').len());
        }
        out.push_str(&line);
        if row != crow && !wrapped {
            out.push('\n');
        }
        if out.len() >= MAX_COMMAND {
            break;
        }
    }
    if out.len() > MAX_COMMAND {
        let mut cut = MAX_COMMAND;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Vec<&[u8]> {
        s.split(';').map(str::as_bytes).collect()
    }

    fn status(s: &str) -> Option<StatusReport> {
        match parse(&p(s), None) {
            Some(OscEvent::Status(r)) => Some(r),
            _ => None,
        }
    }

    fn b64(s: &str) -> String {
        STANDARD.encode(s)
    }

    #[test]
    fn minimal_report() {
        let r = status("7501;state=working").unwrap();
        assert_eq!(r.state, Some(State::Working));
        assert_eq!(r.id, None);
    }

    #[test]
    fn full_report_and_last_value_wins() {
        let s = format!(
            "7501;state=idle:state=blocked:id=a/b:kind=question:progress=5:progress=42:app=npm:title={}:msg={}",
            b64("Build"),
            b64("hello")
        );
        let r = status(&s).unwrap();
        assert_eq!(r.state, Some(State::Blocked));
        assert_eq!(r.id.as_deref(), Some("a/b"));
        assert_eq!(r.kind, Some(Kind::Question));
        assert_eq!(r.progress, Some(42));
        assert_eq!(r.app.as_deref(), Some("npm"));
        assert_eq!(r.title.as_deref(), Some("Build"));
        assert_eq!(r.msg.as_deref(), Some("hello"));
    }

    #[test]
    fn missing_or_bad_state_drops_report() {
        assert!(status("7501;app=npm").is_none());
        assert!(status("7501;state=bogus").is_none());
        assert!(status("7501;").is_none());
    }

    #[test]
    fn malformed_pairs_and_unknown_keys_are_skipped() {
        let r = status("7501;junk:state=done:future=1:=x:progress=abc").unwrap();
        assert_eq!(r.state, Some(State::Done));
        assert_eq!(r.progress, None);
    }

    #[test]
    fn value_charset_is_enforced() {
        assert!(status("7501;state=working:app=a b").unwrap().app.is_none());
        assert!(status("7501;state=working:app=a\x07b")
            .unwrap()
            .app
            .is_none());
        assert!(status("7501;state=wor king").is_none());
    }

    #[test]
    fn id_rules() {
        assert!(status("7501;state=idle:id=a/b/c/d").is_some());
        assert!(status("7501;state=idle:id=a/b/c/d/e").is_none());
        assert!(status("7501;state=idle:id=a//b").is_none());
        assert!(status("7501;state=idle:id=/a").is_none());
        assert!(status("7501;state=idle:id=a/").is_none());
        assert!(status("7501;state=idle:id=a=b").is_none());
        let long = "x".repeat(33);
        assert!(status(&format!("7501;state=idle:id={long}")).is_none());
        assert!(status(&format!("7501;state=idle:id={}", "x".repeat(32))).is_some());
    }

    #[test]
    fn kind_only_with_blocked() {
        assert_eq!(status("7501;state=working:kind=auth").unwrap().kind, None);
        assert_eq!(
            status("7501;state=blocked:kind=auth").unwrap().kind,
            Some(Kind::Auth)
        );
        assert_eq!(status("7501;state=blocked:kind=nope").unwrap().kind, None);
    }

    #[test]
    fn progress_bounds() {
        assert_eq!(
            status("7501;state=working:progress=100").unwrap().progress,
            Some(100)
        );
        assert_eq!(
            status("7501;state=working:progress=0").unwrap().progress,
            Some(0)
        );
        assert_eq!(
            status("7501;state=working:progress=101").unwrap().progress,
            None
        );
        assert_eq!(
            status("7501;state=working:progress=-1").unwrap().progress,
            None
        );
    }

    #[test]
    fn title_control_chars_drop_whole_report() {
        for bad in ["a\nb", "a\x1bb", "a\x7fb", "a\u{85}b", "a\x00b"] {
            let s = format!("7501;state=working:title={}", b64(bad));
            assert!(status(&s).is_none(), "{bad:?}");
        }
        let s = format!("7501;state=working:msg={}", b64("tab\there"));
        assert!(status(&s).is_none());
        let s = format!("7501;state=working:title={}", b64("héllo ✓"));
        assert_eq!(status(&s).unwrap().title.as_deref(), Some("héllo ✓"));
    }

    #[test]
    fn title_length_and_encoding_limits() {
        let s = format!("7501;state=working:title={}", b64(&"a".repeat(256)));
        assert!(status(&s).unwrap().title.is_some());
        let s = format!("7501;state=working:title={}", b64(&"a".repeat(257)));
        assert!(status(&s).unwrap().title.is_none());
        let s = format!("7501;state=working:title={}", STANDARD.encode([0xff, 0xfe]));
        assert!(status(&s).unwrap().title.is_none());
        assert!(status("7501;state=working:title=!!!")
            .unwrap()
            .title
            .is_none());
    }

    #[test]
    fn semicolon_inside_payload_fails_charset() {
        let params: Vec<&[u8]> = vec![b"7501", b"state=working", b"app=npm"];
        assert_eq!(parse(&params, None), None);
        let params: Vec<&[u8]> = vec![b"7501", b"app=npm:state=working"];
        assert!(parse(&params, None).is_some());
    }

    #[test]
    fn query() {
        assert_eq!(parse(&p("7501;?"), None), Some(OscEvent::StatusQuery));
        assert_eq!(parse(&p("7501;?:x=1"), None), None);
    }

    #[test]
    fn reply_bytes() {
        assert_eq!(
            STATUS_REPLY,
            b"\x1b]7501;?:states=idle,working,done,blocked,error,clear\x1b\\"
        );
    }

    fn rep(id: Option<&str>, state: Option<State>) -> StatusReport {
        StatusReport {
            id: id.map(str::to_string),
            state,
            kind: None,
            progress: None,
            app: None,
            title: None,
            msg: None,
        }
    }

    #[test]
    fn clear_removes_children_only_under_prefix() {
        let mut ps = ProgramStatus::default();
        for id in [
            None,
            Some("a"),
            Some("a/b"),
            Some("a/b/c"),
            Some("ab"),
            Some("z"),
        ] {
            assert!(ps.apply(rep(id, Some(State::Working)), 1));
        }
        assert!(ps.apply(rep(Some("a"), None), 2));
        let ids: Vec<_> = ps.records().into_iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![None, Some("ab".into()), Some("z".into())]);
        assert!(!ps.apply(rep(Some("nope"), None), 3));
        assert!(ps.apply(rep(None, None), 4));
        assert!(ps.records().is_empty());
    }

    #[test]
    fn record_cap_is_sixteen() {
        let mut ps = ProgramStatus::default();
        for i in 0..16 {
            assert!(ps.apply(rep(Some(&format!("r{i}")), Some(State::Idle)), 1));
        }
        assert!(!ps.apply(rep(Some("r16"), Some(State::Idle)), 1));
        assert_eq!(ps.records().len(), 16);
        assert!(ps.apply(rep(Some("r3"), Some(State::Done)), 2));
        assert_eq!(ps.records().len(), 16);
    }

    #[test]
    fn identical_report_is_not_a_change_and_keeps_timestamp() {
        let mut ps = ProgramStatus::default();
        assert!(ps.apply(rep(None, Some(State::Working)), 10));
        assert!(!ps.apply(rep(None, Some(State::Working)), 20));
        assert_eq!(ps.records()[0].updated_ms, 10);
    }

    #[test]
    fn prompt_and_exit_drop_working_and_blocked_only() {
        let mut ps = ProgramStatus::default();
        ps.apply(rep(Some("a"), Some(State::Working)), 1);
        ps.apply(rep(Some("b"), Some(State::Blocked)), 1);
        ps.apply(rep(Some("c"), Some(State::Done)), 1);
        ps.apply(rep(Some("d"), Some(State::Error)), 1);
        ps.apply(rep(Some("e"), Some(State::Idle)), 1);
        assert!(ps.on_prompt());
        let ids: Vec<_> = ps.records().into_iter().filter_map(|r| r.id).collect();
        assert_eq!(ids, vec!["c", "d", "e"]);
        assert!(!ps.on_exit());
    }

    #[test]
    fn records_are_ordered_root_first() {
        let mut ps = ProgramStatus::default();
        ps.apply(rep(Some("b"), Some(State::Idle)), 1);
        ps.apply(rep(None, Some(State::Idle)), 1);
        ps.apply(rep(Some("a"), Some(State::Idle)), 1);
        let ids: Vec<_> = ps.records().into_iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![None, Some("a".into()), Some("b".into())]);
    }

    fn mark(s: &str, nonce: Option<&str>) -> Option<Mark> {
        match parse(&p(s), nonce) {
            Some(OscEvent::Mark(m)) => Some(m),
            _ => None,
        }
    }

    #[test]
    fn marks_need_matching_nonce() {
        assert_eq!(mark("133;B;tmgr=7", Some("7")), Some(Mark::InputStart));
        assert_eq!(mark("133;B;tmgr=8", Some("7")), None);
        assert_eq!(mark("133;B", Some("7")), None);
        assert_eq!(mark("133;B;tmgr=7", None), None);
        assert_eq!(mark("133;B;tmgr=", Some("")), None);
        assert_eq!(mark("133;B;tmgr=77", Some("7")), None);
    }

    #[test]
    fn prompt_start_cwd() {
        assert_eq!(
            mark("133;A;tmgr=7;cwd=/home/a%20b/%C3%A9", Some("7")),
            Some(Mark::PromptStart {
                cwd: Some("/home/a b/é".into()),
                native: false
            })
        );
        assert_eq!(
            mark("133;A;tmgr=7", Some("7")),
            Some(Mark::PromptStart {
                cwd: None,
                native: false
            })
        );
        assert_eq!(mark("133;A;tmgr=7;cwd=relative", Some("7")), None);
        assert_eq!(mark("133;A;tmgr=7;cwd=/a%zz", Some("7")), None);
        assert_eq!(mark("133;A;tmgr=7;cwd=/a%2", Some("7")), None);
        let long = format!("133;A;tmgr=7;cwd=/{}", "a".repeat(4096));
        assert_eq!(mark(&long, Some("7")), None);
    }

    #[test]
    fn native_suggest_flag_is_parsed_on_prompt_start_only() {
        let native = |s: &str| match mark(s, Some("7")) {
            Some(Mark::PromptStart { native, .. }) => Some(native),
            _ => None,
        };
        assert_eq!(native("133;A;tmgr=7;cwd=/w;sugg=1"), Some(true));
        assert_eq!(native("133;A;tmgr=7;sugg=1"), Some(true));
        assert_eq!(native("133;A;sugg=1;tmgr=7"), Some(true));
        assert_eq!(native("133;A;tmgr=7;cwd=/w"), Some(false));
        assert_eq!(native("133;A;tmgr=7;sugg=0"), Some(false));
        assert_eq!(native("133;A;tmgr=7;sugg=11"), Some(false));
        assert_eq!(native("133;A;sugg=1"), None);
        assert_eq!(
            mark("133;B;tmgr=7;sugg=1", Some("7")),
            Some(Mark::InputStart)
        );
    }

    #[test]
    fn tracker_follows_native_suggest_per_prompt() {
        let mut t = ShellTracker::new(None);
        let prompt = |native| Mark::PromptStart { cwd: None, native };
        t.on_mark(prompt(true), 1);
        assert!(t.native_suggest);
        t.on_mark(prompt(false), 2);
        assert!(!t.native_suggest);
    }

    #[test]
    fn command_start_decodes_and_rejects_controls() {
        assert_eq!(
            mark("133;C;tmgr=7;cmdline_url=ls%20-la%0Aecho%09x", Some("7")),
            Some(Mark::CommandStart {
                command: "ls -la\necho\tx".into()
            })
        );
        assert_eq!(mark("133;C;tmgr=7;cmdline_url=a%1Bb", Some("7")), None);
        assert_eq!(mark("133;C;tmgr=7;cmdline_url=a%00b", Some("7")), None);
        assert_eq!(
            mark("133;C;tmgr=7", Some("7")),
            Some(Mark::CommandStart {
                command: String::new()
            })
        );
        let long = format!("133;C;tmgr=7;cmdline_url={}", "a".repeat(4097));
        assert_eq!(mark(&long, Some("7")), None);
    }

    #[test]
    fn command_end_exit() {
        assert_eq!(
            mark("133;D;0;tmgr=7", Some("7")),
            Some(Mark::CommandEnd {
                exit: Some(0),
                capture: None
            })
        );
        assert_eq!(
            mark("133;D;130;tmgr=7", Some("7")),
            Some(Mark::CommandEnd {
                exit: Some(130),
                capture: None
            })
        );
        assert_eq!(
            mark("133;D;tmgr=7", Some("7")),
            Some(Mark::CommandEnd {
                exit: None,
                capture: None
            })
        );
        assert_eq!(
            mark("133;D;x;tmgr=7", Some("7")),
            Some(Mark::CommandEnd {
                exit: None,
                capture: None
            })
        );
        assert_eq!(mark("133;D;0", Some("7")), None);
    }

    #[test]
    fn unknown_osc_and_kind() {
        assert_eq!(parse(&p("9;hi"), Some("7")), None);
        assert_eq!(mark("133;Z;tmgr=7", Some("7")), None);
        assert_eq!(mark("133;AB;tmgr=7", Some("7")), None);
    }

    #[test]
    fn tracker_lifecycle() {
        let mut t = ShellTracker::new(Some("/start".into()));
        assert!(!t.integration);
        t.on_mark(
            Mark::PromptStart {
                cwd: Some("/w".into()),
                native: false,
            },
            1,
        );
        assert!(t.integration && !t.at_prompt);
        assert_eq!(t.cwd.as_deref(), Some("/w"));
        t.on_mark(Mark::InputStart, 2);
        assert!(t.at_prompt);
        t.set_input_anchor(Some((1, 2)));
        t.on_mark(
            Mark::CommandStart {
                command: "make".into(),
            },
            100,
        );
        assert!(!t.at_prompt && t.input_anchor.is_none());
        assert_eq!(t.running.as_ref().unwrap().command, "make");
        let fin = t
            .on_mark(
                Mark::CommandEnd {
                    exit: Some(2),
                    capture: None,
                },
                350,
            )
            .unwrap();
        assert_eq!(fin.duration_ms, 250);
        assert_eq!(fin.exit, Some(2));
        assert_eq!(fin.cwd.as_deref(), Some("/w"));
        assert!(t.running.is_none());
        assert_eq!(t.last, Some(fin));
        assert!(t
            .on_mark(
                Mark::CommandEnd {
                    exit: Some(0),
                    capture: None,
                },
                400,
            )
            .is_none());
    }

    fn screen_with(rows: u16, cols: u16, bytes: &[u8]) -> vt100::Parser {
        let mut p = vt100::Parser::new(rows, cols, 0);
        p.process(bytes);
        p
    }

    #[test]
    fn input_line_reads_anchor_to_cursor() {
        let p = screen_with(5, 40, b"$ ls -la");
        assert_eq!(input_line(p.screen(), (0, 2)), "ls -la");
        assert_eq!(input_line(p.screen(), (3, 0)), "");
    }

    #[test]
    fn input_line_joins_wrapped_and_newline_rows() {
        let p = screen_with(5, 10, b"$ aaaaaaaaaabbb");
        assert_eq!(input_line(p.screen(), (0, 2)), "aaaaaaaaaabbb");
        let p = screen_with(5, 20, b"$ echo \\\r\n> two");
        assert_eq!(input_line(p.screen(), (0, 2)), "echo \\\n> two");
    }

    #[test]
    fn input_line_is_capped() {
        let p = screen_with(100, 80, "x".repeat(6000).as_bytes());
        assert!(input_line(p.screen(), (0, 0)).len() <= 4096);
    }
}
