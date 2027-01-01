use std::collections::{HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime, State, Webview};
use tmgr_redact::{looks_secret, parse_reply, prepare_context};
use tokio::process::Command;
use zeroize::Zeroizing;

use crate::manager::stt::cloud::{self, VoiceLlmSettings};
use crate::manager::stt::llm_runtime;
use crate::runner::remote_shell::RemoteShells;
use crate::terminal::require_terminal_webview;

const BUILTIN_ORIGIN: &str = "builtin";
const TIMEOUT_MS: u64 = 4000;
const EXPLICIT_TIMEOUT_MS: u64 = 15_000;
const CLI_TIMEOUT: Duration = Duration::from_secs(25);
const CLI_MAX_OUTPUT_BYTES: u64 = 64 * 1024;
const CLI_DRAIN_GRACE: Duration = Duration::from_millis(500);
const MAX_TOKENS: u32 = 64;
const EXPLICIT_MAX_TOKENS: u32 = 128;
const MIN_GAP: Duration = Duration::from_millis(350);
const CACHE_SIZE: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiGenerateBackend {
  #[default]
  Auto,
  Llm,
  Claude,
  Codex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiGenerateResult {
  pub command: String,
  pub provider: String,
}

pub const SYSTEM_PROMPT: &str = "You complete shell commands for a terminal user. \
Reply with exactly one single-line shell command and nothing else: no markdown, no code fences, no explanation, no comments. \
The user message gives the working directory, the last exit code, recent commands and the current input. \
If the current input starts with '#', the words after it are a request in plain language: reply with the command that does it. \
If the current input is empty, reply with the most likely next command given the recent commands and the working directory. \
Otherwise reply with the full command that completes the current input. \
Never include secrets, passwords, tokens or keys.";

pub fn consent_origin(llm: &VoiceLlmSettings) -> Option<String> {
  if !llm.builtin_model.is_empty() {
    return Some(BUILTIN_ORIGIN.to_owned());
  }
  cloud::canonical_origin(&llm.base_url)
}

pub fn consented(llm: &VoiceLlmSettings) -> bool {
  llm.enabled
    && llm.suggest_commands
    && !llm.suggest_commands_origin.is_empty()
    && consent_origin(llm).is_some_and(|o| o == llm.suggest_commands_origin)
}

pub struct SuggestInput<'a> {
  pub line: &'a str,
  pub cwd: Option<&'a str>,
  pub recent: &'a [String],
  pub last_exit: Option<i32>,
  pub home: Option<&'a str>,
}

#[cfg(test)]
pub fn build_request(model: &str, input: &SuggestInput) -> Option<Vec<u8>> {
  let prompt = prepare_context(input.line, input.cwd, input.recent, input.last_exit, input.home).ok()?;
  cloud::llm_chat_body(model, SYSTEM_PROMPT, &prompt, MAX_TOKENS).ok()
}

pub async fn suggest(llm: &VoiceLlmSettings, key: Option<Zeroizing<String>>, input: &SuggestInput<'_>) -> Result<Option<String>, String> {
  suggest_with_budget(llm, key, input, TIMEOUT_MS, MAX_TOKENS).await
}

async fn suggest_with_budget(
  llm: &VoiceLlmSettings,
  key: Option<Zeroizing<String>>,
  input: &SuggestInput<'_>,
  timeout_ms: u64,
  max_tokens: u32,
) -> Result<Option<String>, String> {
  let Ok(prompt) = prepare_context(input.line, input.cwd, input.recent, input.last_exit, input.home) else {
    return Ok(None);
  };
  let reply = cloud::llm_chat_with(llm, key, SYSTEM_PROMPT, &prompt, timeout_ms, max_tokens).await?;
  Ok(parse_reply(&reply))
}

fn normalize_ai_prompt(raw: &str) -> Result<String, String> {
  let trimmed = raw.trim();
  let stripped = trimmed.strip_prefix('#').unwrap_or(trimmed).trim();
  if stripped.is_empty() {
    return Err("Enter a description of the command to generate".into());
  }
  Ok(format!("# {stripped}"))
}

fn cli_prompt(context: &str) -> String {
  format!("{SYSTEM_PROMPT}\n\n{context}\n\nReply with ONLY the single-line shell command.")
}

const CLI_BASE_ENV: &[&str] = &[
  "PATH",
  "HOME",
  "USER",
  "LOGNAME",
  "LANG",
  "LC_ALL",
  "TERM",
  "TMPDIR",
  "XDG_CONFIG_HOME",
  "XDG_CACHE_HOME",
  "XDG_DATA_HOME",
  "USERPROFILE",
  "APPDATA",
  "LOCALAPPDATA",
  "SYSTEMROOT",
];

const CLAUDE_EXTRA_ENV: &[&str] = &["ANTHROPIC_API_KEY"];
const CODEX_EXTRA_ENV: &[&str] = &["OPENAI_API_KEY", "CODEX_HOME"];

fn claude_cli_args() -> Vec<String> {
  vec![
    "-p".into(),
    "--model".into(),
    "haiku".into(),
    "--tools".into(),
    String::new(),
    "--strict-mcp-config".into(),
    "--setting-sources".into(),
    String::new(),
    "--no-session-persistence".into(),
  ]
}

fn codex_cli_args() -> Vec<String> {
  vec![
    "exec".into(),
    "--sandbox".into(),
    "read-only".into(),
    "--skip-git-repo-check".into(),
    "--ephemeral".into(),
    "--disable".into(),
    "shell_tool".into(),
    "--disable".into(),
    "unified_exec".into(),
    "-c".into(),
    "mcp_servers={}".into(),
    "-c".into(),
    "shell_environment_policy.inherit=none".into(),
    "-".into(),
  ]
}

enum CliError {
  NotFound(String),
  Cancelled,
  Failed(String),
}

impl CliError {
  fn into_message(self) -> String {
    match self {
      CliError::NotFound(m) | CliError::Failed(m) => m,
      CliError::Cancelled => "Command generation cancelled".into(),
    }
  }
}

#[cfg(unix)]
fn kill_process_group(pid: Option<u32>) {
  if let Some(pid) = pid {
    if let Ok(pgid) = i32::try_from(pid) {
      if pgid > 0 {
        // Negative pid signals the entire process group created via process_group(0).
        unsafe {
          let _ = libc::kill(-pgid, libc::SIGKILL);
        }
      }
    }
  }
}

#[cfg(unix)]
fn wait_leader_unreaped(pid: u32) -> std::io::Result<()> {
  loop {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) };
    if rc == 0 {
      return Ok(());
    }
    let err = std::io::Error::last_os_error();
    if err.kind() == ErrorKind::Interrupted {
      continue;
    }
    return Err(err);
  }
}

#[cfg(unix)]
struct ProcessGroupGuard {
  pid: Option<u32>,
}

#[cfg(unix)]
impl ProcessGroupGuard {
  fn terminate_now(&mut self) {
    if let Some(pid) = self.pid.take() {
      kill_process_group(Some(pid));
    }
  }
}

#[cfg(unix)]
impl Drop for ProcessGroupGuard {
  fn drop(&mut self) {
    self.terminate_now();
  }
}

async fn read_bounded<R: tokio::io::AsyncRead + Unpin>(reader: Option<R>, limit: u64) -> Vec<u8> {
  let mut buf = Vec::new();
  if let Some(r) = reader {
    let mut limited = tokio::io::AsyncReadExt::take(r, limit);
    let _ = tokio::io::AsyncReadExt::read_to_end(&mut limited, &mut buf).await;
  }
  buf
}

#[cfg(not(unix))]
async fn run_cli_generate(
  program: &str,
  _args: &[String],
  _prompt: &str,
  _extra_env: &[&str],
  _timeout: Duration,
  cancel_rx: &mut tokio::sync::oneshot::Receiver<()>,
) -> Result<String, CliError> {
  if cancel_rx.try_recv().is_ok() {
    return Err(CliError::Cancelled);
  }
  Err(CliError::Failed(format!(
    "{program} CLI fallback requires Unix process-group isolation; configure a local or OpenAI-compatible LLM in Manager Settings"
  )))
}

#[cfg(unix)]
async fn run_cli_generate(
  program: &str,
  args: &[String],
  prompt: &str,
  extra_env: &[&str],
  timeout: Duration,
  cancel_rx: &mut tokio::sync::oneshot::Receiver<()>,
) -> Result<String, CliError> {
  if cancel_rx.try_recv().is_ok() {
    return Err(CliError::Cancelled);
  }
  // Isolate the CLI inside an empty temporary directory with a backend-specific env allowlist
  // and its own process group; pass prompt via piped stdin so it never appears in process argv.
  let sandbox_dir = tempfile::tempdir().map_err(|err| CliError::Failed(format!("Failed to prepare isolated workspace: {err}")))?;
  let mut cmd = Command::new(program);
  cmd
    .args(args)
    .current_dir(sandbox_dir.path())
    .env_clear()
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true)
    .process_group(0);
  for key in CLI_BASE_ENV.iter().chain(extra_env.iter()) {
    if let Ok(val) = std::env::var(key) {
      cmd.env(key, val);
    }
  }
  let mut child = match cmd.spawn() {
    Ok(child) => child,
    Err(err) if err.kind() == ErrorKind::NotFound => {
      return Err(CliError::NotFound(format!("{program} CLI is not installed or not in PATH")));
    }
    Err(err) => {
      return Err(CliError::Failed(format!("Failed to launch {program} CLI: {err}")));
    }
  };
  let mut pg_guard = ProcessGroupGuard { pid: child.id() };
  let stdin_pipe = child.stdin.take();
  let stdout_pipe = child.stdout.take();
  let stderr_pipe = child.stderr.take();
  let mut stdout_task = tokio::spawn(read_bounded(stdout_pipe, CLI_MAX_OUTPUT_BYTES));
  let mut stderr_task = tokio::spawn(read_bounded(stderr_pipe, CLI_MAX_OUTPUT_BYTES));
  let prompt_bytes = prompt.as_bytes().to_vec();
  let stdin_task = tokio::spawn(async move {
    if let Some(mut pipe) = stdin_pipe {
      let _ = tokio::io::AsyncWriteExt::write_all(&mut pipe, &prompt_bytes).await;
      let _ = tokio::io::AsyncWriteExt::shutdown(&mut pipe).await;
    }
  });

  let cleanup = |pg_guard: &mut ProcessGroupGuard,
                 child: &mut tokio::process::Child,
                 stdin_task: &tokio::task::JoinHandle<()>,
                 stdout_task: &tokio::task::JoinHandle<Vec<u8>>,
                 stderr_task: &tokio::task::JoinHandle<Vec<u8>>| {
    stdin_task.abort();
    pg_guard.terminate_now();
    let _ = child.start_kill();
    stdout_task.abort();
    stderr_task.abort();
  };

  let deadline = tokio::time::Instant::now() + timeout;
  let leader_pid = pg_guard.pid.ok_or_else(|| CliError::Failed(format!("Missing PID for {program} CLI")))?;
  let mut wait_task = tokio::task::spawn_blocking(move || wait_leader_unreaped(leader_pid));
  tokio::select! {
    _ = &mut *cancel_rx => {
      cleanup(&mut pg_guard, &mut child, &stdin_task, &stdout_task, &stderr_task);
      let _ = wait_task.await;
      let _ = child.wait().await;
      return Err(CliError::Cancelled);
    }
    res = tokio::time::timeout_at(deadline, &mut wait_task) => {
      match res {
        Ok(Ok(Ok(()))) => {
          // Leader exited and is still unreaped (PID reserved); kill any surviving descendants first.
          stdin_task.abort();
          pg_guard.terminate_now();
        }
        Ok(Ok(Err(err))) => {
          cleanup(&mut pg_guard, &mut child, &stdin_task, &stdout_task, &stderr_task);
          let _ = child.wait().await;
          return Err(CliError::Failed(format!("Failed waiting for {program} CLI: {err}")));
        }
        Ok(Err(err)) => {
          cleanup(&mut pg_guard, &mut child, &stdin_task, &stdout_task, &stderr_task);
          let _ = child.wait().await;
          return Err(CliError::Failed(format!("CLI wait task failed: {err}")));
        }
        Err(_) => {
          cleanup(&mut pg_guard, &mut child, &stdin_task, &stdout_task, &stderr_task);
          let _ = wait_task.await;
          let _ = child.wait().await;
          return Err(CliError::Failed(format!("{program} CLI timed out after {}s", timeout.as_secs())));
        }
      }
    }
  }

  let status = child
    .wait()
    .await
    .map_err(|err| CliError::Failed(format!("Failed reaping {program} CLI: {err}")))?;
  let drain_deadline = std::cmp::min(deadline, tokio::time::Instant::now() + CLI_DRAIN_GRACE);
  let (stdout_bytes, stderr_bytes) = tokio::select! {
    _ = &mut *cancel_rx => {
      stdout_task.abort();
      stderr_task.abort();
      return Err(CliError::Cancelled);
    }
    res = tokio::time::timeout_at(drain_deadline, async {
      let out = (&mut stdout_task).await.unwrap_or_default();
      let err = (&mut stderr_task).await.unwrap_or_default();
      (out, err)
    }) => {
      match res {
        Ok(pair) => pair,
        Err(_) => {
          stdout_task.abort();
          stderr_task.abort();
          return Err(CliError::Failed(format!("{program} CLI output drain timed out")));
        }
      }
    }
  };

  if !status.success() {
    let stderr = String::from_utf8_lossy(&stderr_bytes);
    let snippet: String = stderr.trim().chars().take(200).collect();
    return Err(CliError::Failed(if snippet.is_empty() {
      format!("{program} CLI exited with status {status}")
    } else {
      format!("{program} CLI failed: {snippet}")
    }));
  }
  let stdout = String::from_utf8_lossy(&stdout_bytes);
  parse_reply(&stdout).ok_or_else(|| CliError::Failed(format!("{program} CLI returned an empty or unsafe command")))
}

type CacheKey = (String, String, String, String, String);

#[derive(Default)]
struct GateInner {
  inflight: HashSet<String>,
  last: HashMap<String, Instant>,
  cache: VecDeque<(CacheKey, Option<String>)>,
  ai_seq: u64,
  ai_active: HashMap<String, (u64, Option<String>, tokio::sync::oneshot::Sender<()>)>,
}

#[derive(Default)]
pub struct SuggestGate {
  inner: Mutex<GateInner>,
}

pub struct AiFlight<'a> {
  gate: &'a SuggestGate,
  key: String,
  seq: u64,
}

impl Drop for AiFlight<'_> {
  fn drop(&mut self) {
    let mut g = lock(&self.gate.inner);
    if g.ai_active.get(&self.key).is_some_and(|(s, _, _)| *s == self.seq) {
      g.ai_active.remove(&self.key);
    }
  }
}

pub struct Flight<'a> {
  gate: &'a SuggestGate,
  handle: String,
}

impl Drop for Flight<'_> {
  fn drop(&mut self) {
    lock(&self.gate.inner).inflight.remove(&self.handle);
  }
}

fn lock(m: &Mutex<GateInner>) -> std::sync::MutexGuard<'_, GateInner> {
  m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn cache_key(line: &str, cwd: Option<&str>, recent: &[String], last_exit: Option<i32>, model: &str) -> CacheKey {
  let last = recent.iter().rev().find(|r| !looks_secret(r)).cloned().unwrap_or_default();
  (line.to_owned(), cwd.unwrap_or_default().to_owned(), last, last_exit.map(|c| c.to_string()).unwrap_or_default(), model.to_owned())
}

impl SuggestGate {
  pub fn cached(&self, key: &CacheKey) -> Option<Option<String>> {
    let mut g = lock(&self.inner);
    let pos = g.cache.iter().position(|(k, _)| k == key)?;
    let entry = g.cache.remove(pos)?;
    let value = entry.1.clone();
    g.cache.push_back(entry);
    Some(value)
  }

  pub fn store(&self, key: CacheKey, value: Option<String>) {
    let mut g = lock(&self.inner);
    g.cache.retain(|(k, _)| *k != key);
    g.cache.push_back((key, value));
    while g.cache.len() > CACHE_SIZE {
      g.cache.pop_front();
    }
  }

  pub fn begin(&self, handle: &str, now: Instant) -> Option<Flight<'_>> {
    let mut g = lock(&self.inner);
    if g.inflight.contains(handle) {
      return None;
    }
    if g.last.get(handle).is_some_and(|t| now.saturating_duration_since(*t) < MIN_GAP) {
      return None;
    }
    g.inflight.insert(handle.to_owned());
    g.last.insert(handle.to_owned(), now);
    if g.last.len() > 256 {
      g.last.retain(|_, t| now.saturating_duration_since(*t) < MIN_GAP);
    }
    Some(Flight { gate: self, handle: handle.to_owned() })
  }

  pub fn begin_ai(&self, key: &str, request_id: Option<String>) -> (AiFlight<'_>, tokio::sync::oneshot::Receiver<()>) {
    let mut g = lock(&self.inner);
    if let Some((_, _, prev_tx)) = g.ai_active.remove(key) {
      let _ = prev_tx.send(());
    }
    g.ai_seq = g.ai_seq.wrapping_add(1);
    let seq = g.ai_seq;
    let (tx, rx) = tokio::sync::oneshot::channel();
    g.ai_active.insert(key.to_owned(), (seq, request_id, tx));
    (AiFlight { gate: self, key: key.to_owned(), seq }, rx)
  }

  pub fn cancel_ai(&self, key: &str, request_id: Option<&str>) -> bool {
    let mut g = lock(&self.inner);
    let matches = match (g.ai_active.get(key), request_id) {
      (Some((_, active_id, _)), Some(req_id)) => active_id.as_deref() == Some(req_id),
      (Some(_), None) => true,
      (None, _) => false,
    };
    if !matches {
      return false;
    }
    if let Some((_, _, tx)) = g.ai_active.remove(key) {
      let _ = tx.send(());
      true
    } else {
      false
    }
  }
}

fn home_dir() -> Option<String> {
  std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok().filter(|h| !h.is_empty())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn terminal_llm_suggest<R: Runtime>(
  webview: Webview<R>,
  app: AppHandle<R>,
  remote: State<'_, RemoteShells>,
  gate: State<'_, SuggestGate>,
  handle: String,
  line: String,
  cwd: Option<String>,
  recent: Vec<String>,
  last_exit: Option<i32>,
) -> Result<Option<String>, String> {
  require_terminal_webview(webview.label())?;
  if remote.owns(&handle) {
    return Ok(None);
  }
  let settings = tauri::async_runtime::spawn_blocking({
    let app = app.clone();
    move || cloud::load_settings(&app)
  })
  .await
  .map_err(|e| e.to_string())??;
  if !consented(&settings.llm) {
    return Ok(None);
  }
  let home = home_dir();
  let input = SuggestInput { line: &line, cwd: cwd.as_deref(), recent: &recent, last_exit, home: home.as_deref() };
  if prepare_context(input.line, input.cwd, input.recent, input.last_exit, input.home).is_err() {
    return Ok(None);
  }
  let model = if settings.llm.builtin_model.is_empty() { &settings.llm.model } else { &settings.llm.builtin_model };
  let key = cache_key(&line, cwd.as_deref(), &recent, last_exit, model);
  if let Some(hit) = gate.cached(&key) {
    return Ok(hit);
  }
  let (llm, api_key) = if !settings.llm.builtin_model.is_empty() {
    let Some((base_url, key)) = llm_runtime::running_credentials(&app, &settings.llm.builtin_model) else {
      return Ok(None);
    };
    let mut llm = settings.llm.clone();
    llm.base_url = base_url;
    llm.allow_remote = false;
    (llm, Some(key))
  } else {
    let base = settings.llm.base_url.clone();
    let key = tauri::async_runtime::spawn_blocking(move || cloud::get_llm_api_key_for_base(&base))
      .await
      .map_err(|e| e.to_string())??;
    (settings.llm.clone(), key)
  };
  let Some(_flight) = gate.begin(&handle, Instant::now()) else {
    return Ok(None);
  };
  let result = suggest(&llm, api_key, &input).await?;
  gate.store(key, result.clone());
  Ok(result)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn terminal_ai_generate<R: Runtime>(
  webview: Webview<R>,
  app: AppHandle<R>,
  gate: State<'_, SuggestGate>,
  handle: Option<String>,
  request_id: Option<String>,
  prompt: String,
  cwd: Option<String>,
  recent: Vec<String>,
  last_exit: Option<i32>,
  backend: Option<AiGenerateBackend>,
  cancel_only: Option<bool>,
) -> Result<AiGenerateResult, String> {
  require_terminal_webview(webview.label())?;
  let slot_key = handle.as_deref().filter(|s| !s.is_empty()).unwrap_or("default");
  let req_id = request_id.filter(|s| !s.is_empty());
  if cancel_only == Some(true) {
    gate.cancel_ai(slot_key, req_id.as_deref());
    return Ok(AiGenerateResult { command: String::new(), provider: "cancelled".into() });
  }
  let hash_line = normalize_ai_prompt(&prompt)?;
  let home = home_dir();
  let input = SuggestInput { line: &hash_line, cwd: cwd.as_deref(), recent: &recent, last_exit, home: home.as_deref() };
  let context = prepare_context(input.line, input.cwd, input.recent, input.last_exit, input.home)
    .map_err(|_| "Prompt appears to contain a secret and was not sent".to_string())?;
  let mode = backend.unwrap_or_default();
  let (_flight, mut cancel_rx) = gate.begin_ai(slot_key, req_id);

  let settings = tauri::async_runtime::spawn_blocking({
    let app = app.clone();
    move || cloud::load_settings(&app)
  })
  .await
  .map_err(|e| e.to_string())??;
  if cancel_rx.try_recv().is_ok() {
    return Err("Command generation cancelled".into());
  }

  let mut auto_errors: Vec<String> = Vec::new();
  let try_llm = matches!(mode, AiGenerateBackend::Auto | AiGenerateBackend::Llm);
  if try_llm {
    let llm_ready = consented(&settings.llm);
    if llm_ready {
      let resolved = if !settings.llm.builtin_model.is_empty() {
        llm_runtime::running_credentials(&app, &settings.llm.builtin_model).map(|(base_url, key)| {
          let mut llm = settings.llm.clone();
          llm.base_url = base_url;
          llm.allow_remote = false;
          (llm, Some(key), "builtin-llm".to_owned())
        })
      } else {
        let base = settings.llm.base_url.clone();
        match tauri::async_runtime::spawn_blocking(move || cloud::get_llm_api_key_for_base(&base)).await {
          Ok(Ok(key)) => Some((settings.llm.clone(), key, "openai-compat".to_owned())),
          Ok(Err(err)) => {
            if mode == AiGenerateBackend::Llm {
              return Err(err);
            }
            auto_errors.push(format!("LLM: {err}"));
            None
          }
          Err(err) => {
            if mode == AiGenerateBackend::Llm {
              return Err(err.to_string());
            }
            auto_errors.push(format!("LLM: {err}"));
            None
          }
        }
      };
      if let Some((llm, api_key, provider)) = resolved {
        let llm_out = tokio::select! {
          _ = &mut cancel_rx => return Err("Command generation cancelled".into()),
          res = suggest_with_budget(&llm, api_key, &input, EXPLICIT_TIMEOUT_MS, EXPLICIT_MAX_TOKENS) => res,
        };
        match llm_out {
          Ok(Some(cmd)) => return Ok(AiGenerateResult { command: cmd, provider }),
          Ok(None) => {
            let msg = "Model returned an empty or unsafe command".to_string();
            if mode == AiGenerateBackend::Llm {
              return Err(msg);
            }
            auto_errors.push(format!("LLM: {msg}"));
          }
          Err(err) => {
            if mode == AiGenerateBackend::Llm {
              return Err(err);
            }
            auto_errors.push(format!("LLM: {err}"));
          }
        }
      } else if mode == AiGenerateBackend::Llm {
        return Err("Built-in LLM server is not running. Start it in Manager Settings.".into());
      } else if auto_errors.is_empty() {
        auto_errors.push("LLM: built-in server not running".into());
      }
    } else if mode == AiGenerateBackend::Llm {
      return Err("Terminal LLM predictions are not enabled. Configure a local or OpenAI-compatible LLM in Manager Settings.".into());
    }
  }

  let full_prompt = cli_prompt(&context);
  match mode {
    AiGenerateBackend::Claude => {
      let command = run_cli_generate("claude", &claude_cli_args(), &full_prompt, CLAUDE_EXTRA_ENV, CLI_TIMEOUT, &mut cancel_rx)
        .await
        .map_err(CliError::into_message)?;
      Ok(AiGenerateResult { command, provider: "claude-haiku".into() })
    }
    AiGenerateBackend::Codex => {
      let command = run_cli_generate("codex", &codex_cli_args(), &full_prompt, CODEX_EXTRA_ENV, CLI_TIMEOUT, &mut cancel_rx)
        .await
        .map_err(CliError::into_message)?;
      Ok(AiGenerateResult { command, provider: "codex".into() })
    }
    AiGenerateBackend::Auto => {
      match run_cli_generate("claude", &claude_cli_args(), &full_prompt, CLAUDE_EXTRA_ENV, CLI_TIMEOUT, &mut cancel_rx).await {
        Ok(command) => return Ok(AiGenerateResult { command, provider: "claude-haiku".into() }),
        Err(CliError::Cancelled) => return Err("Command generation cancelled".into()),
        Err(err) => auto_errors.push(format!("Claude: {}", err.into_message())),
      }
      match run_cli_generate("codex", &codex_cli_args(), &full_prompt, CODEX_EXTRA_ENV, CLI_TIMEOUT, &mut cancel_rx).await {
        Ok(command) => Ok(AiGenerateResult { command, provider: "codex".into() }),
        Err(CliError::Cancelled) => Err("Command generation cancelled".into()),
        Err(err) => {
          auto_errors.push(format!("Codex: {}", err.into_message()));
          Err(format!(
            "All AI backends failed ({}). Configure a local/OpenAI-compatible LLM in Manager Settings.",
            auto_errors.join("; ")
          ))
        }
      }
    }
    AiGenerateBackend::Llm => unreachable!(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::{Read, Write};
  use std::net::TcpListener;
  use std::sync::mpsc;

  const SECRETS: [&str; 6] = [
    "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
    "AKIAIOSFODNN7EXAMPLE",
    "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    "sk_{live}_51HxYzAbCdEfGhIjKlMnOpQr",
    "hunter2",
    "{aiza}SyA1B2C3D4E5F6G7H8I9J0K1L2M3N4O5P6Q",
  ];

  fn secrets() -> Vec<String> {
    SECRETS.iter().map(|s| s.replace("{live}", "live").replace("{aiza}", "AIza")).collect()
  }

  fn carriers(sec: &str) -> Vec<String> {
    vec![
      format!("export X={sec}"),
      format!("export GITHUB_TOKEN={sec}"),
      format!("DB_PASSWORD={sec}"),
      format!("curl https://user:{sec}@example.com/x"),
      format!("curl -H 'Authorization: Bearer {sec}' https://example.com"),
    ]
  }

  fn llm(base: &str) -> VoiceLlmSettings {
    VoiceLlmSettings {
      enabled: true,
      base_url: base.to_owned(),
      suggest_commands: true,
      suggest_commands_origin: cloud::canonical_origin(base).unwrap_or_default(),
      ..VoiceLlmSettings::default()
    }
  }

  #[test]
  fn consent_requires_matching_origin() {
    let mut s = llm("http://127.0.0.1:11434/v1");
    assert!(consented(&s));
    s.base_url = "http://127.0.0.1:9999/v1".to_owned();
    assert!(!consented(&s));
    s.base_url = "http://127.0.0.1:11434/other".to_owned();
    assert!(consented(&s));
    s.suggest_commands = false;
    assert!(!consented(&s));
    s.suggest_commands = true;
    s.enabled = false;
    assert!(!consented(&s));
    s.enabled = true;
    s.suggest_commands_origin = String::new();
    assert!(!consented(&s));
  }

  #[test]
  fn builtin_model_consents_with_builtin_origin_only() {
    let mut s = VoiceLlmSettings { enabled: true, suggest_commands: true, builtin_model: "m".to_owned(), ..VoiceLlmSettings::default() };
    assert!(!consented(&s));
    s.suggest_commands_origin = "builtin".to_owned();
    assert!(consented(&s));
    s.suggest_commands_origin = "http://127.0.0.1:11434".to_owned();
    assert!(!consented(&s));
  }

  #[test]
  fn request_body_never_contains_a_secret_literal() {
    for sec in secrets() {
      let sec = sec.as_str();
      for c in carriers(sec) {
        let recent = vec!["ls".to_owned(), c.clone(), "pwd".to_owned()];
        let input = SuggestInput { line: "git st", cwd: Some("/Users/alice/app"), recent: &recent, last_exit: Some(0), home: Some("/Users/alice") };
        let body = String::from_utf8(build_request("m", &input).unwrap()).unwrap();
        assert!(!body.contains(sec), "{c}: {body}");
        assert!(body.contains("- ls") && body.contains("- pwd"), "{body}");
        let input = SuggestInput { line: &c, cwd: None, recent: &[], last_exit: None, home: None };
        assert!(build_request("m", &input).is_none(), "{c}");
      }
    }
  }

  #[test]
  fn request_body_shape_and_normalisation() {
    let recent = vec!["cd /Users/alice/src".to_owned()];
    let input = SuggestInput { line: "# list big files", cwd: Some("/Users/alice/src"), recent: &recent, last_exit: Some(2), home: Some("/Users/alice") };
    let v: serde_json::Value = serde_json::from_slice(&build_request("qwen", &input).unwrap()).unwrap();
    assert_eq!(v["model"], "qwen");
    assert_eq!(v["max_tokens"], 64);
    assert_eq!(v["messages"][0]["role"], "system");
    assert_eq!(v["messages"][0]["content"], SYSTEM_PROMPT);
    assert_eq!(
      v["messages"][1]["content"],
      "cwd: ~/src\nlast exit code: 2\nrecent commands, oldest first:\n- cd ~/src\ncurrent input: # list big files"
    );
  }

  #[test]
  fn gate_is_single_flight_with_a_minimum_gap_per_handle() {
    let gate = SuggestGate::default();
    let t0 = Instant::now();
    let f = gate.begin("a", t0).unwrap();
    assert!(gate.begin("a", t0 + Duration::from_secs(5)).is_none());
    assert!(gate.begin("b", t0).is_some());
    drop(f);
    assert!(gate.begin("a", t0 + Duration::from_millis(200)).is_none());
    assert!(gate.begin("a", t0 + Duration::from_millis(400)).is_some());
  }

  #[test]
  fn cache_is_lru_with_a_bounded_size() {
    let gate = SuggestGate::default();
    for i in 0..CACHE_SIZE {
      gate.store(ck(&format!("l{i}")), Some(format!("c{i}")));
    }
    let first = ck("l0");
    assert_eq!(gate.cached(&first), Some(Some("c0".to_owned())));
    gate.store(ck("new"), None);
    assert_eq!(gate.cached(&first), Some(Some("c0".to_owned())));
    assert!(gate.cached(&ck("l1")).is_none());
    assert_eq!(gate.cached(&ck("new")), Some(None));
  }

  #[test]
  fn cache_key_uses_last_non_secret_recent_command() {
    let recent = vec!["ls".to_owned(), "export API_KEY=abc123".to_owned()];
    let key = ("x".to_owned(), "/d".to_owned(), "ls".to_owned(), "2".to_owned(), "m".to_owned());
    assert_eq!(cache_key("x", Some("/d"), &recent, Some(2), "m"), key);
  }

  #[test]
  fn cache_key_separates_exit_code_and_model() {
    let recent = vec!["ls".to_owned()];
    let base = cache_key("x", None, &recent, Some(0), "m1");
    assert_ne!(base, cache_key("x", None, &recent, Some(1), "m1"));
    assert_ne!(base, cache_key("x", None, &recent, None, "m1"));
    assert_ne!(base, cache_key("x", None, &recent, Some(0), "m2"));
  }

  #[test]
  fn consent_origin_matches_the_exact_string_the_settings_ui_writes() {
    assert_eq!(cloud::canonical_origin("https://llm.example.com").as_deref(), Some("https://llm.example.com:443"));
    assert_eq!(cloud::canonical_origin("http://localhost:11434").as_deref(), Some("http://localhost:11434"));
    assert_eq!(cloud::canonical_origin("http://localhost").as_deref(), Some("http://localhost:80"));
    let mut s = llm("https://llm.example.com/v1");
    assert!(consented(&s));
    s.suggest_commands_origin = "https://llm.example.com".to_owned();
    assert!(!consented(&s));
    s.suggest_commands_origin = " https://llm.example.com:443".to_owned();
    assert!(!consented(&s));
  }

  fn ck(line: &str) -> CacheKey {
    (line.to_owned(), String::new(), String::new(), String::new(), String::new())
  }

  fn mock_llm(reply: &'static str) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
      while let Ok((mut stream, _)) = listener.accept() {
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
          let n = stream.read(&mut buf).unwrap_or(0);
          if n == 0 {
            break;
          }
          data.extend_from_slice(&buf[..n]);
          let text = String::from_utf8_lossy(&data).into_owned();
          if let Some(i) = text.find("\r\n\r\n") {
            let len = text[..i]
              .lines()
              .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
              .unwrap_or(0);
            if data.len() >= i + 4 + len {
              break;
            }
          }
        }
        let _ = tx.send(String::from_utf8_lossy(&data).into_owned());
        let body = format!(r#"{{"choices":[{{"message":{{"content":{}}},"finish_reason":"stop"}}]}}"#, serde_json::to_string(reply).unwrap());
        let _ = write!(
          stream,
          "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
          body.len(),
          body
        );
      }
    });
    (format!("http://127.0.0.1:{port}/v1"), rx)
  }

  #[tokio::test]
  async fn loopback_server_receives_a_body_without_the_secret_and_reply_is_parsed() {
    let (base, rx) = mock_llm("<think>x</think>\n```\n$ git status\n```");
    let s = llm(&base);
    for sec in secrets() {
      let sec = sec.as_str();
      let recent = vec!["ls".to_owned(), format!("export GITHUB_TOKEN={sec}"), format!("curl https://u:{sec}@example.com")];
      let input = SuggestInput { line: "git st", cwd: Some("/Users/alice/app"), recent: &recent, last_exit: None, home: Some("/Users/alice") };
      let out = suggest(&s, None, &input).await.unwrap();
      assert_eq!(out.as_deref(), Some("git status"));
      let request = rx.recv_timeout(Duration::from_secs(2)).unwrap();
      assert!(request.starts_with("POST /v1/chat/completions"), "{request}");
      assert!(!request.contains(sec), "{sec}");
      assert!(!request.contains("alice"));
      assert!(request.contains("\"max_tokens\":64"));
    }
  }

  #[tokio::test]
  async fn secret_line_never_reaches_the_server() {
    let (base, rx) = mock_llm("ls");
    let s = llm(&base);
    for sec in secrets() {
      let sec = sec.as_str();
      for c in carriers(sec) {
        let input = SuggestInput { line: &c, cwd: None, recent: &[], last_exit: None, home: None };
        assert_eq!(suggest(&s, None, &input).await.unwrap(), None, "{c}");
      }
    }
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
  }

  #[tokio::test]
  async fn unsafe_reply_is_dropped() {
    let (base, _rx) = mock_llm("echo $(whoami)");
    let input = SuggestInput { line: "ec", cwd: None, recent: &[], last_exit: None, home: None };
    assert_eq!(suggest(&llm(&base), None, &input).await.unwrap(), None);
  }

  #[test]
  fn normalize_ai_prompt_strips_hash_and_rejects_empty() {
    assert_eq!(normalize_ai_prompt("# find big files").unwrap(), "# find big files");
    assert_eq!(normalize_ai_prompt("  find big files ").unwrap(), "# find big files");
    assert!(normalize_ai_prompt("   ").is_err());
    assert!(normalize_ai_prompt("#   ").is_err());
  }

  #[test]
  fn cli_args_use_official_claude_haiku_and_codex_exec_via_stdin() {
    assert_eq!(
      claude_cli_args(),
      vec!["-p", "--model", "haiku", "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence"]
    );
    assert_eq!(
      codex_cli_args(),
      vec![
        "exec",
        "--sandbox",
        "read-only",
        "--skip-git-repo-check",
        "--ephemeral",
        "--disable",
        "shell_tool",
        "--disable",
        "unified_exec",
        "-c",
        "mcp_servers={}",
        "-c",
        "shell_environment_policy.inherit=none",
        "-"
      ]
    );
  }

  #[test]
  fn backend_deserializes_all_modes() {
    assert_eq!(serde_json::from_str::<AiGenerateBackend>("\"auto\"").unwrap(), AiGenerateBackend::Auto);
    assert_eq!(serde_json::from_str::<AiGenerateBackend>("\"llm\"").unwrap(), AiGenerateBackend::Llm);
    assert_eq!(serde_json::from_str::<AiGenerateBackend>("\"claude\"").unwrap(), AiGenerateBackend::Claude);
    assert_eq!(serde_json::from_str::<AiGenerateBackend>("\"codex\"").unwrap(), AiGenerateBackend::Codex);
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn cli_runner_reports_not_found_for_missing_binary() {
    let (_tx, mut rx) = tokio::sync::oneshot::channel();
    let err = run_cli_generate("tmgr-nonexistent-cli-xyz-9999", &[], "hello", &[], Duration::from_secs(2), &mut rx).await;
    assert!(matches!(err, Err(CliError::NotFound(_))));
  }

  #[tokio::test]
  async fn cli_runner_never_spawns_when_pre_cancelled() {
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(());
    // Missing binary would return NotFound if spawn ran; Cancelled proves spawn was skipped.
    let err = run_cli_generate("tmgr-nonexistent-cli-xyz-9999", &[], "hello", &[], Duration::from_secs(2), &mut rx).await;
    assert!(matches!(err, Err(CliError::Cancelled)));
  }

  #[tokio::test]
  async fn read_bounded_caps_output_size() {
    let big = vec![b'a'; 1024];
    let out = read_bounded(Some(std::io::Cursor::new(big)), 128).await;
    assert_eq!(out.len(), 128);
  }

  #[test]
  fn cli_env_allowlists_isolate_backend_credentials() {
    assert!(!CLI_BASE_ENV.contains(&"OPENAI_API_KEY"));
    assert!(!CLI_BASE_ENV.contains(&"ANTHROPIC_API_KEY"));
    assert!(CLAUDE_EXTRA_ENV.contains(&"ANTHROPIC_API_KEY"));
    assert!(!CLAUDE_EXTRA_ENV.contains(&"OPENAI_API_KEY"));
    assert!(CODEX_EXTRA_ENV.contains(&"OPENAI_API_KEY"));
    assert!(!CODEX_EXTRA_ENV.contains(&"ANTHROPIC_API_KEY"));
  }

  #[tokio::test]
  async fn ai_gate_enforces_single_flight_and_request_scoped_cancellation() {
    let gate = SuggestGate::default();
    let (f1, mut rx1) = gate.begin_ai("pane-1", Some("req-1".into()));
    // Starting a second request on the same handle cancels the first immediately
    let (f2, mut rx2) = gate.begin_ai("pane-1", Some("req-2".into()));
    assert!(rx1.try_recv().is_ok());
    assert!(rx2.try_recv().is_err());
    // A delayed cancel for the old request ID must NOT cancel the newer active request
    assert!(!gate.cancel_ai("pane-1", Some("req-1")));
    assert!(rx2.try_recv().is_err());
    // Matching request ID cancels the active receiver and removes the slot
    assert!(gate.cancel_ai("pane-1", Some("req-2")));
    assert!(rx2.try_recv().is_ok());
    assert!(!gate.cancel_ai("pane-1", Some("req-2")));
    drop(f1);
    drop(f2);
  }
}
