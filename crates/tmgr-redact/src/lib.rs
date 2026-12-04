use regex::Regex;
use std::sync::OnceLock;

const SECRET_PART_EXACT: [&str; 11] = [
    "KEY",
    "KEYS",
    "PASS",
    "PGPASS",
    "DBPASS",
    "PWD",
    "AUTH",
    "CRED",
    "CREDS",
    "PASSPHRASE",
    "PASSCODE",
];
const SECRET_PART_CONTAINS: [&str; 12] = [
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "CREDENTIAL",
    "BEARER",
    "APIKEY",
    "ACCESSKEY",
    "PRIVATEKEY",
    "AUTHKEY",
    "SIGNINGKEY",
    "AUTHORIZATION",
];
const SECRET_CONTEXT_WORDS: [&str; 14] = [
    "key", "keys", "apikey", "secret", "secrets", "token", "tokens", "password", "passwd", "pass",
    "auth", "cred", "creds", "bearer",
];
const NIX_STORE: &str = "/nix/store/";
const NIX_HASH_LEN: usize = 32;
const MIN_ENTROPY_RUN: usize = 32;
const MIN_ENTROPY_BITS: f64 = 3.5;

struct Patterns {
    assign: Regex,
    fish_set: Regex,
    env_set: Regex,
    ps_env: Regex,
    read_here: Regex,
    flag: Regex,
    key_value: Regex,
    stdin_pw: Regex,
    header: Regex,
    aws: Regex,
    url: Regex,
    token: Regex,
    run: Regex,
    curl_user: Regex,
    password_flag: Regex,
    query: Regex,
    aws_config: Regex,
    vendor_key: Regex,
    openssl_pass: Regex,
    htpasswd: Regex,
    sudo_stdin: Regex,
    url_user: Regex,
    webhook: Regex,
    private_key: Regex,
    bare_secret: Regex,
    secret_command: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let re = |s: &str| Regex::new(s).expect("static pattern");
        Patterns {
            assign: re(r#"(?m)(?:^|[\s;&|(='",:])([A-Za-z_][A-Za-z0-9_]*)=\S"#),
            fish_set: re(r"(?m)(?:^|[\s;&|(])set\s+(?:-[A-Za-z]+\s+)*([A-Za-z_][A-Za-z0-9_]*)\s+\S"),
            env_set: re(
                r"(?i)\b(?:launchctl\s+setenv|setenv|setx)\s+(?:/[A-Za-z]\s+)?([A-Za-z_][A-Za-z0-9_]*)\s+\S",
            ),
            ps_env: re(
                r#"(?i)\$env:([A-Za-z_][A-Za-z0-9_]*)\s*=\s*\S|SetEnvironmentVariable\(\s*\\?["']([A-Za-z_][A-Za-z0-9_]*)\\?["']\s*,"#,
            ),
            read_here: re(r"(?m)\bread\s+(?:-[A-Za-z]+\s+)*([A-Za-z_][A-Za-z0-9_]*)\s*<<<?\s*\S"),
            flag: re(r"(?:^|\s)--([A-Za-z0-9][A-Za-z0-9_.-]*)(?:=\S|\s+[^\s-])"),
            key_value: re(
                r#"(?:^|[\s{,;'"(\\])([A-Za-z][A-Za-z0-9_-]*)\\?["']?\s*:\s*\\?["']?[^\s"'/\\,}]"#,
            ),
            stdin_pw: re(
                r"(?i)--password-stdin\b|--with-token\b|--stdin-password\b|\bpasswd\b[^\n|;&]*--stdin\b|\bchpasswd\b",
            ),
            header: re(
                r"(?i)authorization:|\bbearer\s+\S|\bx-[a-z-]*(?:api-?key|token|secret|auth)[a-z-]*\s*:|\b(?:set-)?cookie\s*:",
            ),
            aws: re(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
            url: re(r"[A-Za-z][A-Za-z0-9+.-]*://[^\s/:@]*:[^\s/@]+@"),
            token: re(
                r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9_-]{16,}|xox[bapsr]-[A-Za-z0-9-]{10,}|xapp-[A-Za-z0-9-]{10,}|glpat-[A-Za-z0-9_-]{16,})",
            ),
            run: re(&format!(r"[A-Za-z0-9]{{{MIN_ENTROPY_RUN},}}")),
            curl_user: re(r"(?i)\bcurl\b[^\n|;&]*\s(?:-[A-Za-z]*u|--user)(?:=|\s*)[^\s:]+:\S"),
            password_flag: re(
                r"(?i)\bmysql\w*\b[^\n|;&]*\s-p\S|\bsshpass\b[^\n|;&]*\s-p\s*\S|\b(?:docker|podman|nerdctl)\s+login\b[^\n|;&]*\s-p(?:=|\s+)\S|\bredis-cli\b[^\n|;&]*\s-a\s*\S|\baz\s+login\b[^\n|;&]*\s-p(?:=|\s*)\S|\b7za?\b[^\n|;&]*\s-p\S|\bvault\s+login\s+(?:-\S+\s+)*[^-\s=][^\s=]*(?:\s|$)|\b(?:smbclient|rpcclient|smbmap)\b[^\n|;&]*\s-U\s*[^\s%]+%\S|\b(?:un)?zip\b[^\n|;&]*\s-P\s*\S",
            ),
            query: re(
                r"(?i)[?&](?:token|access_token|id_token|refresh_token|api[_-]?key|secret|client_secret|password|passwd)=[^&\s#]",
            ),
            aws_config: re(r"(?i)\baws_(?:secret_access_key|session_token)\s+\S"),
            vendor_key: re(
                r"\b(?:(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{8,}|whsec_[A-Za-z0-9]{16,}|AIza[0-9A-Za-z_-]{35}|npm_[A-Za-z0-9]{30,}|eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})",
            ),
            openssl_pass: re(r"(?i)\s-pass(?:in|out)?(?:=|\s+)pass:\S"),
            htpasswd: re(r"\bhtpasswd\b[^\n|;&]*\s-[A-Za-z]*b[A-Za-z]*\s+\S+\s+\S"),
            sudo_stdin: re(r"\bsudo\b[^\n|;&]*\s(?:-[A-Za-z]*S[A-Za-z]*|--stdin)(?:\s|$)"),
            url_user: re(r"[A-Za-z][A-Za-z0-9+.-]*://([^\s/:@]{16,})@"),
            webhook: re(
                r"(?i)hooks\.slack\.com/(?:services|workflows|triggers)/\S|discord(?:app)?\.com/api/(?:v\d+/)?webhooks/\d+/\S",
            ),
            private_key: re(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY"),
            bare_secret: re(r"(?:^|[^A-Za-z0-9/+_.-])([A-Za-z0-9/+]{40})(?:$|[^A-Za-z0-9/+_.-])"),
            secret_command: re(
                r"\b(?:gh|glab)\b[^\n|;&]*\b(?:secret|variable)\s+set\b|\b(?:fly|flyctl)\b[^\n|;&]*\bsecrets\s+(?:set|import)\b|\bkubectl\b[^\n|;&]*\bcreate\s+secret\b|\bvault\s+kv\s+(?:put|patch)\b|\bsecurity\s+add-(?:generic|internet)-password\b|\baws\s+ssm\s+put-parameter\b[^\n|;&]*--value\b|\bdocker\s+secret\s+create\b",
            ),
        }
    })
}

fn secret_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper != "SSH_AUTH_SOCK"
        && upper.split('_').any(|part| {
            SECRET_PART_EXACT.contains(&part)
                || SECRET_PART_CONTAINS.iter().any(|w| part.contains(w))
        })
}

const NAME_WORDS: [&str; 17] = [
    "password",
    "passwd",
    "passphrase",
    "pass",
    "pwd",
    "token",
    "tokens",
    "secret",
    "secrets",
    "auth",
    "authorization",
    "apikey",
    "accesskey",
    "privatekey",
    "credential",
    "credentials",
    "bearer",
];
const KEY_PREFIXES: [&str; 6] = ["api", "access", "private", "secret", "signing", "auth"];

fn secret_label(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let parts: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect();
    parts.iter().any(|p| NAME_WORDS.contains(p))
        || parts
            .windows(2)
            .any(|w| w[1] == "key" && KEY_PREFIXES.contains(&w[0]))
}

fn secret_context(cmd: &str) -> bool {
    cmd.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
        SECRET_CONTEXT_WORDS
            .iter()
            .any(|s| w.eq_ignore_ascii_case(s))
    })
}

fn nix_store_hash(cmd: &str, start: usize, run: &str) -> bool {
    run.len() == NIX_HASH_LEN
        && cmd[..start].ends_with(NIX_STORE)
        && cmd[start + run.len()..].starts_with('-')
}

fn entropy(s: &str) -> f64 {
    let mut counts = [0usize; 256];
    for b in s.bytes() {
        counts[b as usize] += 1;
    }
    let n = s.len() as f64;
    counts
        .iter()
        .filter(|c| **c > 0)
        .map(|c| {
            let p = *c as f64 / n;
            -p * p.log2()
        })
        .sum()
}

fn high_entropy_run(run: &str, secret_context: bool) -> bool {
    let hex = run.bytes().all(|b| b.is_ascii_hexdigit());
    if hex && matches!(run.len(), 40 | 64) && !secret_context {
        return false;
    }
    run.bytes().any(|b| b.is_ascii_digit())
        && run.bytes().any(|b| b.is_ascii_alphabetic())
        && entropy(run) >= MIN_ENTROPY_BITS
}

fn token_like(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_digit())
        && s.bytes().any(|b| b.is_ascii_alphabetic())
        && entropy(s) >= MIN_ENTROPY_BITS
}

fn bare_aws_secret(s: &str) -> bool {
    !s.starts_with('/')
        && s.bytes().any(|b| b.is_ascii_digit())
        && s.bytes().any(|b| b.is_ascii_uppercase())
        && s.bytes().any(|b| b.is_ascii_lowercase())
        && entropy(s) >= 4.0
}

pub fn looks_secret(cmd: &str) -> bool {
    let p = patterns();
    p.assign
        .captures_iter(cmd)
        .chain(p.fish_set.captures_iter(cmd))
        .any(|c| secret_name(&c[1]))
        || p.env_set.captures_iter(cmd).any(|c| secret_name(&c[1]))
        || p.read_here.captures_iter(cmd).any(|c| secret_name(&c[1]))
        || p.ps_env.captures_iter(cmd).any(|c| {
            c.get(1)
                .or(c.get(2))
                .is_some_and(|m| secret_name(m.as_str()))
        })
        || p.flag.captures_iter(cmd).any(|c| secret_label(&c[1]))
        || p.key_value.captures_iter(cmd).any(|c| secret_label(&c[1]))
        || p.stdin_pw.is_match(cmd)
        || p.webhook.is_match(cmd)
        || p.header.is_match(cmd)
        || p.aws.is_match(cmd)
        || p.url.is_match(cmd)
        || p.token.is_match(cmd)
        || p.curl_user.is_match(cmd)
        || p.password_flag.is_match(cmd)
        || p.query.is_match(cmd)
        || p.aws_config.is_match(cmd)
        || p.vendor_key.is_match(cmd)
        || p.openssl_pass.is_match(cmd)
        || p.htpasswd.is_match(cmd)
        || p.sudo_stdin.is_match(cmd)
        || p.private_key.is_match(cmd)
        || p.secret_command.is_match(cmd)
        || p.url_user.captures_iter(cmd).any(|c| token_like(&c[1]))
        || p.bare_secret
            .captures_iter(cmd)
            .any(|c| bare_aws_secret(&c[1]))
        || p.run.find_iter(cmd).any(|m| {
            !nix_store_hash(cmd, m.start(), m.as_str())
                && high_entropy_run(m.as_str(), secret_context(cmd))
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused;

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("context refused")
    }
}

impl std::error::Error for Refused {}

const MAX_LINE: usize = 1024;
const MAX_RECENT: usize = 5;
const MAX_RECENT_LEN: usize = 300;
const MAX_CWD: usize = 200;
const MAX_REPLY_CHARS: usize = 256;

fn invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
        | '\u{115f}' | '\u{1160}' | '\u{ffa0}' | '\u{e0000}'..='\u{e007f}')
}

pub fn safe_line(s: &str) -> bool {
    let n = s.chars().count();
    (1..=MAX_REPLY_CHARS).contains(&n) && !s.chars().any(|c| c.is_control() || invisible(c))
}

fn email_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}")
            .expect("static pattern")
    })
}

fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn replace_word(s: &str, word: &str, with: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut from = 0;
    while let Some(i) = s[from..].find(word) {
        let start = from + i;
        let end = start + word.len();
        let glued = (start > 0 && word_byte(bytes[start - 1]))
            || bytes.get(end).is_some_and(|b| word_byte(*b));
        if !glued {
            out.push_str(&s[last..start]);
            out.push_str(with);
            last = end;
        }
        from = end;
    }
    out.push_str(&s[last..]);
    out
}

fn path_byte(b: u8) -> bool {
    word_byte(b) || matches!(b, b'-' | b'.')
}

fn replace_path(s: &str, path: &str, with: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut from = 0;
    while let Some(i) = s[from..].find(path) {
        let start = from + i;
        let end = start + path.len();
        let glued = (start > 0 && (path_byte(bytes[start - 1]) || bytes[start - 1] == b'/'))
            || bytes.get(end).is_some_and(|b| path_byte(*b));
        if !glued {
            out.push_str(&s[last..start]);
            out.push_str(with);
            last = end;
        }
        from = end;
    }
    out.push_str(&s[last..]);
    out
}

fn normalise(s: &str, home: Option<&str>) -> String {
    let home = home
        .map(|h| h.trim_end_matches('/'))
        .filter(|h| h.len() > 1);
    let mut out = match home {
        Some(h) => replace_path(s, h, "~"),
        None => s.to_owned(),
    };
    out = email_re().replace_all(&out, "<email>").into_owned();
    if let Some(user) = home
        .and_then(|h| h.rsplit('/').next())
        .filter(|u| u.len() >= 2)
    {
        out = replace_word(&out, user, "<user>");
    }
    out
}

fn export_assign_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?m)(?:^|[\s;&|(])export\s+(?:-[A-Za-z]+\s+)*[A-Za-z_][A-Za-z0-9_]*=\S")
            .expect("static pattern")
    })
}

fn withheld(s: &str) -> bool {
    looks_secret(s) || export_assign_re().is_match(s)
}

fn clean(s: &str, max: usize) -> bool {
    s.len() <= max && !s.chars().any(|c| c.is_control() || invisible(c)) && !withheld(s)
}

pub fn prepare_context(
    line: &str,
    cwd: Option<&str>,
    recent: &[String],
    last_exit: Option<i32>,
    home: Option<&str>,
) -> Result<String, Refused> {
    if line.len() > MAX_LINE
        || line.starts_with(char::is_whitespace)
        || line.chars().any(|c| c.is_control() || invisible(c))
        || withheld(line)
    {
        return Err(Refused);
    }
    let kept: Vec<&String> = recent
        .iter()
        .filter(|r| {
            !r.trim().is_empty() && !r.starts_with(char::is_whitespace) && clean(r, MAX_RECENT_LEN)
        })
        .collect();
    let kept = &kept[kept.len().saturating_sub(MAX_RECENT)..];
    let mut prompt = String::new();
    if let Some(cwd) = cwd.filter(|c| !c.is_empty() && clean(c, MAX_CWD)) {
        prompt.push_str(&format!("cwd: {}\n", normalise(cwd, home)));
    }
    if let Some(code) = last_exit {
        prompt.push_str(&format!("last exit code: {code}\n"));
    }
    if !kept.is_empty() {
        prompt.push_str("recent commands, oldest first:\n");
        for r in kept {
            prompt.push_str(&format!("- {}\n", normalise(r, home)));
        }
    }
    prompt.push_str(&format!("current input: {}", normalise(line, home)));
    if withheld(&prompt) {
        return Err(Refused);
    }
    Ok(prompt)
}

pub fn parse_reply(raw: &str) -> Option<String> {
    let mut text = raw.to_owned();
    while let Some(start) = text.find("<think>") {
        let end = text[start..].find("</think>")? + start + "</think>".len();
        text.replace_range(start..end, "");
    }
    let first = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("```"))
        .find(|l| !l.is_empty())?;
    let cmd = first.strip_prefix("$ ").unwrap_or(first).trim();
    if !safe_line(cmd)
        || looks_secret(cmd)
        || cmd.contains('`')
        || cmd.contains("$(")
        || cmd.contains('!')
    {
        return None;
    }
    Some(collapse_spaces(cmd))
}

fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for c in s.chars() {
        if c == ' ' && prev_space {
            continue;
        }
        prev_space = c == ' ';
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Vectors {
        secret: Vec<String>,
        safe: Vec<String>,
    }

    fn vectors() -> Vectors {
        serde_json::from_str(
            &include_str!("../tests/fixtures/redact_vectors.json")
                .replace("{xox}", "xox")
                .replace("{live}", "live")
                .replace("{aiza}", "AIza")
                .replace("{begin}", "-----BEGIN")
                .replace("{jwt}", "eyJ")
                .replace("{hooks}", "hooks.slack.com")
                .replace("{discord}", "discord.com/api/webhooks")
                .replace("{xapp}", "xapp")
                .replace("{uuid}", "3f2b9c1e-7a4d-4e8b-9c6a-1d5e8f0a2b34"),
        )
        .unwrap()
    }

    #[test]
    fn every_secret_vector_is_caught() {
        let missed: Vec<_> = vectors()
            .secret
            .into_iter()
            .filter(|c| !looks_secret(c))
            .collect();
        assert!(missed.is_empty(), "missed: {missed:?}");
    }

    #[test]
    fn every_safe_vector_survives() {
        let flagged: Vec<_> = vectors()
            .safe
            .into_iter()
            .filter(|c| looks_secret(c))
            .collect();
        assert!(flagged.is_empty(), "flagged: {flagged:?}");
    }

    #[test]
    fn export_path_and_editor_survive() {
        assert!(!looks_secret("export PATH=/usr/bin:$PATH"));
        assert!(!looks_secret("export EDITOR=vim"));
        assert!(looks_secret("export NPM_TOKEN=abc"));
    }

    #[test]
    fn author_names_are_not_credentials() {
        assert!(!looks_secret("GIT_AUTHOR_EMAIL=a@example.com git commit"));
        assert!(looks_secret("GIT_AUTHOR_TOKEN=abc git commit"));
    }

    const HOME: Option<&str> = Some("/Users/alice");

    fn prep(line: &str, recent: &[&str]) -> Result<String, Refused> {
        let recent: Vec<String> = recent.iter().map(|s| s.to_string()).collect();
        prepare_context(line, Some("/Users/alice/work/app"), &recent, Some(1), HOME)
    }

    #[test]
    fn secret_line_is_refused() {
        for line in [
            "export GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "echo AKIAIOSFODNN7EXAMPLE",
            "export X=secret",
            "export DB_PASSWORD=hunter2",
            "git clone https://user:hunter2@example.com/r.git",
            "API_KEY=abc123",
        ] {
            assert_eq!(prep(line, &[]), Err(Refused), "{line}");
        }
    }

    #[test]
    fn secret_recent_commands_are_dropped_not_masked() {
        let out = prep(
            "git st",
            &[
                "export GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
                "ls -la",
                "echo AKIAIOSFODNN7EXAMPLE",
                "curl https://user:hunter2@example.com/",
                "DB_PASSWORD=hunter2",
                "export X=secret",
            ],
        )
        .unwrap();
        assert_eq!(
            out,
            "cwd: ~/work/app\nlast exit code: 1\nrecent commands, oldest first:\n- ls -la\ncurrent input: git st"
        );
    }

    #[test]
    fn home_user_and_email_are_normalised() {
        let out = prep(
            "scp /Users/alice/a.txt bob@example.com:/tmp",
            &[
                "cd /Users/alice/src",
                "git config user.email alice@example.com",
                "su alice",
            ],
        )
        .unwrap();
        assert!(!out.contains("alice"), "{out}");
        assert!(out.contains("cwd: ~/work/app\n"));
        assert!(out.contains("- cd ~/src\n"));
        assert!(out.contains("- su <user>\n"));
        assert!(out.contains("current input: scp ~/a.txt <email>:/tmp"));
    }

    #[test]
    fn username_inside_other_words_is_kept() {
        assert_eq!(
            replace_word("malice alice alice2 _alice", "alice", "<user>"),
            "malice <user> alice2 _alice"
        );
        assert_eq!(
            replace_word("alicealice alice", "alice", "<user>"),
            "alicealice <user>"
        );
    }

    #[test]
    fn leading_space_commands_are_not_sent() {
        let out = prep("git st", &[" ls secret-dir", "\tpwd", "ls -la"]).unwrap();
        assert!(
            !out.contains("secret-dir") && !out.contains("pwd") && out.contains("- ls -la\n"),
            "{out}"
        );
        assert_eq!(prep(" ls", &[]), Err(Refused));
        assert!(prep("", &[]).is_ok());
    }

    #[test]
    fn home_is_replaced_only_at_a_path_boundary() {
        let recent = vec![
            "cd /Users/alice/x".to_owned(),
            "ls /Users/alice".to_owned(),
            "cp /Users/alicia/f /Users/alice.bak /mnt/Users/alice/z".to_owned(),
        ];
        let out =
            prepare_context("ls /Users/alice/", None, &recent, None, Some("/Users/al")).unwrap();
        assert!(out.contains("- cd /Users/alice/x\n"), "{out}");
        assert!(
            out.contains("- cp /Users/alicia/f /Users/alice.bak /mnt/Users/alice/z\n"),
            "{out}"
        );
        let out = prepare_context(
            "ls /Users/al/src /Users/al",
            Some("/Users/al/w"),
            &[],
            None,
            Some("/Users/al"),
        )
        .unwrap();
        assert!(
            out.contains("cwd: ~/w\n") && out.contains("current input: ls ~/src ~"),
            "{out}"
        );
    }

    #[test]
    fn caps_are_enforced() {
        assert_eq!(prep(&"a".repeat(1025), &[]), Err(Refused));
        assert!(prep(&"a".repeat(1024), &[]).is_ok());
        assert_eq!(prep("ls\nrm -rf x", &[]), Err(Refused));
        assert_eq!(prep("ls\u{1b}[31m", &[]), Err(Refused));
        assert_eq!(prep("ls\u{202e}", &[]), Err(Refused));

        let recent: Vec<String> = (0..9).map(|i| format!("cmd{i}")).collect();
        let out = prepare_context("x", None, &recent, None, None).unwrap();
        assert!(!out.contains("cmd3") && out.contains("cmd4") && out.contains("cmd8"));
        assert_eq!(
            out.matches("\n- ").count() + out.starts_with("- ") as usize,
            5
        );

        let long = "b".repeat(301);
        let out = prepare_context(
            "x",
            None,
            &[long.clone(), "ok".to_owned(), "multi\nline".to_owned()],
            None,
            None,
        )
        .unwrap();
        assert!(!out.contains(&long) && out.contains("- ok") && !out.contains("multi"));

        let out = prepare_context("x", Some(&"/d".repeat(101)), &[], None, None).unwrap();
        assert!(!out.contains("cwd"));
    }

    #[test]
    fn prompt_never_contains_the_secret_literal() {
        let secrets = [
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "sk_{live}_51HxYzAbCdEfGhIjKlMnOpQr",
            "hunter2",
        ];
        for sec in secrets {
            let sec = sec.replace("{live}", "live");
            let sec = sec.as_str();
            let carriers = [
                format!("export X={sec}"),
                format!("echo {sec}"),
                format!("DB_PASSWORD={sec}"),
                format!("curl https://u:{sec}@example.com"),
            ];
            for c in carriers
                .iter()
                .filter(|c| sec != "hunter2" || !c.starts_with("echo"))
            {
                if let Ok(out) = prep("ls", &[c, "pwd"]) {
                    assert!(!out.contains(sec), "{c}: {out}");
                }
                if sec != "hunter2" && !sec.contains('/') {
                    let cwd = format!("/tmp/{sec}");
                    let out = prepare_context("ls", Some(&cwd), &[], None, HOME).unwrap();
                    assert!(!out.contains(&cwd), "cwd {sec}: {out}");
                }
                assert_eq!(prep(c, &[]), Err(Refused), "{c}");
            }
        }
    }

    #[test]
    fn secret_in_cwd_is_dropped() {
        let out = prepare_context(
            "ls",
            Some("/tmp/ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
            &[],
            None,
            None,
        )
        .unwrap();
        assert_eq!(out, "current input: ls");
    }

    #[test]
    fn safe_line_rules() {
        assert!(safe_line("git status"));
        assert!(!safe_line(""));
        assert!(!safe_line(&"a".repeat(257)));
        assert!(safe_line(&"a".repeat(256)));
        assert!(!safe_line("a\nb"));
        assert!(!safe_line("a\tb"));
        assert!(!safe_line("a\u{200b}b"));
        assert!(!safe_line("a\u{202e}b"));
        assert!(!safe_line("a\u{7f}b"));
        assert!(!safe_line("a\u{feff}"));
        assert!(!safe_line("a\u{e0041}b"));
        assert!(!safe_line("a\u{e007f}"));
        for c in ['\u{115f}', '\u{1160}', '\u{ffa0}'] {
            assert!(!safe_line(&format!("a{c}b")), "{c:?}");
        }
    }

    #[test]
    fn parse_reply_extracts_one_command() {
        assert_eq!(parse_reply("git status").as_deref(), Some("git status"));
        assert_eq!(parse_reply("  $ ls -la  \n").as_deref(), Some("ls -la"));
        assert_eq!(
            parse_reply("```bash\nls -la\n```").as_deref(),
            Some("ls -la")
        );
        assert_eq!(
            parse_reply("<think>hmm\nmaybe</think>\n\ngit log").as_deref(),
            Some("git log")
        );
        assert_eq!(parse_reply("ls\nrm -rf /").as_deref(), Some("ls"));
        assert_eq!(parse_reply("<think>never closed ls"), None);
        assert_eq!(parse_reply(""), None);
        assert_eq!(parse_reply("```\n```"), None);
    }

    #[test]
    fn parse_reply_collapses_inner_space_runs() {
        assert_eq!(
            parse_reply("ls   -la     /tmp").as_deref(),
            Some("ls -la /tmp")
        );
        assert_eq!(parse_reply("echo a  \u{e0041}"), None);
        assert_eq!(parse_reply("echo\ta"), None);
    }

    #[test]
    fn parse_reply_rejects_unsafe_output() {
        assert_eq!(parse_reply("echo `whoami`"), None);
        assert_eq!(parse_reply("echo $(whoami)"), None);
        assert_eq!(parse_reply("sudo !!"), None);
        assert_eq!(parse_reply("export API_KEY=abc123"), None);
        assert_eq!(parse_reply("echo AKIAIOSFODNN7EXAMPLE"), None);
        assert_eq!(parse_reply("ls\u{200b}"), None);
        assert_eq!(parse_reply(&"a".repeat(300)), None);
    }
}
