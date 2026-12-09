use sha2::{Digest, Sha256};
use tmgr_ipc::chat::{limits, InteractiveDialog, InteractiveDialogOption};

use crate::permit::{self, remote::strip_bidi, Agent, DialogBody};
use crate::sanitize::sanitize_text;

const MIN_PRESENCE_LEFT_MS: u64 = 60_000;
const MIN_RULE: usize = 10;
const MAX_WARNING_LINES: usize = 6;
const WITHHELD: &str = "(value cannot be shown in full — approval withheld; one-time options only)";
const FROM_PREFIX: &str = "Bash command · from the ";
const FROM_SUFFIX: &str = " agent";

const PLAN_QUESTIONS: [&str; 2] = [
    "Claude has written up a plan and is ready to execute. Would you like to proceed?",
    "Would you like to proceed?",
];
const PLAN_TITLE: &str = "Ready to code?";
const PLAN_INTRO: &str = "Here is Claude's plan:";
const MAX_PLAN_FOOTER_LINES: usize = 4;

const AGY_CUES: [&str; 6] = [
    "do you want to proceed?",
    "allow access to this file?",
    "allow creation of this file?",
    "allow sandbox bypass",
    "requesting permission for:",
    "trust this folder",
];

const CURSOR_CUES: [&str; 5] = [
    "workspace trust required",
    "trust this workspace",
    "run (once)",
    "run outside sandbox (once)",
    "to allowlist?",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedOption {
    pub index: u8,
    pub key: String,
    pub label: String,
    pub selected: bool,
    pub resolve_keys: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedDialog {
    pub raw_hash: [u8; 32],
    pub title: String,
    pub body: Option<String>,
    pub warning: Option<String>,
    pub question: String,
    pub options: Vec<DetectedOption>,
    pub cancel_keys: Option<Vec<u8>>,
    pub dangerous: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveDialog {
    pub generation: u64,
    pub dialog: InteractiveDialog,
    pub options: Vec<DetectedOption>,
    pub cancel_keys: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
struct PresenceNonce {
    generation: u64,
    nonce: String,
    exp_ms: u64,
}

#[derive(Debug, Default, Clone)]
pub struct DialogOccurrenceState {
    generation: u64,
    current_raw_hash: Option<[u8; 32]>,
    resolved_generation: Option<u64>,
    presence: Option<PresenceNonce>,
}

fn random_nonce() -> Option<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

impl DialogOccurrenceState {
    pub fn observe(
        &mut self,
        session_id: &str,
        detected: Option<DetectedDialog>,
    ) -> Option<LiveDialog> {
        let Some(d) = detected else {
            self.current_raw_hash = None;
            return None;
        };
        if self.current_raw_hash != Some(d.raw_hash) {
            self.generation = self.generation.saturating_add(1);
            self.current_raw_hash = Some(d.raw_hash);
        }
        if self.resolved_generation == Some(self.generation) {
            return None;
        }
        let dialog_id = occurrence_dialog_id(session_id, self.generation, &d.raw_hash);
        let options_wire: Vec<InteractiveDialogOption> = d
            .options
            .iter()
            .map(|o| InteractiveDialogOption {
                index: o.index,
                key: o.key.clone(),
                label: o.label.clone(),
                selected: o.selected,
            })
            .collect();
        let dialog = InteractiveDialog {
            dialog_id,
            title: d.title,
            body: d.body,
            warning: d.warning,
            question: d.question,
            options: options_wire,
            cancelable: d.cancel_keys.is_some(),
            dangerous: d.dangerous,
            presence: None,
        };
        dialog.validate().ok()?;
        Some(LiveDialog {
            generation: self.generation,
            dialog,
            options: d.options,
            cancel_keys: d.cancel_keys,
        })
    }

    pub fn presence_nonce(&mut self, generation: u64, now_ms: u64) -> Option<(String, u64)> {
        if let Some(p) = &self.presence {
            if p.generation == generation && now_ms.saturating_add(MIN_PRESENCE_LEFT_MS) <= p.exp_ms
            {
                return Some((p.nonce.clone(), p.exp_ms));
            }
        }
        let p = PresenceNonce {
            generation,
            nonce: random_nonce()?,
            exp_ms: now_ms.saturating_add(tmgr_spawn_auth::MAX_DIALOG_PRESENCE_TTL_MS),
        };
        let out = (p.nonce.clone(), p.exp_ms);
        self.presence = Some(p);
        Some(out)
    }

    pub fn current_presence_nonce(&self, generation: u64) -> Option<(String, u64)> {
        self.presence
            .as_ref()
            .filter(|p| p.generation == generation)
            .map(|p| (p.nonce.clone(), p.exp_ms))
    }

    pub fn burn_presence(&mut self) {
        self.presence = None;
    }

    pub fn mark_resolved(&mut self, generation: u64) {
        self.resolved_generation = Some(generation);
    }

    pub fn is_resolved(&self, generation: u64) -> bool {
        self.resolved_generation == Some(generation)
    }

    pub fn has_open_dialog(&self) -> bool {
        self.current_raw_hash.is_some()
    }

    pub fn is_screen_cleared_or_changed(&self, generation: u64) -> bool {
        self.current_raw_hash.is_none() || self.generation != generation
    }
}

fn occurrence_dialog_id(session_id: &str, generation: u64, raw_hash: &[u8; 32]) -> String {
    let mut sha = Sha256::new();
    sha.update((session_id.len() as u64).to_be_bytes());
    sha.update(session_id.as_bytes());
    sha.update(generation.to_be_bytes());
    sha.update(raw_hash);
    let digest = sha.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn compute_raw_hash(
    profile: &str,
    title: &str,
    body: Option<&str>,
    warning: Option<&str>,
    question: &str,
    options: &[DetectedOption],
) -> [u8; 32] {
    let mut sha = Sha256::new();
    let mut put = |s: &str| {
        sha.update((s.len() as u64).to_be_bytes());
        sha.update(s.as_bytes());
    };
    put(profile);
    put(title);
    match body {
        Some(b) => {
            put("some");
            put(b);
        }
        None => put("none"),
    }
    match warning {
        Some(w) => {
            put("some");
            put(w);
        }
        None => put("none"),
    }
    put(question);
    // Explicitly exclude `selected` so cursor movement never changes raw_hash.
    for o in options {
        put(&o.index.to_string());
        put(&o.key);
        put(&o.label);
    }
    let out = sha.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

fn clean_single_line(s: &str) -> String {
    strip_bidi(&sanitize_text(s))
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

fn clean_multiline(s: &str) -> String {
    s.split('\n')
        .map(|l| {
            strip_bidi(&sanitize_text(l))
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn arrow_vertical_keys(selected: usize, target: usize) -> Vec<u8> {
    let mut keys = Vec::new();
    if target > selected {
        for _ in 0..(target - selected) {
            keys.extend_from_slice(b"\x1b[B");
        }
    } else if selected > target {
        for _ in 0..(selected - target) {
            keys.extend_from_slice(b"\x1b[A");
        }
    }
    keys.push(b'\r');
    keys
}

fn arrow_horizontal_keys(selected: usize, target: usize) -> Vec<u8> {
    let mut keys = Vec::new();
    if target > selected {
        for _ in 0..(target - selected) {
            keys.extend_from_slice(b"\x1b[C");
        }
    } else if selected > target {
        for _ in 0..(selected - target) {
            keys.extend_from_slice(b"\x1b[D");
        }
    }
    keys.push(b'\r');
    keys
}

#[allow(clippy::too_many_arguments)]
fn build_detected(
    profile: &str,
    title: String,
    body: Option<String>,
    warning: Option<String>,
    question: String,
    options: Vec<DetectedOption>,
    cancel_keys: Option<Vec<u8>>,
    dangerous: bool,
) -> Option<DetectedDialog> {
    let title = clean_single_line(&title);
    let question = clean_single_line(&question);
    let body = body.map(|b| clean_multiline(&b)).filter(|b| !b.is_empty());
    let warning = warning
        .map(|w| clean_multiline(&w))
        .filter(|w| !w.is_empty());

    // Fail closed if any field exceeds wire limits so we never silently truncate approval context.
    if title.is_empty() || title.len() > limits::MAX_DIALOG_TITLE {
        return None;
    }
    if question.is_empty() || question.len() > limits::MAX_DIALOG_QUESTION {
        return None;
    }
    if body
        .as_ref()
        .is_some_and(|b| b.len() > limits::MAX_DIALOG_BODY)
    {
        return None;
    }
    if warning
        .as_ref()
        .is_some_and(|w| w.len() > limits::MAX_DIALOG_WARNING)
    {
        return None;
    }
    if options.is_empty() || options.len() > limits::MAX_DIALOG_OPTIONS {
        return None;
    }
    let mut cleaned_opts = Vec::with_capacity(options.len());
    for (i, o) in options.into_iter().enumerate() {
        let key = clean_single_line(&o.key);
        let label = clean_single_line(&o.label);
        if key.is_empty()
            || key.len() > limits::MAX_DIALOG_OPTION_KEY
            || label.is_empty()
            || label.len() > limits::MAX_DIALOG_OPTION_LABEL
            || o.resolve_keys.is_empty()
        {
            return None;
        }
        cleaned_opts.push(DetectedOption {
            index: i as u8,
            key,
            label,
            selected: o.selected,
            resolve_keys: o.resolve_keys,
        });
    }
    let raw_hash = compute_raw_hash(
        profile,
        &title,
        body.as_deref(),
        warning.as_deref(),
        &question,
        &cleaned_opts,
    );
    Some(DetectedDialog {
        raw_hash,
        title,
        body,
        warning,
        question,
        options: cleaned_opts,
        cancel_keys,
        dangerous,
    })
}

pub fn detect_dialog_screen(
    profile: Option<&str>,
    screen: &vt100::Screen,
    session_cwd: &str,
) -> Option<DetectedDialog> {
    let profile = profile?;
    let (rows_n, cols_n) = screen.size();
    let rows: Vec<String> = screen.rows(0, cols_n).take(rows_n as usize).collect();
    match profile {
        "claude-code" => parse_claude_approval(&rows, session_cwd)
            .or_else(|| parse_claude_plan(&rows))
            .or_else(|| parse_claude_trust(&rows)),
        "codex" => parse_codex_approval(&rows, session_cwd).or_else(|| parse_codex_trust(&rows)),
        "agy" => parse_ink_agent_menu("agy", &rows, session_cwd, &AGY_CUES),
        "cursor-agent" => parse_ink_agent_menu("cursor-agent", &rows, session_cwd, &CURSOR_CUES)
            .or_else(|| parse_cursor_inline(&rows)),
        "opencode" => parse_opencode(screen, &rows, session_cwd),
        "aider" => parse_aider_inline("aider", &rows),
        _ => None,
    }
}

#[cfg(test)]
pub fn detect_dialog_rows(
    profile: Option<&str>,
    rows: &[String],
    session_cwd: &str,
) -> Option<DetectedDialog> {
    let profile = profile?;
    match profile {
        "claude-code" => parse_claude_approval(rows, session_cwd)
            .or_else(|| parse_claude_plan(rows))
            .or_else(|| parse_claude_trust(rows)),
        "codex" => parse_codex_approval(rows, session_cwd).or_else(|| parse_codex_trust(rows)),
        "agy" => parse_ink_agent_menu("agy", rows, session_cwd, &AGY_CUES),
        "cursor-agent" => parse_ink_agent_menu("cursor-agent", rows, session_cwd, &CURSOR_CUES)
            .or_else(|| parse_cursor_inline(rows)),
        "aider" => parse_aider_inline("aider", rows),
        _ => None,
    }
}

fn blank(r: &str) -> bool {
    r.trim().is_empty()
}

fn rule(r: &str, ch: char) -> Option<usize> {
    let t = r.trim();
    let n = t.chars().count();
    (n >= MIN_RULE && t.chars().all(|c| c == ch)).then_some(n)
}

fn ruleish(r: &str) -> bool {
    let t = r.trim();
    !t.is_empty() && t.chars().all(|c| matches!(c, '╌' | '─' | '═' | '━' | '-'))
}

fn strip_gutter_line(r: &str) -> String {
    let t = r.trim_start();
    if let Some(rest) = t.strip_prefix('│').or_else(|| t.strip_prefix('|')) {
        rest.trim().to_string()
    } else {
        r.trim().to_string()
    }
}

fn indent(r: &str) -> usize {
    r.chars().take_while(|c| *c == ' ').count()
}

struct NumberedRaw {
    n: u32,
    text: String,
    selected: bool,
}

fn parse_numbered_row(row: &str, marker: char) -> Option<(u32, String, bool)> {
    let t = row.trim_start();
    let (selected, t) = if let Some(rest) = t.strip_prefix(marker) {
        (true, rest.trim_start())
    } else {
        (false, t)
    };
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let rest = t[digits.len()..].strip_prefix('.')?;
    if !rest.starts_with(' ') {
        return None;
    }
    Some((digits.parse().ok()?, rest.trim().to_string(), selected))
}

fn collect_numbered_options(rows: &[String], marker: char) -> Option<(Vec<NumberedRaw>, usize)> {
    let mut i = rows.len();
    while i > 0 && blank(&rows[i - 1]) {
        i -= 1;
    }
    let mut out: Vec<NumberedRaw> = Vec::new();
    let mut pending: Vec<&str> = Vec::new();
    loop {
        i = i.checked_sub(1)?;
        let row = &rows[i];
        if blank(row) {
            return None;
        }
        if let Some((n, text, selected)) = parse_numbered_row(row, marker) {
            let mut label = text;
            for c in pending.iter().rev() {
                label.push(' ');
                label.push_str(c.trim());
            }
            pending.clear();
            out.push(NumberedRaw {
                n,
                text: label,
                selected,
            });
            if n == 1 {
                break;
            }
        } else if indent(row) >= 4 {
            pending.push(row);
        } else {
            return None;
        }
    }
    out.reverse();
    let ok = out.len() >= 2
        && out.len() <= limits::MAX_DIALOG_OPTIONS
        && out.iter().enumerate().all(|(k, o)| o.n as usize == k + 1)
        && out.iter().filter(|o| o.selected).count() <= 1;
    ok.then_some((out, i))
}

fn parse_claude_approval(rows: &[String], session_cwd: &str) -> Option<DetectedDialog> {
    let end = rows.iter().rposition(|r| !blank(r))?;
    let last_line = rows[end].trim();
    let (above, has_esc_footer) = if last_line.starts_with("Esc to cancel") {
        (&rows[..end], true)
    } else if last_line.ends_with("(esc)") {
        (&rows[..=end], true)
    } else {
        return None;
    };

    let (raw_opts, first) = collect_numbered_options(above, '❯')?;
    let question = above.get(first.checked_sub(1)?)?.trim();
    if !(question.starts_with("Do you want to ") && question.ends_with('?')) {
        return None;
    }

    let mut lo = first.checked_sub(2)?;
    while lo > 0 && blank(&above[lo]) {
        lo -= 1;
    }

    let mut warning_lines: Vec<String> = Vec::new();
    if !ruleish(&above[lo]) {
        let mut w = lo;
        loop {
            let line = above[w].trim();
            if ruleish(line) {
                lo = w;
                break;
            }
            if !line.is_empty() {
                if line.chars().any(char::is_control) || warning_lines.len() >= MAX_WARNING_LINES {
                    return None;
                }
                warning_lines.push(strip_gutter_line(line));
            }
            w = w.checked_sub(1)?;
        }
        warning_lines.reverse();
    }

    let dash_ch = if rule(&above[lo], '╌').is_some() {
        '╌'
    } else if rule(&above[lo], '-').is_some() {
        '-'
    } else {
        return None;
    };
    let width = rule(&above[lo], dash_ch)?;
    let body_end = lo;
    let mut i = lo;
    loop {
        i = i.checked_sub(1)?;
        let r = &above[i];
        if rule(r, dash_ch) == Some(width) {
            break;
        }
        if ruleish(r) {
            return None;
        }
    }
    let body_slice = &above[i + 1..body_end];

    let mut header: Vec<&str> = Vec::new();
    loop {
        i = i.checked_sub(1)?;
        let r = &above[i];
        if rule(r, '─').is_some() || rule(r, '━').is_some() {
            break;
        }
        if blank(r) || ruleish(r) || header.len() > 20 {
            return None;
        }
        header.push(r.trim());
    }
    header.reverse();
    let title = (*header.first()?).to_string();
    let rest = &header[1..];
    let is_bash =
        title == "Bash command" || (title.starts_with(FROM_PREFIX) && title.ends_with(FROM_SUFFIX));
    let is_create = title == "Create file" && rest.len() == 1;

    let body_rows: Vec<String> = body_slice
        .iter()
        .map(|r| {
            if is_bash {
                strip_gutter_line(r)
            } else {
                r.trim_end().to_string()
            }
        })
        .collect();
    let nonblank: Vec<&String> = body_rows.iter().filter(|r| !r.trim().is_empty()).collect();
    if is_bash && (nonblank.is_empty() || (nonblank.len() == 1 && nonblank[0] == WITHHELD)) {
        return None;
    }

    let mut full_body_lines: Vec<String> = Vec::new();
    if !rest.is_empty() {
        full_body_lines.extend(rest.iter().map(|s| s.to_string()));
    }
    let command_text = body_rows.join("\n").trim().to_string();
    if !command_text.is_empty() {
        if !full_body_lines.is_empty() {
            full_body_lines.push(String::new());
        }
        full_body_lines.push(command_text.clone());
    }
    let body_str = full_body_lines.join("\n");

    let warning_str = (!warning_lines.is_empty()).then(|| warning_lines.join("\n"));
    let danger_reasons = if is_bash {
        permit::danger("Bash", &command_text, None, Some(session_cwd))
    } else if is_create {
        permit::danger("Write", &command_text, Some(rest[0]), Some(session_cwd))
    } else {
        Vec::new()
    };
    let dangerous = warning_str.is_some() || !danger_reasons.is_empty();

    let options: Vec<DetectedOption> = raw_opts
        .into_iter()
        .enumerate()
        .map(|(idx, o)| {
            let key = o.n.to_string();
            let resolve_keys = key.as_bytes().to_vec();
            DetectedOption {
                index: idx as u8,
                key,
                label: o.text,
                selected: o.selected,
                resolve_keys,
            }
        })
        .collect();

    build_detected(
        "claude-code",
        title,
        (!body_str.is_empty()).then_some(body_str),
        warning_str,
        question.to_string(),
        options,
        has_esc_footer.then(|| vec![0x1b]),
        dangerous,
    )
}

fn parse_claude_plan(rows: &[String]) -> Option<DetectedDialog> {
    let end = rows.iter().rposition(|r| !blank(r))?;
    let q = rows[..=end]
        .iter()
        .rposition(|r| PLAN_QUESTIONS.contains(&r.trim()))?;
    let question = rows[q].trim();

    let mut i = q + 1;
    while i <= end && blank(&rows[i]) {
        i += 1;
    }
    let mut raw: Vec<NumberedRaw> = Vec::new();
    while i <= end {
        let row = &rows[i];
        if let Some((n, text, selected)) = parse_numbered_row(row, '❯') {
            if n as usize != raw.len() + 1 {
                return None;
            }
            raw.push(NumberedRaw { n, text, selected });
        } else if !raw.is_empty() && !blank(row) && indent(row) >= 4 {
            let last = raw.last_mut()?;
            last.text.push(' ');
            last.text.push_str(row.trim());
        } else {
            break;
        }
        i += 1;
    }
    let footer = rows[i..=end].iter().filter(|r| !blank(r)).count();
    let lower: Vec<String> = raw.iter().map(|o| o.text.to_lowercase()).collect();
    let valid = raw.len() >= 2
        && raw.len() <= limits::MAX_DIALOG_OPTIONS
        && raw.iter().filter(|o| o.selected).count() <= 1
        && footer <= MAX_PLAN_FOOTER_LINES
        && lower.first()?.starts_with("yes")
        && lower.last()?.starts_with("no")
        && lower.iter().any(|l| l.starts_with("no, keep planning"));
    if !valid {
        return None;
    }

    let dangerous = lower.iter().any(|l| {
        l.starts_with("yes")
            && ["auto-accept edits", "bypass permissions", "auto mode"]
                .iter()
                .any(|d| l.contains(d))
    });
    let options: Vec<DetectedOption> = raw
        .into_iter()
        .zip(&lower)
        .enumerate()
        .map(|(idx, (o, l))| {
            let key = o.n.to_string();
            let resolve_keys = if l.starts_with("no, keep planning") {
                vec![0x1b]
            } else {
                key.as_bytes().to_vec()
            };
            DetectedOption {
                index: idx as u8,
                key,
                label: o.text,
                selected: o.selected,
                resolve_keys,
            }
        })
        .collect();

    let body = plan_body(&rows[..q]);
    build_detected(
        "claude-code",
        "Plan approval".into(),
        body,
        None,
        question.to_string(),
        options,
        Some(vec![0x1b]),
        dangerous,
    )
}

fn plan_body(above: &[String]) -> Option<String> {
    let start = above
        .iter()
        .rposition(|r| r.trim() == PLAN_INTRO)
        .or_else(|| above.iter().rposition(|r| r.trim() == PLAN_TITLE))?;
    let text = above[start + 1..]
        .iter()
        .filter(|r| !ruleish(r))
        .map(|r| r.trim_end())
        .collect::<Vec<_>>()
        .join("\n");
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let max = limits::MAX_DIALOG_BODY - 4;
    if text.len() <= max {
        return Some(text.to_string());
    }
    let mut cut = max;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    Some(format!("{}…", &text[..cut]))
}

fn parse_claude_trust(rows: &[String]) -> Option<DetectedDialog> {
    let end = rows.iter().rposition(|r| !blank(r))?;
    let footer = rows[end].trim();
    if footer != "Enter to confirm · Esc to cancel" {
        return None;
    }
    let above = &rows[..end];
    let mut i = above.len();
    while i > 0 && blank(&above[i - 1]) {
        i -= 1;
    }
    let mut raw: Vec<(String, bool)> = Vec::new();
    while i > 0 {
        let row = &above[i - 1];
        if blank(row) {
            break;
        }
        let t = row.trim_start();
        let (sel, label) = if let Some(rest) = t.strip_prefix('❯') {
            (true, rest.trim().to_string())
        } else {
            (false, t.trim().to_string())
        };
        if label.is_empty() {
            return None;
        }
        raw.push((label, sel));
        i -= 1;
    }
    raw.reverse();
    if raw.len() < 2 || raw.len() > limits::MAX_DIALOG_OPTIONS {
        return None;
    }
    let sel_count = raw.iter().filter(|(_, s)| *s).count();
    if sel_count != 1 {
        return None;
    }
    let selected = raw.iter().position(|(_, s)| *s)?;
    let context_slice = &above[..i];
    let context_joined = context_slice
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty() && !ruleish(r))
        .collect::<Vec<_>>()
        .join("\n");
    let lower = context_joined.to_lowercase();
    if !(lower.contains("accessing workspace:") && lower.contains("trust")) {
        return None;
    }
    let options: Vec<DetectedOption> = raw
        .into_iter()
        .enumerate()
        .map(|(idx, (label, sel))| DetectedOption {
            index: idx as u8,
            key: (idx + 1).to_string(),
            label,
            selected: sel,
            resolve_keys: arrow_vertical_keys(selected, idx),
        })
        .collect();
    build_detected(
        "claude-code",
        "Workspace trust".into(),
        Some(context_joined),
        None,
        "Do you trust this folder?".into(),
        options,
        Some(vec![0x1b]),
        false,
    )
}

fn parse_codex_approval(rows: &[String], session_cwd: &str) -> Option<DetectedDialog> {
    let dialog = permit::parse_dialog(Agent::Codex, rows)?;
    let end = rows.iter().rposition(|r| !blank(r))?;
    let above = &rows[..end];
    let (raw_opts, _) = collect_numbered_options(above, '›')?;
    let selected = raw_opts.iter().position(|o| o.selected).unwrap_or(0);

    let (title, body_str, question, danger_reasons) = match &dialog.body {
        DialogBody::Command {
            rows: cmd, reason, ..
        } => {
            let cmd_text = cmd.join("\n");
            let mut body_parts = Vec::new();
            if let Some(r) = reason {
                body_parts.push(format!("Reason: {r}"));
            }
            body_parts.push(cmd_text.clone());
            let dangers = permit::danger("Bash", &cmd_text, None, Some(session_cwd));
            (
                "Codex command approval".to_string(),
                body_parts.join("\n"),
                "Would you like to run the following command?".to_string(),
                dangers,
            )
        }
        DialogBody::WriteFile { shown_path, .. } => {
            let dangers = permit::danger("Write", shown_path, Some(shown_path), Some(session_cwd));
            (
                "Codex edit approval".to_string(),
                dialog.text.clone(),
                "Would you like to make the following edits?".to_string(),
                dangers,
            )
        }
        _ => return None,
    };

    let options: Vec<DetectedOption> = dialog
        .options
        .into_iter()
        .enumerate()
        .map(|(idx, o)| {
            let resolve_keys = if o.key == "esc" {
                vec![0x1b]
            } else if o.key.chars().count() == 1 && !o.key.chars().any(char::is_control) {
                o.key.as_bytes().to_vec()
            } else {
                arrow_vertical_keys(selected, idx)
            };
            DetectedOption {
                index: idx as u8,
                key: o.key,
                label: o.label,
                selected: idx == selected,
                resolve_keys,
            }
        })
        .collect();

    build_detected(
        "codex",
        title,
        Some(body_str),
        None,
        question,
        options,
        Some(vec![0x1b]),
        !danger_reasons.is_empty(),
    )
}

fn parse_codex_trust(rows: &[String]) -> Option<DetectedDialog> {
    let end = rows.iter().rposition(|r| !blank(r))?;
    let footer = rows[end].trim();
    if footer != "enter continue · esc quit" {
        return None;
    }
    let above = &rows[..end];
    let (raw_opts, first) = collect_numbered_options(above, '›')?;
    let selected = raw_opts.iter().position(|o| o.selected)?;
    let context_joined = above[..first]
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let lower = context_joined.to_lowercase();
    if !(lower.contains("folder access") && lower.contains("trust this folder")) {
        return None;
    }
    let options: Vec<DetectedOption> = raw_opts
        .into_iter()
        .enumerate()
        .map(|(idx, o)| DetectedOption {
            index: idx as u8,
            key: o.n.to_string(),
            label: o.text,
            selected: o.selected,
            resolve_keys: arrow_vertical_keys(selected, idx),
        })
        .collect();
    build_detected(
        "codex",
        "Folder access".into(),
        Some(context_joined),
        None,
        "Trust this folder?".into(),
        options,
        Some(vec![0x1b]),
        false,
    )
}

fn parse_ink_agent_menu(
    profile: &str,
    rows: &[String],
    session_cwd: &str,
    cues: &[&str],
) -> Option<DetectedDialog> {
    let end = rows.iter().rposition(|r| !blank(r))?;
    let footer_lower = rows[end].trim().to_lowercase();
    if !(footer_lower.contains("esc to cancel")
        || footer_lower.contains("enter to confirm")
        || footer_lower.contains("enter to select"))
    {
        return None;
    }
    let above = &rows[..end];
    let (raw, first, selected) = if let Some((num, first)) = collect_numbered_options(above, '❯')
        .or_else(|| collect_numbered_options(above, '›'))
        .or_else(|| collect_numbered_options(above, '>'))
    {
        let sel = num.iter().position(|o| o.selected)?;
        let items: Vec<(String, String, bool)> = num
            .into_iter()
            .map(|o| (o.n.to_string(), o.text, o.selected))
            .collect();
        (items, first, sel)
    } else {
        let mut i = above.len();
        while i > 0 && blank(&above[i - 1]) {
            i -= 1;
        }
        let mut items: Vec<(String, bool)> = Vec::new();
        while i > 0 {
            let row = &above[i - 1];
            if blank(row) || ruleish(row) {
                break;
            }
            let t = row.trim_start();
            let (sel, label) = if let Some(rest) = t
                .strip_prefix('❯')
                .or_else(|| t.strip_prefix('›'))
                .or_else(|| t.strip_prefix("> "))
            {
                (true, rest.trim().to_string())
            } else {
                (false, t.trim().to_string())
            };
            if label.is_empty() {
                return None;
            }
            items.push((label, sel));
            i -= 1;
        }
        items.reverse();
        if items.len() < 2 || items.len() > limits::MAX_DIALOG_OPTIONS {
            return None;
        }
        if items.iter().filter(|(_, s)| *s).count() != 1 {
            return None;
        }
        let sel = items.iter().position(|(_, s)| *s)?;
        let mapped = items
            .into_iter()
            .enumerate()
            .map(|(k, (l, s))| ((k + 1).to_string(), l, s))
            .collect();
        (mapped, i, sel)
    };

    let context_lines: Vec<&str> = above[..first]
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty() && !ruleish(r))
        .collect();
    if context_lines.is_empty() {
        return None;
    }
    let joined_lower = context_lines.join("\n").to_lowercase();
    let matched_cue = cues.iter().any(|c| joined_lower.contains(c));
    if !matched_cue {
        return None;
    }

    let question = context_lines
        .iter()
        .rev()
        .find(|l| {
            let ll = l.to_lowercase();
            cues.iter().any(|c| ll.contains(c))
        })
        .copied()
        .unwrap_or(context_lines[context_lines.len() - 1])
        .to_string();

    let title = if profile == "agy" {
        "Antigravity permission".to_string()
    } else {
        "Cursor Agent permission".to_string()
    };
    let body_lines: Vec<&str> = context_lines
        .iter()
        .copied()
        .filter(|l| *l != question)
        .collect();
    let body_str = body_lines.join("\n");
    let is_trust = joined_lower.contains("trust");
    if !is_trust {
        // Fail closed when action context scrolled off-screen: never expose approval without body.
        if body_str.trim().is_empty() {
            return None;
        }
        let q_lower = question.to_lowercase();
        if q_lower.contains("do you want to proceed?") {
            let has_action_header = body_lines.iter().any(|line| {
                let l = line.trim().to_lowercase();
                l.starts_with("requesting permission for:")
                    || l.starts_with("allow access to this file")
                    || l.starts_with("allow creation of this file")
                    || l.starts_with("allow sandbox bypass")
                    || l.starts_with("bash command")
                    || l.starts_with("shell command")
                    || l.starts_with("run command")
                    || l.starts_with("create file")
                    || l.starts_with("write file")
                    || l.starts_with("edit file")
            });
            if !has_action_header {
                return None;
            }
        }
    } else if body_str.trim().is_empty() {
        return None;
    }
    let dangerous = if is_trust {
        false
    } else {
        !permit::danger("Bash", &body_str, None, Some(session_cwd)).is_empty()
    };

    let options: Vec<DetectedOption> = raw
        .into_iter()
        .enumerate()
        .map(|(idx, (key, label, sel))| DetectedOption {
            index: idx as u8,
            key,
            label,
            selected: sel,
            resolve_keys: arrow_vertical_keys(selected, idx),
        })
        .collect();

    build_detected(
        profile,
        title,
        (!body_str.is_empty()).then_some(body_str),
        None,
        question,
        options,
        Some(vec![0x1b]),
        dangerous,
    )
}

fn strip_opencode_gutter(r: &str) -> &str {
    let t = r.trim_start();
    t.strip_prefix('┃')
        .or_else(|| t.strip_prefix('│'))
        .unwrap_or(t)
        .trim()
}

fn opencode_button_highlighted(
    screen: &vt100::Screen,
    row_idx: u16,
    col_start: u16,
    col_end: u16,
) -> bool {
    let (_, cols) = screen.size();
    let end = col_end.min(cols);
    let mut non_space = 0usize;
    let mut highlighted = 0usize;
    for col in col_start..end {
        if let Some(cell) = screen.cell(row_idx, col) {
            if !cell.contents().trim().is_empty() {
                non_space += 1;
                if cell.inverse() || cell.bgcolor() != vt100::Color::Default {
                    highlighted += 1;
                }
            }
        }
    }
    non_space > 0 && highlighted * 2 >= non_space
}

fn parse_opencode(
    screen: &vt100::Screen,
    rows: &[String],
    session_cwd: &str,
) -> Option<DetectedDialog> {
    let bar_row_idx = rows
        .iter()
        .rposition(|r| !strip_opencode_gutter(r).is_empty())?;
    let bar_raw = &rows[bar_row_idx];
    let bar_clean = strip_opencode_gutter(bar_raw);
    if !(bar_clean.contains("⇆ select") && bar_clean.contains("enter confirm")) {
        return None;
    }

    let cut = bar_clean
        .find("ctrl+f")
        .or_else(|| bar_clean.find("⇆ select"))?;
    let left_buttons = bar_clean[..cut].trim();
    if left_buttons.is_empty() {
        return None;
    }

    // Split buttons separated by >= 2 spaces and locate their byte/char spans in the raw row.
    let mut button_labels: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut spaces = 0usize;
    for ch in left_buttons.chars() {
        if ch == ' ' {
            spaces += 1;
        } else {
            if spaces >= 2 && !current.is_empty() {
                button_labels.push(current.trim().to_string());
                current.clear();
            } else if spaces == 1 && !current.is_empty() {
                current.push(' ');
            }
            spaces = 0;
            current.push(ch);
        }
    }
    if !current.is_empty() {
        button_labels.push(current.trim().to_string());
    }
    if button_labels.len() < 2 || button_labels.len() > limits::MAX_DIALOG_OPTIONS {
        return None;
    }

    // Determine exact selected button from vt100 cell attributes; fail closed if ambiguous.
    let mut search_from = 0usize;
    let mut highlighted_indices = Vec::new();
    for (idx, label) in button_labels.iter().enumerate() {
        let rel = bar_raw[search_from..].find(label.as_str())?;
        let byte_start = search_from + rel;
        let col_start = bar_raw[..byte_start].chars().count() as u16;
        let col_end = col_start.saturating_add(label.chars().count() as u16);
        search_from = byte_start + label.len();
        if opencode_button_highlighted(screen, bar_row_idx as u16, col_start, col_end) {
            highlighted_indices.push(idx);
        }
    }
    if highlighted_indices.len() != 1 {
        return None;
    }
    let selected = highlighted_indices[0];

    // Scan upward for the OpenCode modal header ("Permission required" or "Always allow").
    let mut header_idx = None;
    for i in (0..bar_row_idx).rev() {
        let line = strip_opencode_gutter(&rows[i]);
        if line.contains("Permission required") || line.contains("Always allow") {
            header_idx = Some(i);
            break;
        }
    }
    let header_idx = header_idx?;
    let header_line = strip_opencode_gutter(&rows[header_idx])
        .trim_start_matches('△')
        .trim()
        .to_string();

    let body_lines: Vec<String> = rows[header_idx + 1..bar_row_idx]
        .iter()
        .map(|r| strip_opencode_gutter(r).to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let body_str = body_lines.join("\n");
    let is_shell = body_str.contains("# Shell command") || body_str.contains("$ ");
    let dangerous = if is_shell {
        !permit::danger("Bash", &body_str, None, Some(session_cwd)).is_empty()
    } else {
        false
    };

    let options: Vec<DetectedOption> = button_labels
        .into_iter()
        .enumerate()
        .map(|(idx, label)| DetectedOption {
            index: idx as u8,
            key: (idx + 1).to_string(),
            label,
            selected: idx == selected,
            resolve_keys: arrow_horizontal_keys(selected, idx),
        })
        .collect();

    build_detected(
        "opencode",
        header_line.clone(),
        (!body_str.is_empty()).then_some(body_str),
        None,
        format!("{header_line}?"),
        options,
        Some(vec![0x1b]),
        dangerous,
    )
}

fn parse_cursor_inline(rows: &[String]) -> Option<DetectedDialog> {
    let end = rows.iter().rposition(|r| !blank(r))?;
    let lower = rows[end].to_lowercase();
    if CURSOR_CUES.iter().any(|c| lower.contains(c)) {
        parse_aider_inline("cursor-agent", rows)
    } else {
        None
    }
}

fn parse_aider_inline(profile: &str, rows: &[String]) -> Option<DetectedDialog> {
    let end = rows.iter().rposition(|r| !blank(r))?;
    let line = rows[end].trim();
    // Require explicit (Y)es/(N)o option chain so ordinary prose ending with (y/n) never matches.
    let marker_pos = line.find("(Y)es/(N)o")?;
    let question_part = line[..marker_pos].trim();
    if question_part.is_empty() {
        return None;
    }
    let tail = &line[marker_pos..];
    let chain_end = tail
        .find(" [")
        .unwrap_or_else(|| tail.trim_end_matches(':').len());
    let chain = tail[..chain_end].trim().trim_end_matches(':');

    let default_label = tail
        .find('[')
        .and_then(|s| tail[s + 1..].find(']').map(|e| &tail[s + 1..s + 1 + e]));

    let mut options: Vec<DetectedOption> = Vec::new();
    for (idx, part) in chain.split('/').enumerate() {
        let p = part.trim();
        let after_open = p.strip_prefix('(')?;
        let close = after_open.find(')')?;
        let key_part = &after_open[..close];
        if key_part.chars().count() != 1 {
            return None;
        }
        let ch = key_part.chars().next()?;
        if !ch.is_ascii_alphabetic() {
            return None;
        }
        let rest = &after_open[close + 1..];
        let label = format!("{ch}{rest}");
        let key = ch.to_ascii_lowercase().to_string();
        let selected = default_label.is_some_and(|d| d.eq_ignore_ascii_case(&label));
        options.push(DetectedOption {
            index: idx as u8,
            key: key.clone(),
            label,
            selected,
            resolve_keys: vec![key.as_bytes()[0], b'\r'],
        });
    }
    if options.len() < 2 || options.len() > limits::MAX_DIALOG_OPTIONS {
        return None;
    }

    let title = if profile == "aider" {
        "Aider confirmation".to_string()
    } else {
        "Cursor Agent confirmation".to_string()
    };

    build_detected(
        profile,
        title,
        None,
        None,
        question_part.to_string(),
        options,
        None,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(s: &str) -> Vec<String> {
        s.lines().map(String::from).collect()
    }

    fn vt_from_ansi(cols: u16, rows_n: u16, ansi: &str) -> vt100::Parser {
        let mut p = vt100::Parser::new(rows_n, cols, 0);
        p.process(ansi.as_bytes());
        p
    }

    #[test]
    fn detects_exact_claude_subagent_dangerous_rm_screenshot() {
        let screen = "\
────────────────────────────────────────────────────────────────────────────────
 Bash command · from the general-purpose agent
 Run shell command
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 │ rm -rf \"$TARGET_DIR/old\"
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 │ Dangerous rm operation on possibly-empty variable path: \"$TARGET_DIR/old\"

 Do you want to proceed?
 ❯ 1. Yes
   2. No

 Esc to cancel · Tab to amend · ctrl+x ctrl+k twice to stop background agents";

        let d = detect_dialog_rows(Some("claude-code"), &rows(screen), "/work/proj")
            .expect("should detect Claude subagent dialog");
        assert_eq!(d.title, "Bash command · from the general-purpose agent");
        assert!(d
            .body
            .as_deref()
            .unwrap()
            .contains("rm -rf \"$TARGET_DIR/old\""));
        assert!(d
            .warning
            .as_deref()
            .unwrap()
            .contains("Dangerous rm operation on possibly-empty variable path"));
        assert_eq!(d.question, "Do you want to proceed?");
        assert!(d.dangerous);
        assert_eq!(d.cancel_keys, Some(vec![0x1b]));
        assert_eq!(d.options.len(), 2);
        assert_eq!(d.options[0].key, "1");
        assert_eq!(d.options[0].label, "Yes");
        assert!(d.options[0].selected);
        assert_eq!(d.options[0].resolve_keys, b"1");
        assert_eq!(d.options[1].key, "2");
        assert_eq!(d.options[1].label, "No");
        assert!(!d.options[1].selected);
        assert_eq!(d.options[1].resolve_keys, b"2");
    }

    const PLAN_SCREEN_HEAD: &str = "\
────────────────────────────────────────────────────────────────────────────────
 Ready to code?

 Here is Claude's plan:
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 Add a retry to the fetch helper

 1. Edit src/net.rs
 2. Add a unit test
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌

 Claude has written up a plan and is ready to execute. Would you like to proceed?
";

    fn plan_screen(options: &str, footer: &str) -> String {
        format!("{PLAN_SCREEN_HEAD}\n{options}\n\n{footer}")
    }

    #[test]
    fn detects_claude_plan_approval_variants() {
        let footer = " ctrl-g to edit in Vim · /work/app/.claude/plans/plan.md";
        let s = plan_screen(
            " ❯ 1. Yes, clear context (12% used) and auto-accept edits\n   2. Yes, auto-accept edits\n   3. Yes, manually approve edits\n   4. No, keep planning",
            footer,
        );
        let d = detect_dialog_rows(Some("claude-code"), &rows(&s), "/work/app").expect("plan");
        assert_eq!(d.title, "Plan approval");
        assert_eq!(
            d.question,
            "Claude has written up a plan and is ready to execute. Would you like to proceed?"
        );
        assert!(d.body.as_deref().unwrap().contains("Edit src/net.rs"));
        assert!(d.dangerous);
        assert_eq!(d.cancel_keys, Some(vec![0x1b]));
        assert_eq!(d.options.len(), 4);
        assert!(d.options[0].selected);
        assert_eq!(d.options[0].resolve_keys, b"1");
        assert_eq!(d.options[1].resolve_keys, b"2");
        assert_eq!(d.options[2].resolve_keys, b"3");
        assert_eq!(d.options[3].label, "No, keep planning");
        assert_eq!(d.options[3].resolve_keys, vec![0x1b]);

        let s = plan_screen(
            " ❯ 1. Yes, and bypass permissions\n   2. Yes, and manually approve edits\n   3. No, keep planning",
            footer,
        );
        let d = detect_dialog_rows(Some("claude-code"), &rows(&s), "/work/app").expect("old");
        assert!(d.dangerous);
        assert_eq!(d.options.len(), 3);
        assert_eq!(d.options[1].resolve_keys, b"2");

        let s = plan_screen(
            "   1. Yes, manually approve edits\n ❯ 2. No, keep planning",
            "",
        );
        let d = detect_dialog_rows(Some("claude-code"), &rows(&s), "/work/app").expect("safe");
        assert!(!d.dangerous);
        assert!(d.options[1].selected);

        let s = plan_screen(
            " ❯ 1. Yes, and use auto mode\n   2. No, refine with Ultraplan in a cloud session\n   3. No, keep planning",
            footer,
        );
        let d = detect_dialog_rows(Some("claude-code"), &rows(&s), "/work/app").expect("ultra");
        assert!(d.dangerous);
        assert_eq!(d.options[1].resolve_keys, b"2");
    }

    #[test]
    fn detects_claude_plan_approval_without_plan_body() {
        let s = "\
 Would you like to proceed?
 ❯ 1. Yes, and manually approve edits
   2. No, keep planning";
        let d = detect_dialog_rows(Some("claude-code"), &rows(s), "/work/app").expect("plan");
        assert!(d.body.is_none());
        assert!(!d.dangerous);
    }

    #[test]
    fn rejects_claude_plan_lookalikes() {
        let prose = "\
 Here is Claude's plan:
 Would you like to proceed?
 We should ask the user first.
 ❯";
        assert!(detect_dialog_rows(Some("claude-code"), &rows(prose), "/work/app").is_none());

        let no_keep = "\
 Would you like to proceed?
 ❯ 1. Yes
   2. No";
        assert!(detect_dialog_rows(Some("claude-code"), &rows(no_keep), "/work/app").is_none());

        let in_plan = "\
 Here is Claude's plan:
 Would you like to proceed?
 1. Yes, do it
 2. No, keep planning
 3. Something else

 more plan text
 and more
 and more
 and more
 and more
 and more";
        assert!(detect_dialog_rows(Some("claude-code"), &rows(in_plan), "/work/app").is_none());

        let s = plan_screen(
            " ❯ 1. Yes, manually approve edits\n   3. No, keep planning",
            "",
        );
        assert!(detect_dialog_rows(Some("claude-code"), &rows(&s), "/work/app").is_none());

        let s = plan_screen(
            " ❯ 1. Yes, manually approve edits\n   2. No, keep planning",
            "",
        );
        assert!(detect_dialog_rows(Some("codex"), &rows(&s), "/work/app").is_none());
    }

    #[test]
    fn claude_plan_body_is_capped() {
        let long = "x".repeat(150);
        let plan: String = (0..40).map(|_| format!(" {long}\n")).collect();
        let s = format!(
            " Here is Claude's plan:\n{plan}\n Would you like to proceed?\n ❯ 1. Yes, manually approve edits\n   2. No, keep planning"
        );
        let d = detect_dialog_rows(Some("claude-code"), &rows(&s), "/work/app").expect("plan");
        assert!(d.body.unwrap().len() <= limits::MAX_DIALOG_BODY);
    }

    #[test]
    fn detects_claude_real_fixtures_subagent_webfetch_and_trust() {
        let subagent =
            include_str!("../profiles/screens/claude-bash-subagent-warning-approval.txt");
        let d = detect_dialog_rows(Some("claude-code"), &rows(subagent), "/work/proj")
            .expect("claude subagent fixture");
        assert!(d.dangerous);
        assert!(d.warning.is_some());
        assert_eq!(d.options.len(), 2);

        let webfetch = include_str!("../profiles/screens/claude-webfetch-approval.txt");
        let d = detect_dialog_rows(Some("claude-code"), &rows(webfetch), "/work/proj")
            .expect("claude webfetch fixture");
        assert_eq!(d.title, "Fetch");
        assert!(!d.dangerous);
        assert_eq!(d.options.len(), 3);
        assert_eq!(d.options[2].resolve_keys, b"3");

        let trust = include_str!("../profiles/screens/claude-trust.txt");
        let d = detect_dialog_rows(Some("claude-code"), &rows(trust), "/work/proj")
            .expect("claude trust fixture");
        assert_eq!(d.options.len(), 2);
        assert!(d.options[0].selected);
        assert_eq!(d.options[0].resolve_keys, b"\r");
        assert_eq!(d.options[1].resolve_keys, b"\x1b[B\r");
    }

    #[test]
    fn detects_codex_approval_and_trust_fixtures() {
        let approval = include_str!("../profiles/screens/codex-approval.txt");
        let d = detect_dialog_rows(Some("codex"), &rows(approval), "/work/proj")
            .expect("codex approval");
        assert_eq!(d.options.len(), 3);
        assert_eq!(d.options[0].key, "y");
        assert_eq!(d.options[0].resolve_keys, b"y");
        assert_eq!(d.options[1].key, "p");
        assert_eq!(d.options[1].resolve_keys, b"p");
        assert_eq!(d.options[2].key, "esc");
        assert_eq!(d.options[2].resolve_keys, vec![0x1b]);

        let trust = include_str!("../profiles/screens/codex-trust.txt");
        let d = detect_dialog_rows(Some("codex"), &rows(trust), "/work/proj").expect("codex trust");
        assert_eq!(d.options.len(), 2);
        assert_eq!(d.options[0].resolve_keys, b"\r");
        assert_eq!(d.options[1].resolve_keys, b"\x1b[B\r");
    }

    #[test]
    fn detects_agy_and_cursor_agent_and_rejects_ordinary_menus() {
        let agy_screen = "\
  Requesting permission for: run_command
  rm -rf ./build

  Do you want to proceed?
  ❯ 1. Allow once
    2. Allow always
    3. Deny

  Enter to confirm · Esc to cancel";
        let d =
            detect_dialog_rows(Some("agy"), &rows(agy_screen), "/work/proj").expect("agy dialog");
        assert!(d.dangerous);
        assert_eq!(d.options.len(), 3);
        assert_eq!(d.options[0].resolve_keys, b"\r");
        assert_eq!(d.options[1].resolve_keys, b"\x1b[B\r");
        assert_eq!(d.options[2].resolve_keys, b"\x1b[B\x1b[B\r");

        // Ordinary settings/model menu ending in '?' MUST NOT match!
        let ordinary_menu = "\
  Which model would you like to use?
  ❯ 1. gemini-4-neon
    2. gemini-4-hydrogen

  Enter to confirm · Esc to cancel";
        assert!(detect_dialog_rows(Some("agy"), &rows(ordinary_menu), "/work/proj").is_none());
        assert!(
            detect_dialog_rows(Some("cursor-agent"), &rows(ordinary_menu), "/work/proj").is_none()
        );

        // AGY prompt with scrolled-off command body or non-header prose MUST fail closed!
        let agy_missing_body = "\
  Do you want to proceed?
  ❯ 1. Allow once
    2. Deny

  Enter to confirm · Esc to cancel";
        assert!(detect_dialog_rows(Some("agy"), &rows(agy_missing_body), "/work/proj").is_none());

        let agy_loose_prose = "\
  Review this file
  Do you want to proceed?
  ❯ 1. Allow once
    2. Deny

  Enter to confirm · Esc to cancel";
        assert!(detect_dialog_rows(Some("agy"), &rows(agy_loose_prose), "/work/proj").is_none());

        let agy_prefixed_proceed = "\
  Review this file
  Prompt: Do you want to proceed?
  ❯ 1. Allow once
    2. Deny

  Enter to confirm · Esc to cancel";
        assert!(
            detect_dialog_rows(Some("agy"), &rows(agy_prefixed_proceed), "/work/proj").is_none()
        );

        let cursor_trust = "\
  Workspace trust required
  Trust this workspace to allow running tools?
  ❯ 1. Trust this workspace
    2. Exit

  Enter to confirm · Esc to cancel";
        let d = detect_dialog_rows(Some("cursor-agent"), &rows(cursor_trust), "/work/proj")
            .expect("cursor trust");
        assert_eq!(d.options.len(), 2);
        assert!(!d.dangerous);
    }

    #[test]
    fn detects_opencode_selected_button_via_vt100_highlight_and_fails_closed_if_ambiguous() {
        // Button 1 ("Allow always") is reverse-highlighted (\x1b[7m...\x1b[0m).
        let ansi = "\
  ┃  △ Permission required\r\n\
  ┃    # Shell command\r\n\
  ┃\r\n\
  ┃  $ rm -rf ./tmp\r\n\
  ┃\r\n\
  ┃   Allow once   \x1b[7mAllow always\x1b[0m   Reject   ctrl+f fullscreen  ⇆ select  enter confirm";
        let p = vt_from_ansi(120, 24, ansi);
        let d = detect_dialog_screen(Some("opencode"), p.screen(), "/work/proj")
            .expect("opencode dialog with button 1 highlighted");
        assert!(d.dangerous);
        assert_eq!(d.options.len(), 3);
        assert!(d.options[1].selected);
        assert_eq!(d.options[0].resolve_keys, b"\x1b[D\r");
        assert_eq!(d.options[1].resolve_keys, b"\r");
        assert_eq!(d.options[2].resolve_keys, b"\x1b[C\r");

        // Plain text with NO highlight must fail closed!
        let plain = include_str!("../profiles/screens/opencode-permission.txt");
        let p_plain = vt_from_ansi(120, 40, &plain.replace('\n', "\r\n"));
        assert!(detect_dialog_screen(Some("opencode"), p_plain.screen(), "/work/proj").is_none());
    }

    #[test]
    fn detects_aider_inline_and_rejects_loose_yn_prose() {
        let aider = include_str!("../profiles/screens/aider-gitignore.txt");
        let d = detect_dialog_rows(Some("aider"), &rows(aider), "/work/proj")
            .expect("aider gitignore prompt");
        assert_eq!(d.options.len(), 2);
        assert_eq!(d.options[0].key, "y");
        assert_eq!(d.options[0].resolve_keys, b"y\r");
        assert!(d.options[0].selected);
        assert_eq!(d.options[1].key, "n");
        assert_eq!(d.options[1].resolve_keys, b"n\r");
        assert!(d.cancel_keys.is_none());

        let aider_all = "Run shell command? (Y)es/(N)o/(A)ll/(D)on't ask [Yes]:";
        let d = detect_dialog_rows(Some("aider"), &rows(aider_all), "/work/proj").unwrap();
        assert_eq!(d.options.len(), 4);
        assert_eq!(d.options[2].resolve_keys, b"a\r");
        assert_eq!(d.options[3].resolve_keys, b"d\r");

        // Loose prose ending with [y/N] or (y/n) must NOT false-positive.
        assert!(
            detect_dialog_rows(Some("aider"), &rows("Should we ship [y/N]"), "/work").is_none()
        );
        assert!(detect_dialog_rows(Some("aider"), &rows("Confirm (y/n)"), "/work").is_none());
    }

    #[test]
    fn false_positive_and_fail_closed_guards() {
        // Scrolled-up chat output containing a Claude prompt followed by normal prompt/text.
        let scrolled = "\
────────────────────────────────────────────────────────────────────────────────
 Bash command
 Run shell command
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 echo hi
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 Do you want to proceed?
 ❯ 1. Yes
   2. No
 Esc to cancel

❯ working on something else now";
        assert!(detect_dialog_rows(Some("claude-code"), &rows(scrolled), "/work/proj").is_none());

        // Top rule scrolled off viewport -> fail closed!
        let truncated_top = "\
 Bash command
 Run shell command
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 echo hi
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 Do you want to proceed?
 ❯ 1. Yes
   2. No
 Esc to cancel";
        assert!(
            detect_dialog_rows(Some("claude-code"), &rows(truncated_top), "/work/proj").is_none()
        );

        // Overlong body (> MAX_DIALOG_BODY) -> fail closed!
        let huge_cmd = "x".repeat(limits::MAX_DIALOG_BODY + 50);
        let huge_screen = format!(
            "────────────────────────────────────────────────────────────────────────────────\n\
             Bash command\n\
             ╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌\n\
             {huge_cmd}\n\
             ╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌\n\
             Do you want to proceed?\n\
             ❯ 1. Yes\n\
               2. No\n\
             Esc to cancel"
        );
        assert!(
            detect_dialog_rows(Some("claude-code"), &rows(&huge_screen), "/work/proj").is_none()
        );
    }

    #[test]
    fn aba_occurrence_generation_and_focus_invariance() {
        let s1 = "\
────────────────────────────────────────────────────────────────────────────────
 Bash command
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 ls -la
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 Do you want to proceed?
 ❯ 1. Yes
   2. No
 Esc to cancel";
        let s1_moved_focus = s1.replace(" ❯ 1. Yes\n   2. No", "   1. Yes\n ❯ 2. No");

        let mut state = DialogOccurrenceState::default();
        let d1 = detect_dialog_rows(Some("claude-code"), &rows(s1), "/work").unwrap();
        let live1 = state.observe("s_abc", Some(d1)).unwrap();

        // Moving focus does NOT change dialog_id or generation!
        let d1_focus =
            detect_dialog_rows(Some("claude-code"), &rows(&s1_moved_focus), "/work").unwrap();
        let live1_focus = state.observe("s_abc", Some(d1_focus)).unwrap();
        assert_eq!(live1.dialog.dialog_id, live1_focus.dialog.dialog_id);
        assert_eq!(live1.generation, live1_focus.generation);
        assert!(live1_focus.dialog.options[1].selected);

        // Once resolved, stays suppressed even if focus moves or screen hasn't cleared yet!
        state.mark_resolved(live1.generation);
        let d1_again =
            detect_dialog_rows(Some("claude-code"), &rows(&s1_moved_focus), "/work").unwrap();
        assert!(state.observe("s_abc", Some(d1_again)).is_none());

        // Dialog clears, then identical dialog reopens (ABA) -> brand new dialog_id!
        assert!(state.observe("s_abc", None).is_none());
        let d2 = detect_dialog_rows(Some("claude-code"), &rows(s1), "/work").unwrap();
        let live2 = state.observe("s_abc", Some(d2)).unwrap();
        assert_ne!(live1.dialog.dialog_id, live2.dialog.dialog_id);
        assert_eq!(live2.generation, live1.generation + 1);
    }

    #[test]
    fn a_burned_presence_nonce_is_gone_and_never_comes_back() {
        let mut state = DialogOccurrenceState::default();
        let (nonce, _) = state.presence_nonce(1, 1_000).unwrap();
        assert_eq!(
            state.current_presence_nonce(1).map(|p| p.0),
            Some(nonce.clone())
        );
        state.burn_presence();
        assert_eq!(state.current_presence_nonce(1), None);
        let (next, _) = state.presence_nonce(1, 1_000).unwrap();
        assert_ne!(next, nonce);
    }
}
