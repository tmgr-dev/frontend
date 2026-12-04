use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Runtime, State, Webview};
use tmgr_redact::{looks_secret, parse_reply, prepare_context};
use zeroize::Zeroizing;

use crate::manager::stt::cloud::{self, VoiceLlmSettings};
use crate::manager::stt::llm_runtime;
use crate::runner::remote_shell::RemoteShells;
use crate::terminal::{require_label, LABEL};

const BUILTIN_ORIGIN: &str = "builtin";
const TIMEOUT_MS: u64 = 4000;
const MAX_TOKENS: u32 = 64;
const MIN_GAP: Duration = Duration::from_secs(1);
const CACHE_SIZE: usize = 64;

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
  let Ok(prompt) = prepare_context(input.line, input.cwd, input.recent, input.last_exit, input.home) else {
    return Ok(None);
  };
  let reply = cloud::llm_chat_with(llm, key, SYSTEM_PROMPT, &prompt, TIMEOUT_MS, MAX_TOKENS).await?;
  Ok(parse_reply(&reply))
}

type CacheKey = (String, String, String, String, String);

#[derive(Default)]
struct GateInner {
  inflight: HashSet<String>,
  last: HashMap<String, Instant>,
  cache: VecDeque<(CacheKey, Option<String>)>,
}

#[derive(Default)]
pub struct SuggestGate {
  inner: Mutex<GateInner>,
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
  require_label(webview.label(), LABEL)?;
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
    assert!(gate.begin("a", t0 + Duration::from_millis(500)).is_none());
    assert!(gate.begin("a", t0 + Duration::from_millis(1100)).is_some());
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
}
