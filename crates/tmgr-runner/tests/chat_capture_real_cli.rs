#![cfg(unix)]

use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tmgr_ipc::api::SessionInfo;
use tmgr_ipc::chat::AuthorKind;
use tmgr_runner::chat::tail::{capture_consenting, resolve_log};
use tmgr_runner::chat::Chat;

static SERIAL: Mutex<()> = Mutex::new(());

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join(name))
            .find(|f| f.is_file())
    })
}

struct Mock {
    child: Child,
    port: u16,
}

impl Mock {
    fn start() -> Option<Mock> {
        let py = which("python3")?;
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/e2e/mockllm.py");
        let mut child = Command::new(py)
            .arg("-I")
            .arg(script)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut line = String::new();
        BufReader::new(child.stdout.take()?)
            .read_line(&mut line)
            .ok()?;
        let port = line.trim().strip_prefix("PORT ")?.parse().ok()?;
        Some(Mock { child, port })
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn run_cli(mut cmd: Command, prompt: &str) -> String {
    let mut child = cmd
        .arg(prompt)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cli");
    let start = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            panic!("cli timed out");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let out = child.wait_with_output().unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files_under(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn jsonl_under(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    files_under(dir, &mut all);
    all.into_iter()
        .filter(|p| {
            let s = p.to_string_lossy();
            p.extension().is_some_and(|e| e == "jsonl")
                && (s.contains("/.codex/sessions/") || s.contains("/.claude/projects/"))
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Cli {
    Codex,
    Claude,
}

impl Cli {
    fn bin(self) -> &'static str {
        match self {
            Cli::Codex => "codex",
            Cli::Claude => "claude",
        }
    }

    fn profile(self) -> &'static str {
        match self {
            Cli::Codex => "codex",
            Cli::Claude => "claude-code",
        }
    }

    fn command(
        self,
        bin: &Path,
        home: &Path,
        cwd: &Path,
        port: u16,
        resume: Option<&str>,
    ) -> Command {
        let mut c = Command::new(bin);
        c.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", home)
            .env("TERM", "xterm-256color")
            .current_dir(cwd);
        match self {
            Cli::Codex => {
                c.args(["exec", "--skip-git-repo-check"]);
                if let Some(id) = resume {
                    c.args(["resume", id]);
                }
                let _ = port;
            }
            Cli::Claude => {
                c.env("CLAUDE_CONFIG_DIR", home.join(".claude"))
                    .env("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}"))
                    .env("ANTHROPIC_API_KEY", "sk-ant-dummy-0000")
                    .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
                    .arg("-p");
                if resume.is_some() {
                    c.arg("--continue");
                }
            }
        }
        c
    }

    fn seed_home(self, home: &Path, port: u16) {
        if self == Cli::Codex {
            let dir = home.join(".codex");
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("config.toml"),
                format!(
                    "model = \"mock-model\"\nmodel_provider = \"mock\"\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\nrequires_openai_auth = false\n"
                ),
            )
            .unwrap();
        }
    }
}

fn version(bin: &Path) -> String {
    Command::new(bin)
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn uuid_in(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let tail = stem.get(stem.len().checked_sub(36)?..)?;
    (tail.matches('-').count() == 4).then(|| tail.to_string())
}

fn agent_replies(chat: &Chat, id: &str, manager: bool) -> Vec<String> {
    let room = if manager {
        chat.manager_room()
    } else {
        chat.session_room(id)
    };
    chat.history(&room, None, None)
        .unwrap()
        .into_iter()
        .filter(|m| {
            matches!(m.author.kind, AuthorKind::Session | AuthorKind::Manager) && !m.user_turn
        })
        .map(|m| m.body_md)
        .collect()
}

fn case(cli: Cli, set_agent_session_id: bool, manager: bool) {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(bin) = which(cli.bin()) else {
        println!("SKIP: {} not found", cli.bin());
        return;
    };
    let Some(mock) = Mock::start() else {
        println!("SKIP: python3 mock model server unavailable");
        return;
    };
    println!("{} version: {}", cli.bin(), version(&bin));
    let root = tempfile::tempdir().unwrap();
    let homes = root.path().join("homes");
    let runner_dir = root.path().join("run");
    fs::create_dir_all(&homes).unwrap();
    std::env::set_var("TMGR_RUNNER_HOMES", &homes);
    std::env::set_var("TMGR_RUNNER_DIR", &runner_dir);
    let sid = format!("s_{}", &uuid_like(now_ms())[..10]);
    let home = homes.join(&sid);
    let cwd = root.path().join("work");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&cwd).unwrap();
    let cwd = fs::canonicalize(&cwd).unwrap();
    let home = fs::canonicalize(&home).unwrap();
    cli.seed_home(&home, mock.port);
    let created_ms = now_ms();

    let out = run_cli(
        cli.command(&bin, &home, &cwd, mock.port, None),
        "first synthetic question",
    );
    println!("--- turn 1 output ---\n{out}");
    let logs = jsonl_under(&home);
    println!("logs written by the cli: {logs:?}");
    assert!(!logs.is_empty(), "the cli wrote no .jsonl under its home");
    let agent_id = uuid_in(&logs[0]);

    let mut s: SessionInfo = serde_json::from_value(json!({
        "id": sid, "name": "work", "argv": [cli.bin()], "cwd": cwd, "profile": cli.profile(),
        "state": {"kind": "working", "since_ms": 0, "detail": null},
        "created_ms": created_ms, "cols": 80, "rows": 24, "shim_pid": 1,
        "child_pid": std::process::id(),
    }))
    .unwrap();
    s.no_sandbox = false;
    s.manager = manager;
    s.agent_session_id = set_agent_session_id.then(|| agent_id.clone()).flatten();
    println!("agent_session_id = {:?}", s.agent_session_id);

    let chat = Chat::open(&runner_dir);
    let ambient_home = home.clone();
    let resolve = |s: &SessionInfo, a| resolve_log(s, a, &ambient_home);
    let agent = if cli == Cli::Codex {
        tmgr_session::Agent::Codex
    } else {
        tmgr_session::Agent::Claude
    };
    println!("resolver -> {:?}", resolve(&s, agent));
    capture_consenting(&chat, &[s.clone()], &resolve, &|_| true);
    let first = agent_replies(&chat, &sid, manager);
    println!("after turn 1: {first:?}");

    let out = run_cli(
        cli.command(&bin, &home, &cwd, mock.port, agent_id.as_deref()),
        "second synthetic question",
    );
    println!("--- turn 2 output ---\n{out}");
    capture_consenting(&chat, &[s.clone()], &resolve, &|_| true);
    let all = agent_replies(&chat, &sid, manager);
    println!("after turn 2: {all:?}");
    assert!(
        all.iter()
            .any(|b| b.contains("echo: first synthetic question")),
        "first reply missing: {all:?}"
    );
    assert!(
        all.iter()
            .any(|b| b.contains("echo: second synthetic question")),
        "second reply missing: {all:?}"
    );
}

fn uuid_like(seed: u64) -> String {
    format!("{seed:016x}{:016x}", seed.rotate_left(17) ^ 0x9e37_79b9)
}

#[test]
#[ignore = "runs the real codex against a local mock model; needs python3 and the CLI on PATH, prints SKIP otherwise"]
fn codex_reply_reaches_the_chat_store_with_the_agent_session_id() {
    case(Cli::Codex, true, false);
}

#[test]
#[ignore = "runs the real codex against a local mock model; needs python3 and the CLI on PATH, prints SKIP otherwise"]
fn codex_reply_reaches_the_chat_store_without_the_agent_session_id() {
    case(Cli::Codex, false, false);
}

#[test]
#[ignore = "runs the real claude against a local mock model; needs python3 and the CLI on PATH, prints SKIP otherwise"]
fn claude_reply_reaches_the_chat_store_with_the_agent_session_id() {
    case(Cli::Claude, true, false);
}

#[test]
#[ignore = "runs the real claude against a local mock model; needs python3 and the CLI on PATH, prints SKIP otherwise"]
fn claude_reply_reaches_the_chat_store_without_the_agent_session_id() {
    case(Cli::Claude, false, false);
}

#[test]
#[ignore = "runs the real codex against a local mock model; needs python3 and the CLI on PATH, prints SKIP otherwise"]
fn codex_reply_reaches_the_manager_room() {
    case(Cli::Codex, true, true);
}

#[test]
#[ignore = "runs the real claude against a local mock model; needs python3 and the CLI on PATH, prints SKIP otherwise"]
fn claude_reply_reaches_the_manager_room() {
    case(Cli::Claude, true, true);
}

fn opencode_config(port: u16) -> String {
    json!({
        "model": "mock/mock",
        "autoupdate": false,
        "share": "disabled",
        "provider": {"mock": {
            "npm": "@ai-sdk/openai-compatible",
            "name": "mock",
            "options": {"baseURL": format!("http://127.0.0.1:{port}/v1"), "apiKey": "mock"},
            "models": {"mock": {"name": "mock", "limit": {"context": 100000, "output": 4000}}},
        }},
    })
    .to_string()
}

#[test]
#[ignore = "runs the real opencode against a local mock model; needs python3 and opencode on PATH, prints SKIP otherwise"]
fn opencode_typed_text_and_reply_reach_the_session_room_from_the_sandbox_home() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(bin) = which("opencode") else {
        println!("SKIP: opencode not found");
        return;
    };
    let Some(mock) = Mock::start() else {
        println!("SKIP: python3 mock model server unavailable");
        return;
    };
    println!("opencode version: {}", version(&bin));
    let root = tempfile::tempdir().unwrap();
    let homes = root.path().join("homes");
    let runner_dir = root.path().join("run");
    let usage = root.path().join("usage");
    fs::create_dir_all(&homes).unwrap();
    fs::create_dir_all(&usage).unwrap();
    std::env::set_var("TMGR_RUNNER_HOMES", &homes);
    std::env::set_var("TMGR_RUNNER_DIR", &runner_dir);
    std::env::set_var("TMGR_USAGE_DIR", &usage);
    tmgr_usage::Store::open(&usage.join("usage.db"))
        .unwrap()
        .grant_agent(
            tmgr_usage::consent::ConsentAgent::Opencode,
            chrono::Utc::now(),
        )
        .unwrap();
    let sid = format!("s_{}", &uuid_like(now_ms())[..10]);
    let home = homes.join(&sid);
    let cwd = root.path().join("work");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&cwd).unwrap();
    let cwd = fs::canonicalize(&cwd).unwrap();
    let home = fs::canonicalize(&home).unwrap();
    if let Some(git) = which("git") {
        let _ = Command::new(git)
            .args(["init", "-q"])
            .current_dir(&cwd)
            .status();
    }
    let created_ms = now_ms();

    let prompt = "typed-in-the-terminal";
    let mut cmd = Command::new(&bin);
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("TERM", "xterm-256color")
        .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1")
        .env("OPENCODE_CONFIG_CONTENT", opencode_config(mock.port))
        .current_dir(&cwd)
        .args(["run", "--model", "mock/mock"]);
    let out = run_cli(cmd, prompt);
    println!("--- opencode output ---\n{out}");
    assert!(
        home.join(".local/share/opencode/opencode.db").is_file(),
        "opencode wrote no database under the sandbox home"
    );

    let s: SessionInfo = serde_json::from_value(json!({
        "id": sid, "name": "work", "argv": ["opencode"], "cwd": cwd, "profile": "opencode",
        "state": {"kind": "working", "since_ms": 0, "detail": null},
        "created_ms": created_ms, "cols": 80, "rows": 24, "shim_pid": 1,
        "child_pid": std::process::id(),
    }))
    .unwrap();
    let chat = Chat::open(&runner_dir);
    let mut bodies = Vec::new();
    for _ in 0..20 {
        tmgr_runner::chat::tail::capture(&chat, std::slice::from_ref(&s));
        bodies = chat
            .history(&chat.session_room(&sid), None, None)
            .unwrap()
            .into_iter()
            .map(|m| m.body_md)
            .collect();
        if bodies
            .iter()
            .any(|b| b.contains(&format!("echo: {prompt}")))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    println!("session room: {bodies:?}");
    assert!(
        bodies.iter().any(|b| b == prompt),
        "typed text missing: {bodies:?}"
    );
    assert!(
        bodies
            .iter()
            .any(|b| b.contains(&format!("echo: {prompt}"))),
        "reply missing: {bodies:?}"
    );
}
