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
    flag: Regex,
    header: Regex,
    aws: Regex,
    url: Regex,
    token: Regex,
    run: Regex,
    curl_user: Regex,
    password_flag: Regex,
    query: Regex,
    aws_config: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let re = |s: &str| Regex::new(s).expect("static pattern");
        Patterns {
            assign: re(r"(?m)(?:^|[\s;&|(])([A-Za-z_][A-Za-z0-9_]*)=\S"),
            fish_set: re(r"(?m)(?:^|[\s;&|(])set\s+(?:-[A-Za-z]+\s+)*([A-Za-z_][A-Za-z0-9_]*)\s+\S"),
            flag: re(
                r"(?i)(?:^|\s)--(?:password|passwd|token|secret|api-?key|access-?key|private-?key)(?:=|\s+)\S",
            ),
            header: re(
                r"(?i)authorization:|\bbearer\s+\S|\bx-[a-z-]*(?:api-?key|token|secret|auth)[a-z-]*\s*:|\b(?:set-)?cookie\s*:",
            ),
            aws: re(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
            url: re(r"[A-Za-z][A-Za-z0-9+.-]*://[^\s/:@]+:[^\s/@]+@"),
            token: re(
                r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9_-]{16,}|xox[bapsr]-[A-Za-z0-9-]{10,}|glpat-[A-Za-z0-9_-]{16,})",
            ),
            run: re(&format!(r"[A-Za-z0-9]{{{MIN_ENTROPY_RUN},}}")),
            curl_user: re(r"(?i)\bcurl\b[^\n|;&]*\s(?:-[A-Za-z]*u|--user)(?:=|\s*)[^\s:]+:\S"),
            password_flag: re(
                r"(?i)\bmysql\w*\b[^\n|;&]*\s-p\S|\bsshpass\b[^\n|;&]*\s-p\s*\S|\b(?:docker|podman|nerdctl)\s+login\b[^\n|;&]*\s-p(?:=|\s+)\S",
            ),
            query: re(
                r"(?i)[?&](?:token|access_token|id_token|refresh_token|api[_-]?key|secret|client_secret|password|passwd)=[^&\s#]",
            ),
            aws_config: re(r"(?i)\baws_(?:secret_access_key|session_token)\s+\S"),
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

pub fn looks_secret(cmd: &str) -> bool {
    let p = patterns();
    p.assign
        .captures_iter(cmd)
        .chain(p.fish_set.captures_iter(cmd))
        .any(|c| secret_name(&c[1]))
        || p.flag.is_match(cmd)
        || p.header.is_match(cmd)
        || p.aws.is_match(cmd)
        || p.url.is_match(cmd)
        || p.token.is_match(cmd)
        || p.curl_user.is_match(cmd)
        || p.password_flag.is_match(cmd)
        || p.query.is_match(cmd)
        || p.aws_config.is_match(cmd)
        || p.run.find_iter(cmd).any(|m| {
            !nix_store_hash(cmd, m.start(), m.as_str())
                && high_entropy_run(m.as_str(), secret_context(cmd))
        })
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
            &include_str!("../tests/fixtures/redact_vectors.json").replace("{xox}", "xox"),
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
}
