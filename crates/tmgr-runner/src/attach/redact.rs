use super::tool_detail::{
    agent_of, class_of, command_text, dir_of, normalize_home, patch_summary, patch_text, path_of,
    pattern_of, tool_note, url_of, Class,
};
use regex::{Captures, Regex};
use serde_json::Value;
use std::sync::OnceLock;
use tmgr_ipc::chat::ToolCall;

pub(crate) const SUMMARY_MAX: usize = 200;
pub(crate) const RESULT_LINES: usize = 8;
const INPUT_CAP: usize = 4096;
const RESULT_CAP: usize = 8192;
const ARG_MAX: usize = 40;
const MAX_ARGS: usize = 3;
const RESULT_CALLS: usize = 5;
const DIFF_LINES: usize = 40;
const DIFF_CAP: usize = 8192;
const DIFF_CONTEXT: usize = 2;
const MASK: &str = "…";

struct Rules {
    pem: Regex,
    auth: Regex,
    bearer: Regex,
    cookie: Regex,
    flag: Regex,
    user_flag: Regex,
    pass_flag: Regex,
    prog_pass: Regex,
    htpasswd: Regex,
    config_set: Regex,
    named: Regex,
    pass_named: Regex,
    json_named: Regex,
    header_named: Regex,
    xml_named: Regex,
    literal: Regex,
    userinfo_pw: Regex,
    userinfo: Regex,
    query: Regex,
    bot: Regex,
    reminder: Regex,
    hex: Regex,
    blob: Regex,
}

const VALUE: &str = r#""[^"]*"|'[^']*'|[^\s'"&;,]+"#;
const WORDS: &str = "secret|token|passw(?:or)?d|pwd|credential|api[_-]?key|apikey|access[_-]?key|private[_-]?key|signing[_-]?key|session[_-]?id|signature";
const SEGMENTS: &str = "key|auth|session|cookie|dsn|private";

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| {
        let re = |p: &str| Regex::new(p).expect("redaction pattern");
        let name = format!(
            r"(?:[A-Za-z0-9_.-]*(?:{WORDS})[A-Za-z0-9_.-]*|(?:[A-Za-z0-9_.-]*[_.-])?(?:{SEGMENTS})(?:[_.-][A-Za-z0-9_.-]*)?)"
        );
        let json_name = format!(
            r#"["'](?:[^"']*(?:{WORDS})[^"']*|(?:[^"']*[_.-])?(?:{SEGMENTS}|pass|pw)(?:[_.-][^"']*)?)["']"#
        );
        let flag_words = "password|passwd|pass|secret|token|api-?key|auth(?:orization|-?token|-?key|-?secret)|cookie|key|credential|signature|dsn";
        Rules {
            pem: re(r"(?s)-----BEGIN [A-Z ]*(?:PRIVATE KEY(?: BLOCK)?|CERTIFICATE)-----.*?(?:-----END [A-Z ]*(?:PRIVATE KEY(?: BLOCK)?|CERTIFICATE)-----|$)"),
            auth: re(r#"(?i)\b((?:proxy-)?authorization\s*[:=]\s*)(?:(?:bearer|basic|token|digest)\s+)?[^\s'"]+"#),
            bearer: re(r"(?i)\b(bearer\s+)([A-Za-z0-9._~+/=-]{8,})"),
            cookie: re(r#"(?i)\b((?:set-)?cookie\s*:[ \t]*)[^\r\n'"]*"#),
            flag: re(&format!(
                r#"(?i)((?:^|[\s='"])--[a-z0-9-]*(?:{flag_words})[a-z0-9-]*(?:=|\s+))("[^"]*"|'[^']*'|\S+)"#
            )),
            user_flag: re(r#"((?:^|\s)(?:-u|--user|--proxy-user|-b|--cookie))(?:=|\s+)?("[^"]*"|'[^']*'|\S+)"#),
            pass_flag: re(r#"((?:^|\s)-p)\s*("[^"]*"|'[^']*'|\S+)"#),
            prog_pass: re(r#"(?i)((?:^|\s)-(?:a|P|N|pass|passin|passout|storepass|keypass|srcstorepass|deststorepass)\s+)("[^"]*"|'[^']*'|\S+)"#),
            htpasswd: re(r"(\bhtpasswd\s+(?:-[A-Za-z]+\s+)*\S+\s+\S+\s+)\S+"),
            config_set: re(&format!(
                r#"(?i)\b((?:config|export|set|setenv|secret\s+set)\s+(?:--?[a-z-]+\s+)*[A-Za-z0-9_.:/@-]*(?:{WORDS}|_?authtoken)[A-Za-z0-9_.:/@-]*\s+)("[^"]*"|'[^']*'|\S+)"#
            )),
            named: re(&format!(r#"(?i)\b({name}\s*(?:=>|=)\s*)({VALUE})"#)),
            pass_named: re(&format!(
                r#"(?i)((?:^|[^A-Za-z0-9])(?:[A-Za-z0-9]+[_.-])*(?:pass|passphrase|pw)\s*(?:=>|=)\s*)({VALUE})"#
            )),
            json_named: re(&format!(
                r#"(?i)({json_name}\s*:\s*)("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[^,{{}}\s\[\]"']+)"#
            )),
            header_named: re(
                r#"(?i)\b([a-z0-9_-]*(?:api[_-]?key|token|secret|passw(?:or)?d|pass|pwd|passphrase)[a-z0-9_-]*[ \t]*:[ \t]*)("[^"]*"|'[^']*'|[^\s'",}]+)"#,
            ),
            xml_named: re(r"(?i)(<[a-z0-9_.-]*(?:password|passwd|secret|token|apikey|credential)[a-z0-9_.-]*>)[^<]+"),
            literal: re(concat!(
                r"\b(?:ghp|gho|ghs|ghu|ghr)_[A-Za-z0-9]{8,}",
                r"|\bgithub_pat_[A-Za-z0-9_]{8,}",
                r"|\bsk-[A-Za-z0-9_-]{8,}",
                r"|\bxox[abprs]-[A-Za-z0-9-]{8,}",
                r"|\bxapp-[A-Za-z0-9-]{8,}",
                r"|\bpypi-[A-Za-z0-9_-]{16,}",
                r"|\bhf_[A-Za-z0-9]{16,}",
                r"|\bSG\.[A-Za-z0-9_-]{16,}",
                r"|\bAGE-SECRET-KEY-[A-Z0-9]{8,}",
                r"|\bhvs\.[A-Za-z0-9_-]{16,}",
                r"|\bya29\.[A-Za-z0-9_-]{16,}",
                r"|\bglsa_[A-Za-z0-9_]{16,}",
                r"|\bdop_v1_[A-Za-z0-9]{16,}",
                r"|\bshp(?:at|ss|ca)_[A-Za-z0-9]{16,}",
                r"|\bHRKU-[A-Za-z0-9-]{16,}",
                r"|\bglc_[A-Za-z0-9+/=]{16,}",
                r"|\blin_api_[A-Za-z0-9]{16,}",
                r"|\bsq0atp-[A-Za-z0-9_-]{16,}",
                r"|\bpat-na1-[A-Za-z0-9-]{16,}",
                r"|hooks\.slack\.com/services/[A-Za-z0-9/]+",
                r"|\b(?:AKIA|ASIA)[A-Z0-9]{12,}",
                r"|\bAIza[0-9A-Za-z_-]{20,}",
                r"|\bglpat-[A-Za-z0-9_-]{8,}",
                r"|\bnpm_[A-Za-z0-9]{20,}",
                r"|\b[sr]k_(?:live|test)_[A-Za-z0-9]{8,}",
                r"|\beyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\.?[A-Za-z0-9_-]*",
            )),
            userinfo_pw: re(r"(\b[A-Za-z][A-Za-z0-9+.-]*://)[^\s/?#'\x22@]*:[^\s'\x22]*@"),
            userinfo: re(r"(\b[A-Za-z][A-Za-z0-9+.-]*://)[^\s/@'\x22]+@"),
            query: re(r"(\b[a-z][a-z0-9+.-]*://[^\s'\x22?#]*)\?[^\s'\x22#]*"),
            bot: re(r"(?i)(\bbot)[0-9]{5,}:[A-Za-z0-9_-]{20,}"),
            reminder: re(r"(?s)<system-reminder>.*?(?:</system-reminder>|$)"),
            hex: re(r"[0-9a-fA-F]{32,}"),
            blob: re(r"[A-Za-z0-9+/=_-]{32,}"),
        }
    })
}

fn blob_secret(s: &str) -> bool {
    let upper = s.bytes().any(|b| b.is_ascii_uppercase());
    let lower = s.bytes().any(|b| b.is_ascii_lowercase());
    let digits = s.bytes().filter(|b| b.is_ascii_digit()).count();
    let plain = s.bytes().all(|b| b.is_ascii_alphanumeric());
    if s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return false;
    }
    if s.contains('/') {
        return upper && lower && digits >= 2;
    }
    if plain {
        return digits > 0 && (upper || lower);
    }
    upper && lower && digits > 0
}

fn keep_prefix(c: &Captures) -> String {
    format!("{}{MASK}", &c[1])
}

fn has_word(text: &str, words: &[&str]) -> bool {
    text.split_whitespace()
        .any(|t| words.iter().any(|w| t.eq_ignore_ascii_case(w)))
}

fn replace_ctx(re: &Regex, s: &str, f: impl Fn(&str, bool, bool) -> Option<String>) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for m in re.find_iter(s) {
        let before = m.start() > 0 && bytes[m.start() - 1].is_ascii_alphanumeric();
        let after = m.end() < bytes.len() && bytes[m.end()].is_ascii_alphanumeric();
        out.push_str(&s[last..m.start()]);
        match f(m.as_str(), before, after) {
            Some(r) => out.push_str(&r),
            None => out.push_str(m.as_str()),
        }
        last = m.end();
    }
    out.push_str(&s[last..]);
    out
}

fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for n in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    chars.next();
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' || (n == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => {}
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

fn anonymize_homes(text: &str) -> String {
    static H: OnceLock<Regex> = OnceLock::new();
    let re = H.get_or_init(|| {
        Regex::new(r#"(^|[^A-Za-z0-9_./~-])/(?:Users|home)/[^/\s'"):,\];|&<>]+"#)
            .expect("home pattern")
    });
    re.replace_all(text, "${1}~").into_owned()
}

pub(crate) fn mask(text: &str) -> String {
    let r = rules();
    let text = normalize(text);
    let mut s = r.pem.replace_all(&text, MASK).into_owned();
    for re in [&r.auth, &r.cookie, &r.flag, &r.htpasswd, &r.config_set] {
        s = re
            .replace_all(&s, |c: &Captures| keep_prefix(c))
            .into_owned();
    }
    s = r
        .bearer
        .replace_all(&s, |c: &Captures| {
            let v = &c[2];
            if v.len() >= 20 || v.bytes().any(|b| b.is_ascii_digit()) {
                keep_prefix(c)
            } else {
                c[0].to_string()
            }
        })
        .into_owned();
    if has_word(&s, &["curl", "wget", "http", "https"]) || s.contains("http") {
        s = r
            .user_flag
            .replace_all(&s, |c: &Captures| {
                let v = c[2].trim_matches(|ch| ch == '\'' || ch == '"');
                if v.contains(':') || v.contains('=') {
                    format!("{} {MASK}", &c[1])
                } else {
                    c[0].to_string()
                }
            })
            .into_owned();
    }
    if has_word(
        &s,
        &[
            "sshpass", "mysql", "mariadb", "mongo", "mongosh", "ftp", "lftp", "7z", "7za", "unzip",
            "zip", "login",
        ],
    ) {
        s = r
            .pass_flag
            .replace_all(&s, |c: &Captures| {
                let v = c[2].trim_matches(|ch| ch == '\'' || ch == '"');
                if v.bytes().all(|b| b.is_ascii_digit()) {
                    c[0].to_string()
                } else {
                    format!("{} {MASK}", &c[1])
                }
            })
            .into_owned();
    }
    if has_word(
        &s,
        &[
            "redis-cli",
            "openssl",
            "keytool",
            "zip",
            "unzip",
            "7z",
            "7za",
            "ssh-keygen",
            "sqlcmd",
        ],
    ) {
        s = r
            .prog_pass
            .replace_all(&s, |c: &Captures| keep_prefix(c))
            .into_owned();
    }
    for re in [&r.pass_named, &r.named, &r.header_named] {
        s = re
            .replace_all(&s, |c: &Captures| keep_prefix(c))
            .into_owned();
    }
    s = r
        .json_named
        .replace_all(&s, |c: &Captures| format!("{}\"{MASK}\"", &c[1]))
        .into_owned();
    s = r
        .xml_named
        .replace_all(&s, |c: &Captures| keep_prefix(c))
        .into_owned();
    s = r
        .bot
        .replace_all(&s, |c: &Captures| format!("{}{MASK}", &c[1]))
        .into_owned();
    s = r.literal.replace_all(&s, MASK).into_owned();
    s = r
        .query
        .replace_all(&s, |c: &Captures| format!("{}?{MASK}", &c[1]))
        .into_owned();
    for re in [&r.userinfo_pw, &r.userinfo] {
        s = re
            .replace_all(&s, |c: &Captures| format!("{}{MASK}@", &c[1]))
            .into_owned();
    }
    s = replace_ctx(&r.hex, &s, |m, before, after| {
        let sha = m.len() == 40 && !before && !after && !m.bytes().any(|b| b.is_ascii_uppercase());
        (!sha).then(|| MASK.to_string())
    });
    r.blob
        .replace_all(&s, |c: &Captures| {
            if blob_secret(&c[0]) {
                MASK.to_string()
            } else {
                c[0].to_string()
            }
        })
        .into_owned()
}

fn cap_input(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let head = &text[..end];
    match head.rfind(char::is_whitespace) {
        Some(i) => &head[..i],
        None => "",
    }
}

fn r_strip(text: &str) -> String {
    rules().reminder.replace_all(text, "").into_owned()
}

pub(crate) fn trim_results(calls: &mut [ToolCall]) {
    let keep_from = calls.len().saturating_sub(RESULT_CALLS);
    for c in &mut calls[..keep_from] {
        c.result = None;
        c.diff = None;
    }
}

const LISTING_HEADS: [&str; 7] = ["ls", "find", "tree", "du", "df", "pwd", "cd"];
const FLAG_HEADS: [&str; 5] = ["wc", "head", "tail", "sort", "uniq"];
const BUILD_HEADS: [&str; 9] = [
    "cargo", "npm", "pnpm", "yarn", "go", "make", "pytest", "jest", "npx",
];
const BUILD_SUBS: [&str; 9] = [
    "test",
    "build",
    "check",
    "clippy",
    "fmt",
    "lint",
    "typecheck",
    "vitest",
    "jest",
];
const GIT_LISTING: [&str; 4] = ["status", "branch", "ls-files", "rev-parse"];
const GIT_STAT_ONLY: [&str; 4] = ["diff", "show", "stash", "log"];
const SENSITIVE: [&str; 13] = [
    "secret",
    "password",
    "passwd",
    "token",
    "credential",
    ".env",
    ".ssh",
    ".kube",
    ".aws",
    ".pem",
    "key",
    ".netrc",
    ".npmrc",
];

fn segment_allowed(seg: &str) -> bool {
    let words: Vec<&str> = seg.split_whitespace().collect();
    let Some(head) = words.first().copied() else {
        return true;
    };
    let rest = &words[1..];
    match head {
        "true" | "pwd" => true,
        "find" => !rest
            .iter()
            .any(|w| matches!(*w, "-exec" | "-execdir" | "-ok" | "-okdir" | "-delete")),
        h if LISTING_HEADS.contains(&h) => true,
        h if FLAG_HEADS.contains(&h) => rest
            .iter()
            .all(|w| w.starts_with('-') || w.bytes().all(|b| b.is_ascii_digit())),
        "git" => match rest.first().copied() {
            Some(sub) if GIT_LISTING.contains(&sub) => true,
            Some(sub) if GIT_STAT_ONLY.contains(&sub) => {
                rest.iter()
                    .any(|w| matches!(*w, "--stat" | "--name-only" | "--name-status" | "--oneline"))
                    && !rest.iter().any(|w| {
                        matches!(*w, "-p" | "--patch" | "-u" | "--cc" | "--no-index")
                            || w.contains(':')
                    })
            }
            _ => false,
        },
        "rg" | "grep" => rest.iter().any(|w| {
            matches!(
                *w,
                "-l" | "-c" | "--files" | "--files-with-matches" | "--count"
            )
        }),
        h if BUILD_HEADS.contains(&h) => rest.first().is_some_and(|s| BUILD_SUBS.contains(s)),
        _ => false,
    }
}

pub(crate) fn result_allowed(name: &str, input: &Value) -> bool {
    match name {
        "Bash" => {
            let cmd = first_str(input, &["command"])
                .unwrap_or("")
                .to_ascii_lowercase();
            if cmd.contains(['$', '`', '<']) || SENSITIVE.iter().any(|p| cmd.contains(p)) {
                return false;
            }
            let flat = cmd
                .replace("2>&1", " ")
                .replace(">&", " ")
                .replace("&&", ";")
                .replace("||", ";")
                .replace(['|', '\n', '&'], ";");
            flat.split(';').all(|seg| segment_allowed(seg.trim()))
        }
        "Glob" => true,
        "Grep" => input.get("output_mode").and_then(Value::as_str) != Some("content"),
        _ => false,
    }
}

fn clip_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn summary(text: &str) -> String {
    let masked = anonymize_homes(&mask(cap_input(text, INPUT_CAP)));
    clip_chars(&flat(&masked), SUMMARY_MAX)
}

pub(crate) fn excerpt(text: &str) -> Option<String> {
    let masked = anonymize_homes(&mask(&r_strip(cap_input(text, RESULT_CAP))));
    let lines: Vec<String> = masked
        .lines()
        .map(|l| clip_chars(l.trim_end(), SUMMARY_MAX))
        .filter(|l| !l.trim().is_empty())
        .take(RESULT_LINES)
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn hunk(out: &mut Vec<String>, old: &str, new: &str) {
    let old: Vec<&str> = cap_input(old, DIFF_CAP).lines().collect();
    let new: Vec<&str> = cap_input(new, DIFF_CAP).lines().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    if head == old.len() && head == new.len() {
        return;
    }
    let before = head.saturating_sub(DIFF_CONTEXT);
    out.extend(old[before..head].iter().map(|l| format!(" {l}")));
    out.extend(old[head..old.len() - tail].iter().map(|l| format!("-{l}")));
    out.extend(new[head..new.len() - tail].iter().map(|l| format!("+{l}")));
    let after = (old.len() - tail + DIFF_CONTEXT).min(old.len());
    out.extend(old[old.len() - tail..after].iter().map(|l| format!(" {l}")));
}

pub(crate) fn edit_diff(name: &str, input: &Value) -> Option<String> {
    let path = first_str(input, &["file_path", "path"])
        .unwrap_or("")
        .to_ascii_lowercase();
    if SENSITIVE.iter().any(|p| path.contains(p)) {
        return None;
    }
    let text = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("");
    let mut out = Vec::new();
    match name {
        "Edit" => hunk(&mut out, text("old_string"), text("new_string")),
        "MultiEdit" => {
            for e in input.get("edits").and_then(Value::as_array)?.iter() {
                let mark = out.len();
                if mark > 0 {
                    out.push("@@".into());
                }
                let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("");
                hunk(&mut out, s("old_string"), s("new_string"));
                if mark > 0 && out.len() == mark + 1 {
                    out.pop();
                }
                if out.len() > DIFF_LINES {
                    break;
                }
            }
        }
        "Write" => out.extend(
            cap_input(text("content"), DIFF_CAP)
                .lines()
                .map(|l| format!("+{l}")),
        ),
        _ => return None,
    }
    let masked = anonymize_homes(&mask(&out.join("\n")));
    let all: Vec<&str> = masked.lines().collect();
    let mut lines: Vec<String> = all
        .iter()
        .take(DIFF_LINES)
        .map(|l| clip_chars(l.trim_end(), SUMMARY_MAX))
        .collect();
    if all.len() > DIFF_LINES {
        lines.push("…".into());
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(crate) fn result_text(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter_map(|i| i.get("text").and_then(Value::as_str))
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        _ => None,
    }
}

fn first_str<'a>(input: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .filter(|s| !s.trim().is_empty())
}

fn arg_value(v: &Value) -> Option<String> {
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => return None,
    };
    Some(clip_chars(&flat(&mask(cap_input(&text, 512))), ARG_MAX))
}

fn secret_key(key: &str) -> bool {
    let probe = format!("{key}=x");
    mask(&probe) != probe
}

const BODY_WORDS: &[&str] = &[
    "arguments",
    "body",
    "caption",
    "chars",
    "code",
    "comment",
    "comments",
    "content",
    "contents",
    "data",
    "description",
    "detail",
    "details",
    "diff",
    "excerpt",
    "explanation",
    "feedback",
    "html",
    "input",
    "instruction",
    "instructions",
    "markdown",
    "memo",
    "message",
    "messages",
    "note",
    "notes",
    "output",
    "patch",
    "payload",
    "prompt",
    "prompts",
    "question",
    "rationale",
    "raw",
    "reason",
    "replacement",
    "reply",
    "response",
    "review",
    "script",
    "snippet",
    "source",
    "stderr",
    "stdin",
    "stdout",
    "summary",
    "text",
    "brief",
];

const BODY_COMPOUND: &[&str] = &[
    "md",
    "oldstring",
    "newstring",
    "oldstr",
    "newstr",
    "oldtext",
    "newtext",
    "oldcontent",
    "newcontent",
    "targetcontent",
    "replacementcontent",
    "searchtext",
    "replacetext",
    "filecontent",
    "filecontents",
];

fn body_key(key: &str) -> bool {
    let compact: String = key
        .bytes()
        .filter(|b| b.is_ascii_alphanumeric())
        .map(|b| (b as char).to_ascii_lowercase())
        .collect();
    if BODY_COMPOUND.iter().any(|k| compact == *k) {
        return true;
    }
    let bytes = key.as_bytes();
    let mut start = 0;
    for i in 0..=bytes.len() {
        let split = i == bytes.len()
            || matches!(bytes[i], b'_' | b'-' | b'.')
            || (i > start
                && i < bytes.len()
                && bytes[i].is_ascii_uppercase()
                && (bytes[i - 1].is_ascii_lowercase()
                    || (i + 1 < bytes.len() && bytes[i + 1].is_ascii_lowercase())));
        if split {
            if i > start {
                let word = &key[start..i];
                if BODY_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)) {
                    return true;
                }
            }
            start = if i < bytes.len() && matches!(bytes[i], b'_' | b'-' | b'.') {
                i + 1
            } else {
                i
            };
        }
    }
    false
}

fn key_args(input: &Value) -> String {
    let Some(map) = input.as_object() else {
        return String::new();
    };
    map.iter()
        .filter(|(k, _)| !body_key(k))
        .filter_map(|(k, v)| {
            if secret_key(k) {
                return arg_value(v).map(|_| format!("{k}={MASK}"));
            }
            arg_value(v).map(|v| format!("{k}={v}"))
        })
        .take(MAX_ARGS)
        .collect::<Vec<_>>()
        .join(" ")
}

fn detail(name: &str, input: &Value) -> (String, Option<String>) {
    let shown = name.to_string();
    match class_of(name) {
        Class::Shell => (
            shown,
            tool_note(input)
                .map(str::to_string)
                .or_else(|| command_text(input)),
        ),
        Class::Read | Class::Edit => (shown, path_of(input).map(normalize_home)),
        Class::Patch => (shown, patch_text(input).and_then(patch_summary)),
        Class::Search => {
            let dir = dir_of(input).map(normalize_home);
            let text = match (pattern_of(input).map(str::to_string), dir) {
                (Some(p), Some(dir)) => Some(format!("{p} in {dir}")),
                (Some(p), None) => Some(p),
                (None, dir) => dir,
            };
            (shown, text)
        }
        Class::WebSearch => (shown, pattern_of(input).map(str::to_string)),
        Class::Fetch => (shown, url_of(input).map(str::to_string)),
        Class::Agent => (
            if matches!(name, "Agent" | "Task") {
                "Agent".to_string()
            } else {
                shown
            },
            agent_of(input).map(str::to_string),
        ),
        Class::Other => {
            if name == "call_mcp_tool" {
                let word = |k: &str| {
                    first_str(input, &[k]).filter(|w| {
                        w.len() <= 48
                            && w.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':')
                            })
                    })
                };
                if let (Some(server), Some(tool)) = (word("ServerName"), word("ToolName")) {
                    let args = input.get("Arguments").unwrap_or(&Value::Null);
                    return (
                        format!("{server}.{tool}"),
                        Some(key_args(args)).filter(|a| !a.is_empty()),
                    );
                }
            }
            let mut parts = name.splitn(3, "__");
            let shown = match (parts.next(), parts.next(), parts.next()) {
                (Some("mcp"), Some(server), Some(tool)) => format!("{server}.{tool}"),
                _ => name.to_string(),
            };
            (shown, Some(key_args(input)).filter(|a| !a.is_empty()))
        }
    }
}

pub(crate) fn tool_call(name: &str, input: &Value) -> ToolCall {
    let (shown, text) = detail(name, input);
    ToolCall {
        n: 0,
        name: clip_chars(&flat(&mask(&shown)), 60),
        summary: text.map(|t| summary(&t)).unwrap_or_default(),
        result: None,
        diff: None,
        running: false,
        error: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
    const HEX: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    const B64: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY12";

    #[test]
    fn secrets_are_masked() {
        let cases: Vec<(String, &str)> = vec![
            (
                "curl -H 'Authorization: Bearer abc123def456' https://x.io".into(),
                "abc123def456",
            ),
            (
                "curl -H \"authorization: Basic dXNlcjpwYXNz\" x".into(),
                "dXNlcjpwYXNz",
            ),
            ("echo Bearer abcdefghijk1".into(), "abcdefghijk1"),
            ("login --password hunter2hunter2".into(), "hunter2hunter2"),
            ("login --password=hunter2hunter2".into(), "hunter2hunter2"),
            ("mysql --pass 'my secret pw'".into(), "secret pw"),
            ("curl -u admin:s3cr3tpass https://x".into(), "s3cr3tpass"),
            ("PASSWORD=hunter2hunter2 ./run".into(), "hunter2hunter2"),
            (
                "export GITHUB_TOKEN=ghp_abcdefghijklmnop1234".into(),
                "abcdefghijklmnop1234",
            ),
            ("api_key=zzzzzzzzzzzz1 x".into(), "zzzzzzzzzzzz1"),
            (
                "curl 'https://x/api?access_token=abcdef123456&b=1'".into(),
                "abcdef123456",
            ),
            ("MY_SECRET_VALUE=\"two words\" cmd".into(), "two words"),
            (
                "AWS_SECRET_ACCESS_KEY=abcdEFGH1234 run".into(),
                "abcdEFGH1234",
            ),
            ("echo AKIAIOSFODNN7EXAMPLE".into(), "AKIAIOSFODNN7EXAMPLE"),
            (
                "git push https://gho_abcdefghijkl1234@github.com/x".into(),
                "gho_abcdefghijkl1234",
            ),
            (
                "tok github_pat_11ABCDEFG0abcdefghijkl_mnop".into(),
                "github_pat_11ABCDEFG0abcdefghijkl_mnop",
            ),
            (
                "key sk-ant-api03-abcdefghijklmnop".into(),
                "sk-ant-api03-abcdefghijklmnop",
            ),
            (
                "slack xoxb-123456789012-abcdefghij".into(),
                "xoxb-123456789012-abcdefghij",
            ),
            (format!("jwt {JWT}"), "dozjgNryP4J3jVmNHl0w5N"),
            (format!("sha {HEX}"), HEX),
            (format!("blob {B64}"), "bPxRfiCYEXAMPLEKEY12"),
            ("postgres://admin:pw0rd@db.example.com/app".into(), "pw0rd"),
            ("Cookie: session=abc123; other=1".into(), "abc123"),
            ("{\"api_key\": \"abcdef\", \"n\": 1}".into(), "abcdef"),
            ("X-Api-Key: abcdef123".into(), "abcdef123"),
            (
                "-----BEGIN RSA PRIVATE KEY-----\nMIIEabc\n-----END RSA PRIVATE KEY-----".into(),
                "MIIEabc",
            ),
            (
                "-----BEGIN PRIVATE KEY-----\nMIIEabc\nnever ends".into(),
                "MIIEabc",
            ),
            (
                "kubectl create secret generic x --from-literal=password=hunter2hunter2".into(),
                "hunter2hunter2",
            ),
            (
                "helm install --set auth.password=hunter2hunter2 x".into(),
                "hunter2hunter2",
            ),
            (
                "docker run -e PGPASSWORD=hunter2hunter2 img".into(),
                "hunter2hunter2",
            ),
            (
                "sshpass -p hunter2hunter2 ssh host".into(),
                "hunter2hunter2",
            ),
            ("mysql -u root -phunter2hunter2 db".into(), "hunter2hunter2"),
            (
                "curl 'https://s3.example.com/b/k?X-Amz-Signature=abcdef123456&X-Amz-Expires=60'"
                    .into(),
                "abcdef123456",
            ),
            (
                "curl https://hooks.slack.com/services/T000/B000/abcdefghijkl".into(),
                "abcdefghijkl",
            ),
            (
                "curl https://api.telegram.org/bot123456789:AAabcdefghijklmnopqrstuvwxyz/getMe"
                    .into(),
                "AAabcdefghijklmnopqrstuvwxyz",
            ),
            (
                "psql \"host=db password=hunter2hunter2 user=x\"".into(),
                "hunter2hunter2",
            ),
            ("echo to\u{200b}ken=hunter2hunter2".into(), "hunter2hunter2"),
            (
                "echo \u{1b}[31mtoken=hunter2hunter2".into(),
                "hunter2hunter2",
            ),
            ("SESSION_ID=abcdefghijkl run".into(), "abcdefghijkl"),
            (
                "hf_abcdefghijklmnopqrstuv".into(),
                "hf_abcdefghijklmnopqrstuv",
            ),
            (
                "cat <<EOF > .env\nDB_PASSWORD=hunter2hunter2\nEOF".into(),
                "hunter2hunter2",
            ),
            ("-----BEGIN PGP PRIVATE KEY BLOCK-----\nlQOYBF\n-----END PGP PRIVATE KEY BLOCK-----".into(), "lQOYBF"),
            ("password: \"hunter2hunter2\"".into(), "hunter2hunter2"),
            ("  db_password: 'hunter2hunter2'".into(), "hunter2hunter2"),
            (":password => 'hunter2hunter2'".into(), "hunter2hunter2"),
            ("--password hunter2hunter2 login".into(), "hunter2hunter2"),
            ("DB_PASS=hunter2hunter2 run".into(), "hunter2hunter2"),
            ("echo \"pw=hunter2hunter2\"".into(), "hunter2hunter2"),
            ("curl --user=admin:hunter2hunter2 https://x.io".into(), "hunter2hunter2"),
            ("curl -uadmin:hunter2hunter2 https://x.io".into(), "hunter2hunter2"),
            ("redis-cli -a hunter2hunter2 ping".into(), "hunter2hunter2"),
            ("openssl enc -pass pass:hunter2hunter2 -in a".into(), "hunter2hunter2"),
            ("zip -P hunter2hunter2 a.zip b".into(), "hunter2hunter2"),
            ("keytool -storepass hunter2hunter2 -list".into(), "hunter2hunter2"),
            ("htpasswd -b file user hunter2hunter2".into(), "hunter2hunter2"),
            ("npm config set //r.example/:_authToken hunter2hunter2".into(), "hunter2hunter2"),
            ("git config user.token hunter2hunter2".into(), "hunter2hunter2"),
            (format!("shp{}", "at_0123456789abcdef0123456789abcdef"), "0123456789abcdef0123456789abcdef"),
            ("vault login hvs.CAESabcdefghijklmnopqrstuv".into(), "CAESabcdefghijklmnopqrstuv"),
            ("https://admin:ab/cd+ef@db.example.com/x".into(), "ab/cd+ef"),
            ("mysql://root:p@ss:w0rd@h/db".into(), "w0rd"),
            ("<password>hunter2hunter2</password>".into(), "hunter2hunter2"),
            ("{\"credentials\": {\"secret\": \"hunter2hunter2\"}}".into(), "hunter2hunter2"),
            ("{'password': 'hunter2hunter2'}".into(), "hunter2hunter2"),
            ("ssh-keygen -N hunter2hunter2 -f k".into(), "hunter2hunter2"),
            ("tok glc_abcdefghijklmnopqrstuv".into(), "glc_abcdefghijklmnopqrstuv"),
            ("token\n0123456789abcdefghijklmnopqrstuvwxyz".into(), "0123456789abcdefghijklmnopqrstuvwxyz"),
        ];
        for (input, secret) in cases {
            let out = mask(&input);
            assert!(!out.contains(secret), "{input} -> {out}");
            assert!(out.contains(MASK), "{input} -> {out}");
        }
    }

    #[test]
    fn ordinary_text_survives() {
        let cases = [
            "git commit -m 'fix the parser'",
            "cargo test -p tmgr-runner --lib chat::",
            "/Volumes/OwnProjects/tmgr.dev/task-manager-ui/src/manager/store.ts",
            "src/manager/components/ActivityRow",
            "rg -n 'fn main' crates",
            "https://tmgr.dev/tmgrdev/tasks/11317",
            "find . -name '*.rs' -print",
            "mkdir -p /tmp/a/b",
            "git show 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b",
            "ssh -p 22 host",
            "git checkout -b feature/x",
            "git push -u origin main",
            "mkdir -p /tmp/mysql-data",
            "psql -p 5432 db",
            "cat crates/tmgr-runner/src/attach/RedactRules2Helper.rs",
            "git log --author=bob",
            "{\"primaryKey\": \"id\", \"keywords\": [\"cli\"]}",
            "bearer tokens and Bearer authentication",
        ];
        for c in cases {
            assert_eq!(mask(c), c);
        }
    }

    #[test]
    fn a_secret_cut_by_the_input_cap_is_not_left_half_visible() {
        let text = format!(
            "{} ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "a ".repeat(INPUT_CAP / 2 - 8)
        );
        let out = summary(&text);
        assert!(!out.contains("ghp_"), "{out}");
        let secret_at_edge = format!("{}ghp_abcdefghijklmnop", "x".repeat(INPUT_CAP - 12));
        assert!(!summary(&secret_at_edge).contains("ghp_"));
    }

    #[test]
    fn a_summary_is_masked_before_it_is_clipped() {
        let text = format!(
            "{} Authorization: Bearer abcdefghijklmnopqrstuv",
            "y".repeat(SUMMARY_MAX - 22)
        );
        let out = summary(&text);
        assert!(!out.contains("abcdef"), "{out}");
        assert!(out.chars().count() <= SUMMARY_MAX);
    }

    #[test]
    fn summaries_are_one_line_and_at_most_200_chars() {
        let out = summary(&format!("echo a\n\n  echo b\t{}", "z ".repeat(300)));
        assert!(!out.contains('\n') && out.starts_with("echo a echo b"));
        assert_eq!(out.chars().count(), SUMMARY_MAX);
        assert!(out.ends_with('…'));
    }

    #[test]
    fn an_excerpt_keeps_eight_masked_lines_and_nothing_for_empty_output() {
        let text = (0..20)
            .map(|i| format!("line {i} token=abcdefgh"))
            .collect::<Vec<_>>()
            .join("\n");
        let out = excerpt(&text).unwrap();
        assert_eq!(out.lines().count(), RESULT_LINES);
        assert!(!out.contains("abcdefgh"));
        assert_eq!(excerpt("  \n\n"), None);
        let long = excerpt(&"w".repeat(1000)).unwrap();
        assert_eq!(long.chars().count(), SUMMARY_MAX);
    }

    #[test]
    fn a_result_is_read_from_a_string_or_text_blocks() {
        assert_eq!(result_text(&json!("hi")).as_deref(), Some("hi"));
        let blocks = json!([{"type": "text", "text": "a"}, {"type": "image"}, {"type": "text", "text": "b"}]);
        assert_eq!(result_text(&blocks).as_deref(), Some("a\nb"));
        assert_eq!(result_text(&json!(null)), None);
    }

    #[test]
    fn masking_is_idempotent_and_leaves_no_long_piece_of_a_secret_after_any_clip() {
        let secrets = [
            JWT,
            B64,
            "ghp_abcdefghijklmnopqrstuvwxyz0123",
            "AKIAIOSFODNN7EXAMPLE",
            HEX,
        ];
        for secret in secrets {
            for width in 1..=secret.len() {
                let text = format!("run token={}", &secret[..width]);
                let out = summary(&text);
                assert_eq!(mask(&out), out, "{text}");
                for w in secret.as_bytes().windows(8.min(width)) {
                    let piece = std::str::from_utf8(w).unwrap();
                    assert!(
                        piece.len() < 8 || !out.contains(piece),
                        "{secret} {width} {out}"
                    );
                }
            }
        }
    }

    #[test]
    fn results_are_shown_only_for_listing_tools_and_never_for_secret_sources() {
        let yes = [
            ("Bash", json!({"command": "cargo test"})),
            ("Bash", json!({"command": "cd a && git status | head -5"})),
            ("Bash", json!({"command": "cargo test 2>&1 | tail -20"})),
            ("Bash", json!({"command": "git diff --stat"})),
            ("Glob", json!({"pattern": "*.rs"})),
            ("Grep", json!({"pattern": "x"})),
        ];
        for (n, i) in yes {
            assert!(result_allowed(n, &i), "{n}");
        }
        let no = [
            ("Read", json!({"file_path": "/a"})),
            ("Edit", json!({})),
            ("Write", json!({})),
            ("WebFetch", json!({"url": "https://x.io"})),
            ("mcp__a__b", json!({})),
            ("Agent", json!({})),
            ("Grep", json!({"pattern": "x", "output_mode": "content"})),
            ("Bash", json!({"command": "cat .env"})),
            ("Bash", json!({"command": "head config/app.yml"})),
            ("Bash", json!({"command": "sort ~/.pgpass"})),
            ("Bash", json!({"command": "npm run env"})),
            ("Bash", json!({"command": "git diff"})),
            (
                "Bash",
                json!({"command": "git show HEAD:config/database.yml"}),
            ),
            ("Bash", json!({"command": "git log -p"})),
            ("Bash", json!({"command": "ls & cat config/app.yml"})),
            ("Bash", json!({"command": "sort < config/database.yml"})),
            ("Bash", json!({"command": "find . -exec cat {} \\;"})),
            ("Bash", json!({"command": "echo $DB_PASSWORD"})),
            ("Bash", json!({"command": "cat config/app.yml"})),
            (
                "Bash",
                json!({"command": "kubectl -n prod get secret db -o yaml"}),
            ),
            ("Bash", json!({"command": "ls && printenv"})),
            (
                "Bash",
                json!({"command": "aws ssm get-parameter --with-decryption"}),
            ),
            ("Bash", json!({"command": "env"})),
            ("Bash", json!({"command": "printenv | sort"})),
            ("Bash", json!({"command": "kubectl get secret x -o yaml"})),
            ("Bash", json!({"command": "gh auth token"})),
            ("Bash", json!({"command": "cat ~/.ssh/id_ed25519"})),
        ];
        for (n, i) in no {
            assert!(!result_allowed(n, &i), "{n} {i}");
        }
    }

    #[test]
    fn a_secret_mcp_key_never_shows_its_value() {
        let c = tool_call(
            "mcp__x__login",
            &json!({"password": "correct horse battery staple", "user": "bob"}),
        );
        assert_eq!(c.summary, "password=… user=bob");
    }

    #[test]
    fn only_the_latest_calls_keep_their_result() {
        let mut calls: Vec<ToolCall> = (0..8)
            .map(|i| ToolCall {
                n: i,
                name: "Bash".into(),
                summary: String::new(),
                result: Some("x".into()),
                diff: None,
                running: false,
                error: false,
            })
            .collect();
        trim_results(&mut calls);
        assert_eq!(
            calls.iter().filter(|c| c.result.is_some()).count(),
            RESULT_CALLS
        );
        assert!(calls[7].result.is_some() && calls[0].result.is_none());
    }

    #[test]
    fn edit_diffs_keep_two_context_lines_and_are_cut_and_masked() {
        let old = "a\nb\nc\nd\ne\nf\ng";
        let new = "a\nb\nc\nD\ne\nf\ng";
        let d = edit_diff(
            "Edit",
            &json!({"file_path": "/p/x.rs", "old_string": old, "new_string": new}),
        );
        assert_eq!(d.as_deref(), Some(" b\n c\n-d\n+D\n e\n f"));
        let multi = json!({"file_path": "/p/x.rs", "edits": [
            {"old_string": "x", "new_string": "y"},
            {"old_string": "same", "new_string": "same"},
            {"old_string": "p", "new_string": "q"}]});
        assert_eq!(
            edit_diff("MultiEdit", &multi).as_deref(),
            Some("-x\n+y\n@@\n-p\n+q")
        );
        let big = (0..100)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let w = edit_diff(
            "Write",
            &json!({"file_path": "/Users/bob/p/x.rs", "content": big}),
        )
        .unwrap();
        assert_eq!(w.lines().count(), DIFF_LINES + 1);
        assert!(w.ends_with("\n…"));
        let s = edit_diff(
            "Write",
            &json!({"file_path": "/p/x", "content": format!("cd /Users/bob/p {JWT}")}),
        )
        .unwrap();
        assert!(!s.contains(JWT) && !s.contains("bob"), "{s}");
        assert_eq!(
            edit_diff(
                "Write",
                &json!({"file_path": "/p/id_rsa.pem", "content": "k"})
            ),
            None
        );
        assert_eq!(edit_diff("Read", &json!({"file_path": "/p/x"})), None);
        assert_eq!(
            edit_diff(
                "Edit",
                &json!({"file_path": "/p/x", "old_string": "s", "new_string": "s"})
            ),
            None
        );
    }

    #[test]
    fn a_system_reminder_is_dropped_from_a_result() {
        let out = excerpt("ok\n<system-reminder>\nsecret rule\n</system-reminder>\ndone").unwrap();
        assert_eq!(out, "ok\ndone");
    }

    #[test]
    fn calls_show_what_the_tool_does() {
        let call = |n: &str, i: Value| {
            let c = tool_call(n, &i);
            (c.name, c.summary)
        };
        let cases = [
            (
                call("Bash", json!({"command": "ls -la /tmp"})),
                ("Bash", "ls -la /tmp"),
            ),
            (
                call("Read", json!({"file_path": "/a/b.rs"})),
                ("Read", "/a/b.rs"),
            ),
            (
                call("Edit", json!({"file_path": "/a/b.rs", "old_string": "x"})),
                ("Edit", "/a/b.rs"),
            ),
            (
                call("Grep", json!({"pattern": "fn main", "path": "src"})),
                ("Grep", "fn main in src"),
            ),
            (
                call("Glob", json!({"pattern": "**/*.rs"})),
                ("Glob", "**/*.rs"),
            ),
            (
                call("WebFetch", json!({"url": "https://example.com/x"})),
                ("WebFetch", "https://example.com/x"),
            ),
            (
                call(
                    "mcp__tmgr__get_task",
                    json!({"taskId": 5, "nested": {"a": 1}}),
                ),
                ("tmgr.get_task", "taskId=5"),
            ),
            (call("Whatever", json!({})), ("Whatever", "")),
        ];
        for ((name, summary), (en, es)) in cases {
            assert_eq!((name.as_str(), summary.as_str()), (en, es));
        }
    }

    #[test]
    fn call_summaries_mask_secrets_in_every_tool() {
        let c = tool_call(
            "Bash",
            &json!({"command": "curl -H 'Authorization: Bearer abcdefgh12345' x"}),
        );
        assert!(!c.summary.contains("abcdefgh12345"));
        let c = tool_call(
            "mcp__x__login",
            &json!({"password": "hunter2hunter2", "user": "bob"}),
        );
        assert!(!c.summary.contains("hunter2hunter2") && c.summary.contains("user=bob"));
        let c = tool_call(
            "WebFetch",
            &json!({"url": "https://x.io/?token=abcdefgh12345"}),
        );
        assert!(!c.summary.contains("abcdefgh12345"));
        let c = tool_call("Read", &json!({"file_path": format!("/a/{HEX}")}));
        assert!(!c.summary.contains(HEX));
    }

    #[test]
    fn agy_codex_and_opencode_tools_show_what_they_do() {
        let call = |n: &str, i: Value| {
            let c = tool_call(n, &i);
            (c.name, c.summary)
        };
        let cases = [
            (
                call(
                    "run_command",
                    json!({"CommandLine": "git status", "toolSummary": "Check repo state", "WaitMsBeforeAsync": 500}),
                ),
                ("run_command", "Check repo state"),
            ),
            (
                call("run_command", json!({"CommandLine": "cargo test -p tmgr"})),
                ("run_command", "cargo test -p tmgr"),
            ),
            (
                call("exec_command", json!({"cmd": "rg -n main src", "workdir": "/w"})),
                ("exec_command", "rg -n main src"),
            ),
            (
                call("shell", json!({"command": ["bash", "-lc", "ls -la"]})),
                ("shell", "ls -la"),
            ),
            (
                call("bash", json!({"command": "npm test", "description": "Run tests"})),
                ("bash", "npm test"),
            ),
            (
                call("read_file", json!({"Path": "/srv/app/a.rs", "StartLine": 1})),
                ("read_file", "/srv/app/a.rs"),
            ),
            (
                call("edit_file", json!({"Path": "/Users/someone/p/a.rs", "Target": "SECRET_BODY", "Replacement": "SECRET_BODY2"})),
                ("edit_file", "~/p/a.rs"),
            ),
            (
                call("write_file", json!({"Path": "/home/dev/x.md", "Content": "SECRET_BODY"})),
                ("write_file", "~/x.md"),
            ),
            (
                call("read", json!({"filePath": "/srv/b.ts"})),
                ("read", "/srv/b.ts"),
            ),
            (
                call("apply_patch", json!("*** Begin Patch\n*** Update File: src/a.rs\n@@\n-SECRET_BODY\n+SECRET_BODY2\n*** End Patch")),
                ("apply_patch", "Update src/a.rs"),
            ),
            (
                call("search_web", json!({"query": "rust serde untagged"})),
                ("search_web", "rust serde untagged"),
            ),
            (
                call("grep_search", json!({"Query": "TODO", "SearchPath": "/Users/someone/p"})),
                ("grep_search", "TODO in ~/p"),
            ),
            (
                call("find_by_name", json!({"Pattern": "*.rs", "SearchDirectory": "src"})),
                ("find_by_name", "*.rs in src"),
            ),
            (
                call("webfetch", json!({"url": "https://example.com/x"})),
                ("webfetch", "https://example.com/x"),
            ),
            (
                call("task", json!({"description": "Explore the repo", "prompt": "SECRET_BODY"})),
                ("task", "Explore the repo"),
            ),
            (
                call("invoke_subagent", json!({"Role": "reviewer", "Prompt": "SECRET_BODY", "Model": "flash"})),
                ("invoke_subagent", "reviewer"),
            ),
            (
                call(
                    "call_mcp_tool",
                    json!({"ServerName": "exa", "ToolName": "search", "Arguments": {"query": "x", "numResults": 8, "prompt": "SECRET_BODY"}}),
                ),
                ("exa.search", "query=x numResults=8"),
            ),
            (
                call("post_message", json!({"text": "SECRET_BODY"})),
                ("post_message", ""),
            ),
            (
                call("swarm", json!({"action": "add", "name": "w1", "brief": "SECRET_BODY"})),
                ("swarm", "action=add name=w1"),
            ),
            (
                call("mcp__exa__web_search_exa", json!({"query": "codex"})),
                ("exa.web_search_exa", "query=codex"),
            ),
        ];
        for ((name, summary), (en, es)) in cases {
            assert_eq!((name.as_str(), summary.as_str()), (en, es));
            assert!(!summary.contains("SECRET_BODY"));
        }
    }

    #[test]
    fn commands_of_every_agent_are_masked_cleaned_and_clipped() {
        for (name, key) in [
            ("run_command", "CommandLine"),
            ("exec_command", "cmd"),
            ("bash", "command"),
            ("Bash", "command"),
        ] {
            let bearer = format!("{}{}", "tok", "1234567890");
            let sk = format!("{}-{}", "sk", "0000111122223333");
            let cmd = format!(
                "curl -H 'Authorization: Bearer {bearer}' https://u:pw123456@x.io/?token=zzzzzzzz1 --password hunter2hunter2 API_KEY={sk}"
            );
            let c = tool_call(name, &json!({key: cmd}));
            for leaked in [
                bearer.as_str(),
                "pw123456",
                "zzzzzzzz1",
                "hunter2hunter2",
                sk.as_str(),
            ] {
                assert!(!c.summary.contains(leaked), "{name}: {}", c.summary);
            }
            assert!(c.summary.starts_with("curl"));
        }
        let c = tool_call(
            "run_command",
            &json!({"CommandLine": "echo \u{1b}[31mred\u{1b}[0m \u{202e}evil\n\n  spaced\tout"}),
        );
        assert_eq!(c.summary, "echo red evil spaced out");
        let c = tool_call("run_command", &json!({"CommandLine": "x".repeat(900)}));
        assert_eq!(c.summary.chars().count(), SUMMARY_MAX);
        assert!(c.summary.ends_with('…'));
        let gh = format!("{}_{}", "ghp", "1234567890abcdef");
        let c = tool_call(
            "run_command",
            &json!({"toolSummary": format!("deploy with token={gh}")}),
        );
        assert!(!c.summary.contains(&gh));
    }

    #[test]
    fn body_like_arguments_never_show_in_the_generic_summary() {
        let c = tool_call(
            "some_tool",
            &json!({"content": "BODY", "message": "BODY", "prompt": "BODY", "id": 7}),
        );
        assert_eq!(c.summary, "id=7");
    }

    #[test]
    fn shell_redirections_and_chained_commands_anonymize_homes() {
        assert_eq!(summary("echo x >/Users/alice/out"), "echo x >~/out");
        assert_eq!(summary("cat </home/alice/in"), "cat <~/in");
        assert_eq!(summary("cmd|/home/alice/tool"), "cmd|~/tool");
        assert_eq!(summary("cd /tmp;/Users/alice/bin"), "cd /tmp;~/bin");
        assert_eq!(summary("true&&/Users/alice/run"), "true&&~/run");
        assert_eq!(summary("cd /Users/alice;ls"), "cd ~;ls");
        assert_eq!(summary("/srv/home/alice/x"), "/srv/home/alice/x");
        assert_eq!(
            summary("https://x.io/Users/alice"),
            "https://x.io/Users/alice"
        );
    }

    #[test]
    fn generic_mcp_comment_and_review_bodies_never_leak() {
        let c = tool_call(
            "mcp__codex_apps__github_add_comment_to_issue",
            &json!({
                "owner": "tmgr-dev",
                "repo": "frontend",
                "issue_number": 42,
                "comment": "SECRET_COMMENT_TEXT",
                "commentBody": "SECRET_CAMEL_BODY"
            }),
        );
        assert_eq!(c.name, "codex_apps.github_add_comment_to_issue");
        assert!(!c.summary.contains("SECRET_COMMENT_TEXT"), "{}", c.summary);
        assert!(!c.summary.contains("SECRET_CAMEL_BODY"), "{}", c.summary);
        assert!(c.summary.contains("owner=tmgr-dev"));
        assert!(c.summary.contains("issue_number=42"));

        let c = tool_call(
            "mcp__github__create_review",
            &json!({
                "pull_number": 10,
                "event": "COMMENT",
                "review": "SECRET_REVIEW_TEXT",
                "review_note": "SECRET_NOTE"
            }),
        );
        assert!(!c.summary.contains("SECRET_REVIEW_TEXT"), "{}", c.summary);
        assert!(!c.summary.contains("SECRET_NOTE"), "{}", c.summary);
        assert!(c.summary.contains("pull_number=10"));

        let c = tool_call(
            "mcp__x__post",
            &json!({
                "id": 9,
                "HTMLBody": "SECRET_HTML",
                "getHTTPBody": "SECRET_HTTP",
                "MIMEContent": "SECRET_MIME",
                "PRReview": "SECRET_PR",
                "oldString": "SECRET_OLD_CAMEL",
                "newString": "SECRET_NEW_CAMEL",
                "old-string": "SECRET_OLD_KEBAB",
                "new-string": "SECRET_NEW_KEBAB",
                "old_str": "SECRET_OLD_STR",
                "new_str": "SECRET_NEW_STR"
            }),
        );
        assert_eq!(c.summary, "id=9");
    }

    #[test]
    fn summaries_drop_terminal_escapes_bidi_controls_and_foreign_homes() {
        let s = summary("cd /Users/someone/proj && echo \u{1b}]0;title\u{7}ok \u{2066}x\u{2069} \u{1b}P1;2|data\u{1b}\\done");
        assert_eq!(s, "cd ~/proj && echo ok x done");
        assert_eq!(summary("ls '/home/dev/a b'"), "ls '~/a b'");
        assert_eq!(
            summary("/srv/home/dev/x /srv/app"),
            "/srv/home/dev/x /srv/app"
        );
        assert_eq!(summary("FOO=/Users/me/x cmd"), "FOO=~/x cmd");
    }

    #[test]
    fn structured_argv_secrets_are_masked_as_whole_words() {
        let c = tool_call(
            "shell",
            &json!({"command": ["login", "--password", "two secret words", "--user", "bob"]}),
        );
        assert!(!c.summary.contains("secret words"), "{}", c.summary);
        assert!(!c.summary.contains("two"), "{}", c.summary);
        assert!(c.summary.starts_with("login --password"));
    }

    #[test]
    fn stdin_nested_mcp_bodies_and_hostile_names_stay_out_of_summaries() {
        let c = tool_call(
            "write_stdin",
            &json!({"session_id": 5, "chars": "SECRET_BODY\n"}),
        );
        assert!(!c.summary.contains("SECRET_BODY"));
        let c = tool_call(
            "call_mcp_tool",
            &json!({"ServerName": "srv", "ToolName": "do", "Arguments": {"Body": "SECRET_BODY", "Content": "SECRET_BODY", "nested": {"x": "SECRET_BODY"}, "id": 3}}),
        );
        assert_eq!((c.name.as_str(), c.summary.as_str()), ("srv.do", "id=3"));
        let c = tool_call(
            "call_mcp_tool",
            &json!({"ServerName": "x\u{1b}[31m evil/Users/me", "ToolName": "do", "Arguments": {"id": 3}}),
        );
        assert_eq!(c.name, "call_mcp_tool");
        assert!(!c.summary.contains("SECRET"));
    }
}
