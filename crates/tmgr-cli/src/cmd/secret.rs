use crate::out::Output;
use clap::{Args, Subcommand};
use serde_json::json;
use std::fs::OpenOptions;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tmgr_core::error::{Error, Result};
use tmgr_onetime::{
    read_once, save_file_with_ttl, save_text_with_ttl, OpenedSecret, DEFAULT_TTL_SECONDS, HOST,
    MAX_TEXT, MAX_TTL_SECONDS, MIN_TTL_SECONDS,
};
use zeroize::Zeroizing;

const MAX_NOTE_LEN: usize = 120;
const FRAGMENT_LEN: usize = 42;

#[derive(Subcommand)]
pub enum SecretCommand {
    /// Encrypt a secret from stdin or a file and print its one-time reference
    Send(SendArgs),
    /// Read a one-time secret reference once to stdout or a 0600 file
    Read(ReadArgs),
}

#[derive(Args, Debug)]
pub struct SendArgs {
    /// File to encrypt and upload
    #[arg(long, value_name = "PATH", conflicts_with = "stdin")]
    pub file: Option<PathBuf>,
    /// Read UTF-8 secret text from stdin (default when stdin is piped)
    #[arg(long, conflicts_with = "file")]
    pub stdin: bool,
    /// Optional non-secret label included alongside the one-time reference
    #[arg(long, value_name = "LABEL")]
    pub note: Option<String>,
    /// Time to live in seconds (60..=604800)
    #[arg(long, value_name = "SECS", default_value_t = DEFAULT_TTL_SECONDS)]
    pub ttl: u32,
}

#[derive(Args, Debug)]
pub struct ReadArgs {
    /// One-time secret URL or reference string (omit or pass `-` to read from piped stdin)
    #[arg(value_name = "REF")]
    pub reference: Option<String>,
    /// Save the secret to a new file (0600 on Unix) instead of writing to stdout
    #[arg(long, value_name = "PATH")]
    pub out: Option<PathBuf>,
}

pub fn run(command: &SecretCommand, json_mode: bool) -> Result<Output> {
    match command {
        SecretCommand::Send(args) => send(args),
        SecretCommand::Read(args) => read(args, json_mode),
    }
}

fn sanitize_note(note: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = note else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_NOTE_LEN {
        return Err(Error::usage(format!(
            "--note must be at most {MAX_NOTE_LEN} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(Error::usage("--note must not contain control characters"));
    }
    Ok(Some(trimmed.to_owned()))
}

fn validate_ttl(ttl: u32) -> Result<u32> {
    if !(MIN_TTL_SECONDS..=MAX_TTL_SECONDS).contains(&ttl) {
        return Err(Error::usage(format!(
            "--ttl must be between {MIN_TTL_SECONDS} and {MAX_TTL_SECONDS} seconds"
        )));
    }
    Ok(ttl)
}

fn format_send_output(
    url: &str,
    kind: &str,
    note: Option<&str>,
    ttl: u32,
    expires_at_ms: u64,
) -> Output {
    let human = match note {
        Some(label) => format!("[One-time secret: {label}] {url}"),
        None => url.to_owned(),
    };
    let mut data = json!({
        "url": url,
        "kind": kind,
        "ttl_seconds": ttl,
        "expires_at_ms": expires_at_ms,
    });
    if let Some(label) = note {
        data["note"] = json!(label);
    }
    Output::new(data, human)
}

fn ensure_non_interactive_stdin(has_file: bool, stdin_is_terminal: bool) -> Result<()> {
    if !has_file && stdin_is_terminal {
        return Err(Error::usage(
            "stdin is an interactive terminal; pipe the secret on stdin or pass --file PATH",
        ));
    }
    Ok(())
}

fn send(args: &SendArgs) -> Result<Output> {
    let ttl = validate_ttl(args.ttl)?;
    let note = sanitize_note(args.note.as_deref())?;
    ensure_non_interactive_stdin(args.file.is_some(), io::stdin().is_terminal())?;
    let expires_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::internal("clock unavailable"))?
        .checked_add(Duration::from_secs(u64::from(ttl)))
        .ok_or_else(|| Error::internal("clock unavailable"))?
        .as_millis() as u64;

    let (link, kind) = if let Some(path) = &args.file {
        (
            save_file_with_ttl(path, ttl).map_err(|e| Error::internal(e.to_string()))?,
            "file",
        )
    } else {
        let mut input = Zeroizing::new(Vec::new());
        io::stdin()
            .take((MAX_TEXT + 1) as u64)
            .read_to_end(&mut input)
            .map_err(|_| Error::internal("could not read secret from stdin"))?;
        if input.is_empty() {
            return Err(Error::usage("secret input on stdin is empty"));
        }
        if input.len() > MAX_TEXT {
            return Err(Error::usage(format!(
                "secret text exceeds maximum size of {MAX_TEXT} bytes"
            )));
        }
        (
            save_text_with_ttl(&input, ttl).map_err(|e| Error::internal(e.to_string()))?,
            "text",
        )
    };
    Ok(format_send_output(
        link.expose(),
        kind,
        note.as_deref(),
        ttl,
        expires_at_ms,
    ))
}

fn valid_fragment_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')
}

fn extract_secret_url(reference: &str) -> Result<Zeroizing<String>> {
    let trimmed = reference.trim();
    if trimmed.is_empty() {
        return Err(Error::usage("secret reference is empty"));
    }
    let candidate = if trimmed.starts_with("https://") {
        trimmed
    } else if let Some(start) = trimmed.find(HOST) {
        let rest = &trimmed[start..];
        rest.split_whitespace().next().unwrap_or(rest)
    } else {
        return Err(Error::usage(format!(
            "secret reference must be a {HOST} one-time link"
        )));
    };
    let rest = candidate
        .strip_prefix(HOST)
        .ok_or_else(|| Error::usage(format!("secret reference must be on {HOST}")))?;
    let fragment = rest
        .strip_prefix("/v/#")
        .or_else(|| rest.strip_prefix("/f/#"))
        .ok_or_else(|| Error::usage("invalid one-time secret link"))?;
    if fragment.len() != FRAGMENT_LEN || !fragment.bytes().all(valid_fragment_byte) {
        return Err(Error::usage("invalid one-time secret link"));
    }
    Ok(Zeroizing::new(candidate.to_owned()))
}

fn create_secret_file(path: &Path) -> Result<std::fs::File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
        .map_err(|e| Error::internal(format!("could not create {}: {e}", path.display())))
}

fn finish_secret_file(mut file: std::fs::File, path: &Path, bytes: &[u8]) -> Result<()> {
    if file.write_all(bytes).is_err() || file.sync_all().is_err() {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(Error::internal("could not write secret to output file"));
    }
    Ok(())
}

fn resolve_read_reference(reference: Option<&str>) -> Result<Zeroizing<String>> {
    match reference {
        Some(raw) if raw != "-" => extract_secret_url(raw),
        _ => {
            if io::stdin().is_terminal() {
                return Err(Error::usage(
                    "pass a one-time secret reference or pipe it on stdin",
                ));
            }
            let mut buf = Zeroizing::new(String::new());
            io::stdin()
                .take(4096)
                .read_to_string(&mut buf)
                .map_err(|_| Error::internal("could not read secret reference from stdin"))?;
            extract_secret_url(&buf)
        }
    }
}

fn sanitize_for_terminal(text: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(text.len()));
    for ch in text.chars() {
        if ch.is_control() && !matches!(ch, '\n' | '\r' | '\t') {
            use std::fmt::Write as _;
            let _ = write!(&mut *out, "\\u{{{:04x}}}", ch as u32);
        } else {
            out.push(ch);
        }
    }
    out
}

fn read(args: &ReadArgs, json_mode: bool) -> Result<Output> {
    let url = resolve_read_reference(args.reference.as_deref())?;
    let is_file = url.contains("/f/#");
    if json_mode && args.out.is_none() {
        return Err(Error::usage(
            "pass --out PATH with --json so the secret is not serialized to JSON",
        ));
    }
    let stdout_is_tty = io::stdout().is_terminal();
    if is_file && args.out.is_none() && stdout_is_tty {
        return Err(Error::usage(
            "one-time file cannot be printed to a terminal; pass --out PATH",
        ));
    }
    // Reserve the 0600 destination file before consuming the one-time secret so an
    // existing or unwritable path cannot burn the single available view.
    let reserved = match &args.out {
        Some(path) => Some((create_secret_file(path)?, path.as_path())),
        None => None,
    };
    let opened = match read_once(&url) {
        Ok(opened) => opened,
        Err(e) => {
            if let Some((file, path)) = reserved {
                drop(file);
                let _ = std::fs::remove_file(path);
            }
            return Err(Error::internal(e.to_string()));
        }
    };
    match (reserved, opened) {
        (Some((file, path)), OpenedSecret::Text(text)) => {
            finish_secret_file(file, path, text.as_bytes())?;
            Ok(Output::new(
                json!({ "kind": "text", "saved_path": path }),
                format!("Saved one-time secret to {}", path.display()),
            ))
        }
        (Some((file, path)), OpenedSecret::File { name, bytes, .. }) => {
            finish_secret_file(file, path, &bytes)?;
            Ok(Output::new(
                json!({ "kind": "file", "name": name, "saved_path": path }),
                format!("Saved one-time file to {}", path.display()),
            ))
        }
        (None, OpenedSecret::Text(text)) => {
            let mut stdout = io::stdout().lock();
            if stdout_is_tty {
                let safe = sanitize_for_terminal(&text);
                stdout
                    .write_all(safe.as_bytes())
                    .and_then(|_| stdout.flush())
                    .map_err(|_| Error::internal("could not write secret to stdout"))?;
            } else {
                stdout
                    .write_all(text.as_bytes())
                    .and_then(|_| stdout.flush())
                    .map_err(|_| Error::internal("could not write secret to stdout"))?;
            }
            Ok(Output::new(json!({ "kind": "text" }), ""))
        }
        (None, OpenedSecret::File { bytes, .. }) => {
            let mut stdout = io::stdout().lock();
            stdout
                .write_all(&bytes)
                .and_then(|_| stdout.flush())
                .map_err(|_| Error::internal("could not write secret to stdout"))?;
            Ok(Output::new(json!({ "kind": "file" }), ""))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{Cli, Command};
    use clap::Parser;

    const SAMPLE_URL: &str =
        "https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV";
    const SAMPLE_FILE_URL: &str =
        "https://onetime.aow.space/f/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV";

    #[test]
    fn parses_secret_send_stdin_note_and_ttl() {
        let cli = Cli::try_parse_from([
            "tmgr",
            "secret",
            "send",
            "--stdin",
            "--note",
            "Stripe test key",
            "--ttl",
            "600",
        ])
        .expect("should parse secret send");
        let Some(Command::Secret {
            command: SecretCommand::Send(args),
        }) = cli.command
        else {
            panic!("expected secret send");
        };
        assert!(args.stdin);
        assert!(args.file.is_none());
        assert_eq!(args.note.as_deref(), Some("Stripe test key"));
        assert_eq!(args.ttl, 600);
    }

    #[test]
    fn parses_secret_send_file_and_rejects_positional_secret_arg() {
        let cli = Cli::try_parse_from(["tmgr", "secret", "send", "--file", "/tmp/demo.pem"])
            .expect("should parse --file");
        let Some(Command::Secret {
            command: SecretCommand::Send(args),
        }) = cli.command
        else {
            panic!("expected secret send");
        };
        assert_eq!(args.file.as_deref(), Some(Path::new("/tmp/demo.pem")));
        assert!(!args.stdin);

        assert!(
            Cli::try_parse_from(["tmgr", "secret", "send", "sk_live_never_in_argv"]).is_err(),
            "positional secret argument must be rejected"
        );
        assert!(
            Cli::try_parse_from(["tmgr", "secret", "send", "--stdin", "--file", "/tmp/a"]).is_err(),
            "--stdin and --file must conflict"
        );
    }

    #[test]
    fn parses_secret_read_with_and_without_out() {
        let cli = Cli::try_parse_from(["tmgr", "secret", "read", SAMPLE_URL])
            .expect("should parse secret read");
        let Some(Command::Secret {
            command: SecretCommand::Read(args),
        }) = cli.command
        else {
            panic!("expected secret read");
        };
        assert_eq!(args.reference.as_deref(), Some(SAMPLE_URL));
        assert!(args.out.is_none());

        let cli = Cli::try_parse_from(["tmgr", "secret", "read", "--out", "/tmp/secret.bin"])
            .expect("should parse secret read from stdin without REF");
        let Some(Command::Secret {
            command: SecretCommand::Read(args),
        }) = cli.command
        else {
            panic!("expected secret read");
        };
        assert!(args.reference.is_none());
        assert_eq!(args.out.as_deref(), Some(Path::new("/tmp/secret.bin")));

        let cli = Cli::try_parse_from([
            "tmgr",
            "secret",
            "read",
            SAMPLE_FILE_URL,
            "--out",
            "/tmp/secret.bin",
        ])
        .expect("should parse secret read --out");
        let Some(Command::Secret {
            command: SecretCommand::Read(args),
        }) = cli.command
        else {
            panic!("expected secret read");
        };
        assert_eq!(args.reference.as_deref(), Some(SAMPLE_FILE_URL));
        assert_eq!(args.out.as_deref(), Some(Path::new("/tmp/secret.bin")));
    }

    #[test]
    fn terminal_sanitization_escapes_escape_and_c1_sequences() {
        let injected = "ok\tline1\n\x1b]52;c;Zm9v\x07\u{009b}31mred";
        let safe = sanitize_for_terminal(injected);
        assert!(!safe.contains('\x1b'));
        assert!(!safe.contains('\x07'));
        assert!(!safe.contains('\u{009b}'));
        assert!(safe.contains("ok\tline1\n"));
        assert!(safe.contains("\\u{001b}"));
        assert!(safe.contains("\\u{009b}"));
    }

    #[test]
    fn extracts_and_pins_secret_url_only() {
        assert_eq!(extract_secret_url(SAMPLE_URL).unwrap().as_str(), SAMPLE_URL);
        assert_eq!(
            extract_secret_url(&format!("[One-time secret: Stripe key] {SAMPLE_URL}"))
                .unwrap()
                .as_str(),
            SAMPLE_URL
        );
        assert_eq!(
            extract_secret_url(SAMPLE_FILE_URL).unwrap().as_str(),
            SAMPLE_FILE_URL
        );
        for bad in [
            "",
            "https://evil.example/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV",
            "http://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV",
            "https://onetime.aow.space/v/?x=1#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV",
            "https://onetime.aow.space/v/#short",
        ] {
            assert!(
                extract_secret_url(bad).is_err(),
                "unexpectedly accepted {bad}"
            );
        }
    }

    #[test]
    fn send_output_never_contains_secret_material() {
        let out = format_send_output(SAMPLE_URL, "text", Some("Stripe test key"), 3600, 999);
        assert_eq!(
            out.human,
            format!("[One-time secret: Stripe test key] {SAMPLE_URL}")
        );
        assert_eq!(out.data["url"], SAMPLE_URL);
        assert_eq!(out.data["note"], "Stripe test key");
        assert!(!out.human.contains("sk_test_"));
        assert!(!out.data.to_string().contains("sk_test_"));

        let unlabeled = format_send_output(SAMPLE_URL, "text", None, 3600, 999);
        assert_eq!(unlabeled.human, SAMPLE_URL);
        assert!(unlabeled.data.get("note").is_none());
    }

    #[test]
    fn note_and_ttl_validation_rejects_unsafe_values() {
        assert_eq!(sanitize_note(Some("  ")).unwrap(), None);
        assert_eq!(
            sanitize_note(Some("  API key  ")).unwrap().as_deref(),
            Some("API key")
        );
        assert!(sanitize_note(Some("line1\nline2")).is_err());
        assert!(sanitize_note(Some(&"a".repeat(MAX_NOTE_LEN + 1))).is_err());
        assert!(validate_ttl(MIN_TTL_SECONDS - 1).is_err());
        assert!(validate_ttl(MAX_TTL_SECONDS + 1).is_err());
        assert_eq!(validate_ttl(3600).unwrap(), 3600);
    }

    #[test]
    fn rejects_interactive_terminal_stdin() {
        assert!(ensure_non_interactive_stdin(false, true).is_err());
        assert!(ensure_non_interactive_stdin(false, false).is_ok());
        assert!(ensure_non_interactive_stdin(true, true).is_ok());
    }

    #[test]
    fn create_and_finish_secret_file_enforces_private_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.txt");
        let file = create_secret_file(&path).unwrap();
        finish_secret_file(file, &path, b"top-secret-value").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"top-secret-value");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(
            create_secret_file(&path).is_err(),
            "must refuse to overwrite an existing file before consuming secret"
        );
    }
}
