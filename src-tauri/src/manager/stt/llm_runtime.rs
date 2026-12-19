use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, Runtime};
use url::Url;
use zeroize::Zeroizing;

use super::super::emit_to_manager_windows;
use super::cloud;

pub const LLM_PROGRESS_EVENT: &str = "manager://llm-progress";
const LLAMA_CPP_RELEASE_TAG: &str = "b12931";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CuratedModelSpec {
  pub id: &'static str,
  pub label: &'static str,
  pub badge: &'static str,
  pub file_name: &'static str,
  pub url: &'static str,
  pub size_bytes: u64,
  pub sha256: &'static str,
}

pub const CURATED_MODELS: [CuratedModelSpec; 5] = [
  CuratedModelSpec {
    id: "gemma-4-e4b",
    label: "Gemma 4 E4B",
    badge: "fast",
    file_name: "gemma-4-E4B-it-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/gemma-4-E4B-it-GGUF/resolve/main/gemma-4-E4B-it-Q4_K_M.gguf",
    size_bytes: 4_977_171_584,
    sha256: "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87",
  },
  CuratedModelSpec {
    id: "qwen-3.5-4b",
    label: "Qwen 3.5 4B",
    badge: "fast",
    file_name: "Qwen3.5-4B-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf",
    size_bytes: 2_740_937_888,
    sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
  },
  CuratedModelSpec {
    id: "qwen-3.5-9b",
    label: "Qwen 3.5 9B",
    badge: "balanced",
    file_name: "Qwen3.5-9B-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf",
    size_bytes: 5_680_522_464,
    sha256: "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
  },
  CuratedModelSpec {
    id: "gemma-4-12b",
    label: "Gemma 4 12B",
    badge: "quality",
    file_name: "gemma-4-12b-it-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/gemma-4-12b-it-GGUF/resolve/main/gemma-4-12b-it-Q4_K_M.gguf",
    size_bytes: 7_121_861_440,
    sha256: "0a270ec9fe6b34f4a0d33992b6135117b484ebc4766ab76b51d4ae8c457e4c42",
  },
  CuratedModelSpec {
    id: "ministral-3-8b",
    label: "Ministral 3 8B",
    badge: "balanced",
    file_name: "Ministral-3-8B-Instruct-2512-Q4_K_M.gguf",
    url: "https://huggingface.co/mistralai/Ministral-3-8B-Instruct-2512-GGUF/resolve/main/Ministral-3-8B-Instruct-2512-Q4_K_M.gguf",
    size_bytes: 5_198_911_904,
    sha256: "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761",
  },
];

pub fn find_curated_model(id: &str) -> Option<&'static CuratedModelSpec> {
  CURATED_MODELS.iter().find(|m| m.id == id)
}

#[derive(Clone, Copy, Debug)]
struct ServerBinarySpec {
  archive_name: &'static str,
  url: &'static str,
  size_bytes: u64,
  sha256: &'static str,
  is_zip: bool,
  bin_name: &'static str,
}

fn current_server_spec() -> Option<ServerBinarySpec> {
  #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
  {
    Some(ServerBinarySpec {
      archive_name: "llama-b12931-bin-macos-arm64.tar.gz",
      url: "https://github.com/ggml-org/llama.cpp/releases/download/b12931/llama-b12931-bin-macos-arm64.tar.gz",
      size_bytes: 17_056_774,
      sha256: "7895967b0e1389f6e7b00c6e1cd4104adee1824a4b7f752e89a8e90656684696",
      is_zip: false,
      bin_name: "llama-server",
    })
  }
  #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
  {
    Some(ServerBinarySpec {
      archive_name: "llama-b12931-bin-macos-x64.tar.gz",
      url: "https://github.com/ggml-org/llama.cpp/releases/download/b12931/llama-b12931-bin-macos-x64.tar.gz",
      size_bytes: 12_769_237,
      sha256: "76d70f028c364da649f21c49a67ac9bffae10818635f68f59404e3f4fb27602b",
      is_zip: false,
      bin_name: "llama-server",
    })
  }
  #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
  {
    Some(ServerBinarySpec {
      archive_name: "llama-b12931-bin-ubuntu-x64.tar.gz",
      url: "https://github.com/ggml-org/llama.cpp/releases/download/b12931/llama-b12931-bin-ubuntu-x64.tar.gz",
      size_bytes: 23_727_716,
      sha256: "f4c0dab286fa2fa5a9ed515f19d518c05eaf819ff2b06a86844e71b66418a92f",
      is_zip: false,
      bin_name: "llama-server",
    })
  }
  #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
  {
    Some(ServerBinarySpec {
      archive_name: "llama-b12931-bin-ubuntu-arm64.tar.gz",
      url: "https://github.com/ggml-org/llama.cpp/releases/download/b12931/llama-b12931-bin-ubuntu-arm64.tar.gz",
      size_bytes: 19_269_648,
      sha256: "99b7e443902c326e4da46dd2470982eb8a5e29d1bda5877432482bead0862b7e",
      is_zip: false,
      bin_name: "llama-server",
    })
  }
  #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
  {
    Some(ServerBinarySpec {
      archive_name: "llama-b12931-bin-win-cpu-x64.zip",
      url: "https://github.com/ggml-org/llama.cpp/releases/download/b12931/llama-b12931-bin-win-cpu-x64.zip",
      size_bytes: 25_569_512,
      sha256: "721df5b2148d5a9a18df313943395253a9120c9fa94ff31ecf46072d17a1678e",
      is_zip: true,
      bin_name: "llama-server.exe",
    })
  }
  #[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "macos", target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
  )))]
  {
    None
  }
}

const MAX_CUSTOM_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024 * 1024;
const MAX_EXTRACT_BYTES: u64 = 1_500_000_000;
const FREE_SPACE_MARGIN: u64 = 512 * 1024 * 1024;
const HEALTH_TIMEOUT: Duration = Duration::from_secs(120);
const START_BACKOFF: Duration = Duration::from_secs(60);
const STDERR_TAIL_LINES: usize = 40;
const STDERR_TAIL_CHARS: usize = 2000;
const DEFAULT_MODEL_ID: &str = "qwen-3.5-4b";
const PIDFILE_NAME: &str = "server.json";
const CANCELLED: &str = "cancelled";
const SUPERSEDED: &str = "superseded";

fn is_benign_stop(error: &str) -> bool {
  error == CANCELLED || error == SUPERSEDED
}

fn start_still_wanted(model_id: &str, saved: Option<&str>, background: bool) -> bool {
  match saved {
    Some(saved) => saved == model_id,
    None => !background,
  }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
  m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmCatalogItem {
  pub id: String,
  pub label: String,
  pub badge: String,
  pub file_name: String,
  pub size_bytes: u64,
  pub installed: bool,
  pub installing: bool,
  pub custom: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmRuntimeStatus {
  pub state: String,
  pub supported: bool,
  pub binary_installed: bool,
  pub active_model_id: Option<String>,
  pub active_model_label: Option<String>,
  pub port: Option<u16>,
  pub last_error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProgressPayload {
  pub target: String,
  pub received: u64,
  pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessPhase {
  Stopped,
  Starting,
  Running,
  Error(String),
}

impl ProcessPhase {
  pub fn as_str(&self) -> &'static str {
    match self {
      Self::Stopped => "stopped",
      Self::Starting => "starting",
      Self::Running => "running",
      Self::Error(_) => "error",
    }
  }
}

struct RunningServer {
  child: Child,
  port: u16,
  model_id: String,
  model_label: String,
  api_key: Zeroizing<String>,
  stderr_tail: Arc<Mutex<VecDeque<String>>>,
  pidfile: PathBuf,
}

struct RuntimeInner {
  phase: ProcessPhase,
  running: Option<RunningServer>,
}

impl Default for RuntimeInner {
  fn default() -> Self {
    Self {
      phase: ProcessPhase::Stopped,
      running: None,
    }
  }
}

#[derive(Default)]
pub struct LlmRuntimeState {
  inner: Mutex<RuntimeInner>,
  download: Mutex<Option<(String, Arc<AtomicBool>)>>,
  binary_cancel: Mutex<Option<Arc<AtomicBool>>>,
  start_lock: tokio::sync::Mutex<()>,
  last_failure: Mutex<Option<Instant>>,
  lazy_pending: AtomicBool,
}

impl Drop for LlmRuntimeState {
  fn drop(&mut self) {
    self.stop_sync();
  }
}

fn tail_text(tail: &Mutex<VecDeque<String>>) -> String {
  let joined = lock(tail).iter().cloned().collect::<Vec<_>>().join("\n");
  let count = joined.chars().count();
  if count > STDERR_TAIL_CHARS {
    joined.chars().skip(count - STDERR_TAIL_CHARS).collect()
  } else {
    joined
  }
}

fn with_tail(message: &str, tail: &str) -> String {
  if tail.is_empty() {
    message.to_owned()
  } else {
    format!("{message}\n{tail}")
  }
}

fn kill_server(mut srv: RunningServer) {
  let _ = srv.child.kill();
  let _ = srv.child.wait();
  let _ = fs::remove_file(&srv.pidfile);
}

fn reap_exited(inner: &mut RuntimeInner) -> Option<String> {
  let srv = inner.running.as_mut()?;
  let status = srv.child.try_wait().ok().flatten()?;
  let message = with_tail(&format!("llama-server exited ({status})"), &tail_text(&srv.stderr_tail));
  if let Some(srv) = inner.running.take() {
    let _ = fs::remove_file(&srv.pidfile);
  }
  inner.phase = ProcessPhase::Error(message.clone());
  Some(message)
}

impl LlmRuntimeState {
  pub fn stop_sync(&self) {
    let mut inner = lock(&self.inner);
    if let Some(srv) = inner.running.take() {
      kill_server(srv);
    }
    inner.phase = ProcessPhase::Stopped;
  }

  pub fn cancel_and_stop(&self) {
    if let Some(cancel) = lock(&self.binary_cancel).as_ref() {
      cancel.store(true, Ordering::SeqCst);
    }
    self.stop_sync();
  }

  fn stop_unless_model(&self, model_id: &str) {
    let mut inner = lock(&self.inner);
    if inner.running.as_ref().is_some_and(|r| r.model_id != model_id) {
      if let Some(srv) = inner.running.take() {
        kill_server(srv);
      }
      inner.phase = ProcessPhase::Stopped;
    }
  }

  fn stop_if_port(&self, port: u16) {
    let mut inner = lock(&self.inner);
    if inner.running.as_ref().is_some_and(|r| r.port == port) {
      if let Some(srv) = inner.running.take() {
        kill_server(srv);
      }
    }
  }

  fn is_running_model(&self, model_id: &str) -> bool {
    let mut inner = lock(&self.inner);
    reap_exited(&mut inner);
    inner.phase == ProcessPhase::Running && inner.running.as_ref().is_some_and(|r| r.model_id == model_id)
  }

  fn poll_child(&self, port: u16) -> Result<(), String> {
    let mut inner = lock(&self.inner);
    if !inner.running.as_ref().is_some_and(|r| r.port == port) {
      return Err(match &inner.phase {
        ProcessPhase::Error(message) => message.clone(),
        _ => CANCELLED.to_owned(),
      });
    }
    match reap_exited(&mut inner) {
      Some(message) => Err(message),
      None => Ok(()),
    }
  }

  fn tail_for_port(&self, port: u16) -> String {
    let inner = lock(&self.inner);
    inner
      .running
      .as_ref()
      .filter(|r| r.port == port)
      .map(|r| tail_text(&r.stderr_tail))
      .unwrap_or_default()
  }

  fn mark_running(&self, port: u16) -> Result<(), String> {
    let mut inner = lock(&self.inner);
    if inner.running.as_ref().is_some_and(|r| r.port == port) {
      inner.phase = ProcessPhase::Running;
      Ok(())
    } else {
      Err(CANCELLED.to_owned())
    }
  }

  fn record_failure(&self, error: &str) {
    let benign = is_benign_stop(error);
    if !benign {
      *lock(&self.last_failure) = Some(Instant::now());
    }
    let mut inner = lock(&self.inner);
    if inner.running.is_none() {
      inner.phase = if benign {
        ProcessPhase::Stopped
      } else {
        ProcessPhase::Error(error.to_owned())
      };
    }
  }

  fn in_backoff(&self) -> bool {
    lock(&self.last_failure).is_some_and(|t| t.elapsed() < START_BACKOFF)
  }

  pub fn running_credentials(&self, model_id: &str) -> Option<(u16, Zeroizing<String>)> {
    let mut inner = lock(&self.inner);
    reap_exited(&mut inner);
    if inner.phase != ProcessPhase::Running {
      return None;
    }
    inner
      .running
      .as_ref()
      .filter(|r| r.model_id == model_id)
      .map(|r| (r.port, r.api_key.clone()))
  }

  pub fn status_snapshot(&self, app_data: &Path) -> LlmRuntimeStatus {
    let mut inner = lock(&self.inner);
    reap_exited(&mut inner);
    let last_error = match &inner.phase {
      ProcessPhase::Error(e) => Some(e.clone()),
      _ => None,
    };
    LlmRuntimeStatus {
      state: inner.phase.as_str().to_owned(),
      supported: current_server_spec().is_some(),
      binary_installed: is_server_binary_installed(app_data),
      active_model_id: inner.running.as_ref().map(|r| r.model_id.clone()),
      active_model_label: inner.running.as_ref().map(|r| r.model_label.clone()),
      port: inner.running.as_ref().map(|r| r.port),
      last_error,
    }
  }
}

pub fn llm_root_dir(app_data: &Path) -> PathBuf {
  app_data.join("llm")
}

pub fn llm_bin_dir(app_data: &Path) -> PathBuf {
  llm_root_dir(app_data).join("bin").join(LLAMA_CPP_RELEASE_TAG)
}

pub fn llm_models_dir(app_data: &Path) -> PathBuf {
  llm_root_dir(app_data).join("models")
}

pub fn custom_models_dir(app_data: &Path) -> PathBuf {
  llm_models_dir(app_data).join("custom")
}

pub fn curated_model_path(app_data: &Path, spec: &CuratedModelSpec) -> PathBuf {
  llm_models_dir(app_data).join(spec.file_name)
}

fn pidfile_path(app_data: &Path) -> PathBuf {
  llm_root_dir(app_data).join(PIDFILE_NAME)
}

pub fn server_binary_path(app_data: &Path) -> Option<PathBuf> {
  let spec = current_server_spec()?;
  Some(llm_bin_dir(app_data).join(spec.bin_name))
}

pub fn is_server_binary_installed(app_data: &Path) -> bool {
  server_binary_path(app_data)
    .map(|p| fs::metadata(p).map(|m| m.is_file() && m.len() > 0).unwrap_or(false))
    .unwrap_or(false)
}

pub fn is_curated_model_installed(app_data: &Path, spec: &CuratedModelSpec) -> bool {
  fs::metadata(curated_model_path(app_data, spec))
    .map(|m| m.is_file() && m.len() == spec.size_bytes)
    .unwrap_or(false)
}

pub fn validate_custom_gguf_url(raw: &str) -> Result<Url, String> {
  let trimmed = raw.trim();
  if trimmed.is_empty() {
    return Err("HuggingFace GGUF URL is empty".to_owned());
  }
  if trimmed.split('/').any(|s| s == "." || s == "..") || trimmed.to_ascii_lowercase().contains("%2e") {
    return Err("URL path contains forbidden traversal segments".to_owned());
  }
  let url = Url::parse(trimmed).map_err(|e| format!("invalid URL: {e}"))?;
  if url.scheme() != "https" {
    return Err("only https://huggingface.co/ URLs are allowed".to_owned());
  }
  if !url.username().is_empty() || url.password().is_some() {
    return Err("URL must not contain credentials".to_owned());
  }
  let host = url
    .host_str()
    .map(|h| h.to_ascii_lowercase())
    .unwrap_or_default();
  if host != "huggingface.co" {
    return Err("only https://huggingface.co/ URLs are allowed".to_owned());
  }
  if url.query().is_some() || url.fragment().is_some() {
    return Err("URL must not contain query parameters or fragments".to_owned());
  }
  let path = url.path();
  if path.contains("..") || path.contains('\\') || path.contains('\0') {
    return Err("URL path contains forbidden traversal segments".to_owned());
  }
  let lower = path.to_ascii_lowercase();
  if !lower.ends_with(".gguf") {
    return Err("URL must point to a .gguf file".to_owned());
  }
  let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
  if segments.len() < 4 {
    return Err("URL must be a direct HuggingFace model file link".to_owned());
  }
  Ok(url)
}

pub fn validate_local_gguf_path(raw: &str) -> Result<PathBuf, String> {
  let trimmed = raw.trim();
  if trimmed.is_empty() {
    return Err("local GGUF path is empty".to_owned());
  }
  if trimmed.contains('\0') {
    return Err("invalid path".to_owned());
  }
  let path = PathBuf::from(trimmed);
  if !path.is_absolute() {
    return Err("local GGUF path must be absolute".to_owned());
  }
  for comp in path.components() {
    if matches!(comp, Component::ParentDir) {
      return Err("path traversal ('..') is not allowed".to_owned());
    }
  }
  let is_gguf = path
    .extension()
    .and_then(|e| e.to_str())
    .is_some_and(|e| e.eq_ignore_ascii_case("gguf"));
  if !is_gguf {
    return Err("file must have a .gguf extension".to_owned());
  }
  Ok(path)
}

fn is_safe_gguf_file_name(name: &str) -> bool {
  !name.is_empty()
    && name.len() <= 255
    && !name.starts_with('.')
    && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    && name.to_ascii_lowercase().ends_with(".gguf")
}

fn sanitize_gguf_filename(url: &Url) -> Result<String, String> {
  let raw_name = url
    .path_segments()
    .and_then(|mut s| s.next_back())
    .ok_or_else(|| "URL has no file name".to_owned())?;
  let clean: String = raw_name
    .chars()
    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    .collect();
  if !is_safe_gguf_file_name(&clean) {
    return Err("invalid .gguf file name in URL".to_owned());
  }
  Ok(clean)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedModel {
  pub id: String,
  pub label: String,
  pub path: PathBuf,
}

fn resolve_local_gguf(raw: &str) -> Result<ResolvedModel, String> {
  let path = validate_local_gguf_path(raw)?;
  let canonical = fs::canonicalize(&path).map_err(|_| "custom .gguf file does not exist".to_owned())?;
  let is_gguf = canonical
    .extension()
    .and_then(|e| e.to_str())
    .is_some_and(|e| e.eq_ignore_ascii_case("gguf"));
  if !canonical.is_file() || !is_gguf {
    return Err("custom .gguf file does not exist".to_owned());
  }
  let label = canonical
    .file_name()
    .and_then(|n| n.to_str())
    .unwrap_or("Custom GGUF")
    .to_owned();
  Ok(ResolvedModel {
    id: format!("file:{}", canonical.to_string_lossy()),
    label,
    path: canonical,
  })
}

pub fn resolve_model(
  app_data: &Path,
  model_id: Option<&str>,
  custom_path: Option<&str>,
) -> Result<ResolvedModel, String> {
  if let Some(raw_path) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
    return resolve_local_gguf(raw_path);
  }
  let id = model_id
    .map(str::trim)
    .filter(|s| !s.is_empty())
    .unwrap_or(DEFAULT_MODEL_ID);
  if let Some(name) = id.strip_prefix("custom:") {
    if !is_safe_gguf_file_name(name) {
      return Err("invalid custom model name".to_owned());
    }
    let path = custom_models_dir(app_data).join(name);
    if !path.is_file() {
      return Err(format!("{name} is not downloaded yet"));
    }
    return Ok(ResolvedModel {
      id: format!("custom:{name}"),
      label: name.to_owned(),
      path,
    });
  }
  if let Some(raw) = id.strip_prefix("file:") {
    return resolve_local_gguf(raw);
  }
  let spec = find_curated_model(id).ok_or_else(|| format!("unknown local LLM model: {id}"))?;
  if !is_curated_model_installed(app_data, spec) {
    return Err(format!("{} is not downloaded yet", spec.label));
  }
  Ok(ResolvedModel {
    id: spec.id.to_owned(),
    label: spec.label.to_owned(),
    path: curated_model_path(app_data, spec),
  })
}

fn list_custom_models(app_data: &Path) -> Vec<(String, u64)> {
  let Ok(entries) = fs::read_dir(custom_models_dir(app_data)) else {
    return Vec::new();
  };
  let mut out: Vec<(String, u64)> = entries
    .flatten()
    .filter_map(|e| {
      let name = e.file_name().into_string().ok()?;
      let meta = e.metadata().ok()?;
      (meta.is_file() && is_safe_gguf_file_name(&name)).then_some((name, meta.len()))
    })
    .collect();
  out.sort();
  out
}

pub(crate) fn allowed_download_redirect(url: &Url, allow_github: bool) -> bool {
  if url.scheme() != "https" {
    return false;
  }
  if !url.username().is_empty() || url.password().is_some() {
    return false;
  }
  url.host_str().is_some_and(|h| {
    let h = h.to_ascii_lowercase();
    let hf = h == "huggingface.co" || h.ends_with(".huggingface.co") || h.ends_with(".hf.co");
    let gh = allow_github
      && (h == "github.com"
        || h.ends_with(".githubusercontent.com")
        || h == "objects.githubusercontent.com"
        || h == "release-assets.githubusercontent.com");
    hf || gh
  })
}

fn build_download_client(allow_github: bool) -> Result<reqwest::Client, String> {
  if rustls::crypto::CryptoProvider::get_default().is_none() {
    let _ = rustls::crypto::ring::default_provider().install_default();
  }
  reqwest::Client::builder()
    .https_only(true)
    .connect_timeout(Duration::from_secs(15))
    .read_timeout(Duration::from_secs(60))
    .user_agent("TMGR-desktop-llm-runtime")
    .redirect(reqwest::redirect::Policy::custom(move |attempt| {
      if attempt.previous().len() < 8 && allowed_download_redirect(attempt.url(), allow_github) {
        attempt.follow()
      } else {
        attempt.stop()
      }
    }))
    .build()
    .map_err(|e| e.to_string())
}

fn hex(digest: &[u8]) -> String {
  digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
  use std::os::unix::fs::PermissionsExt;
  fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), String> {
  Ok(())
}

#[cfg(unix)]
fn free_space(path: &Path) -> Option<u64> {
  use std::os::unix::ffi::OsStrExt;
  let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
  let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
  let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
  (rc == 0).then(|| (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
fn free_space(_path: &Path) -> Option<u64> {
  None
}

pub(crate) fn check_download_size(
  content_length: Option<u64>,
  expected_size: Option<u64>,
  max_bytes: u64,
) -> Result<(), String> {
  if let (Some(len), Some(expected)) = (content_length, expected_size) {
    if len != expected {
      return Err("server reports an unexpected file size".to_owned());
    }
  }
  if content_length.is_some_and(|len| len > max_bytes) {
    return Err("file is larger than the allowed download limit".to_owned());
  }
  Ok(())
}

pub(crate) fn check_free_space(free: Option<u64>, needed: u64) -> Result<(), String> {
  match free {
    Some(free) if free < needed.saturating_add(FREE_SPACE_MARGIN) => Err(format!(
      "not enough free disk space: about {} MB needed",
      needed.saturating_add(FREE_SPACE_MARGIN) / (1024 * 1024)
    )),
    _ => Ok(()),
  }
}

pub(crate) fn verify_download(
  written: u64,
  expected_size: Option<u64>,
  digest_hex: &str,
  expected_sha256: Option<&str>,
) -> Result<(), String> {
  if expected_size.is_some_and(|expected| written != expected) {
    return Err("downloaded file size mismatch".to_owned());
  }
  if expected_sha256.is_some_and(|expected| !digest_hex.eq_ignore_ascii_case(expected)) {
    return Err("downloaded file failed SHA-256 integrity check".to_owned());
  }
  Ok(())
}

struct DownloadLimits<'a> {
  expected_size: Option<u64>,
  expected_sha256: Option<&'a str>,
  max_bytes: u64,
}

async fn download_file_verified(
  client: &reqwest::Client,
  url: &str,
  dest: &Path,
  limits: &DownloadLimits<'_>,
  cancel: &AtomicBool,
  progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<(), String> {
  let DownloadLimits {
    expected_size,
    expected_sha256,
    max_bytes,
  } = *limits;
  let parent = dest.parent().ok_or_else(|| "invalid download destination".to_owned())?;
  fs::create_dir_all(parent).map_err(|e| e.to_string())?;
  let part = dest.with_extension("part");
  let _ = fs::remove_file(&part);
  let mut response = client
    .get(url)
    .send()
    .await
    .map_err(|e| e.to_string())?
    .error_for_status()
    .map_err(|e| e.to_string())?;
  let content_length = response.content_length();
  check_download_size(content_length, expected_size, max_bytes)?;
  let needed = expected_size.or(content_length).unwrap_or(0);
  check_free_space(free_space(parent), needed)?;
  let total = needed;
  progress(0, total);
  let limit = expected_size.unwrap_or(max_bytes);
  let mut out = fs::File::create(&part).map_err(|e| e.to_string())?;
  let mut hasher = Sha256::new();
  let mut written = 0u64;
  let result: Result<(), String> = async {
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
      if cancel.load(Ordering::SeqCst) {
        return Err(CANCELLED.to_owned());
      }
      written += chunk.len() as u64;
      if written > limit {
        return Err("downloaded file is larger than expected".to_owned());
      }
      hasher.update(&chunk);
      out.write_all(&chunk).map_err(|e| e.to_string())?;
      progress(written, total.max(written));
    }
    out.flush().map_err(|e| e.to_string())?;
    out.sync_all().map_err(|e| e.to_string())?;
    verify_download(written, expected_size, &hex(&hasher.finalize()), expected_sha256)
  }
  .await;
  if let Err(e) = result {
    let _ = fs::remove_file(&part);
    return Err(e);
  }
  fs::rename(&part, dest).map_err(|e| {
    let _ = fs::remove_file(&part);
    e.to_string()
  })?;
  Ok(())
}

fn checked_entry_path(raw: &Path) -> Result<Option<PathBuf>, String> {
  let mut parts = Vec::new();
  for comp in raw.components() {
    match comp {
      Component::Normal(p) => parts.push(p.to_os_string()),
      Component::CurDir => {}
      _ => return Err(format!("unsafe path in archive: {}", raw.display())),
    }
  }
  if parts.len() > 1 {
    parts.remove(0);
  }
  if parts.is_empty() {
    return Ok(None);
  }
  Ok(Some(parts.iter().collect()))
}

fn symlink_target_is_safe(target: &Path) -> bool {
  !target.as_os_str().is_empty()
    && target
      .components()
      .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

#[cfg(unix)]
fn make_symlink(target: &Path, link: &Path) -> Result<(), String> {
  std::os::unix::fs::symlink(target, link).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn make_symlink(_target: &Path, _link: &Path) -> Result<(), String> {
  Err("symlinks in the archive are not supported on this platform".to_owned())
}

fn write_capped<R: Read>(reader: &mut R, out: &Path, mode: u32, total: &mut u64, limit: u64) -> Result<(), String> {
  if let Some(parent) = out.parent() {
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
  }
  let mut file = fs::OpenOptions::new()
    .write(true)
    .create_new(true)
    .open(out)
    .map_err(|e| format!("cannot extract {}: {e}", out.display()))?;
  let remaining = limit.saturating_sub(*total);
  let copied = std::io::copy(&mut reader.by_ref().take(remaining + 1), &mut file).map_err(|e| e.to_string())?;
  *total += copied;
  if *total > limit {
    return Err("archive is larger than the allowed size".to_owned());
  }
  drop(file);
  set_mode(out, if mode & 0o111 != 0 { 0o700 } else { 0o600 })
}

fn extract_into(archive_path: &Path, staging: &Path, is_zip: bool, limit: u64) -> Result<(), String> {
  let mut total = 0u64;
  let file = fs::File::open(archive_path).map_err(|e| e.to_string())?;
  if is_zip {
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
      let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
      if entry.is_dir() {
        continue;
      }
      let name = entry
        .enclosed_name()
        .and_then(|p| p.file_name().map(|n| n.to_os_string()))
        .ok_or_else(|| "unsafe path in archive".to_owned())?;
      write_capped(&mut entry, &staging.join(name), 0o700, &mut total, limit)?;
    }
    return Ok(());
  }
  let mut archive = tar::Archive::new(GzDecoder::new(file));
  for entry in archive.entries().map_err(|e| e.to_string())? {
    let mut entry = entry.map_err(|e| e.to_string())?;
    let kind = entry.header().entry_type();
    let raw = entry.path().map_err(|e| e.to_string())?.into_owned();
    let Some(rel) = checked_entry_path(&raw)? else {
      continue;
    };
    let out = staging.join(&rel);
    if kind.is_file() {
      let mode = entry.header().mode().unwrap_or(0o644);
      write_capped(&mut entry, &out, mode, &mut total, limit)?;
    } else if kind.is_symlink() {
      let target = entry
        .link_name()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "symlink without a target in archive".to_owned())?
        .into_owned();
      if !symlink_target_is_safe(&target) {
        return Err(format!("unsafe symlink target in archive: {}", target.display()));
      }
      if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
      }
      make_symlink(&target, &out)?;
    }
  }
  Ok(())
}

fn extract_server_archive(archive_path: &Path, bin_dir: &Path, bin_name: &str, is_zip: bool) -> Result<(), String> {
  extract_server_archive_limited(archive_path, bin_dir, bin_name, is_zip, MAX_EXTRACT_BYTES)
}

fn extract_server_archive_limited(
  archive_path: &Path,
  bin_dir: &Path,
  bin_name: &str,
  is_zip: bool,
  limit: u64,
) -> Result<(), String> {
  let staging = bin_dir.with_extension("part");
  let _ = fs::remove_dir_all(&staging);
  fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
  set_mode(&staging, 0o700)?;
  let result = extract_into(archive_path, &staging, is_zip, limit).and_then(|()| {
    let bin = staging.join(bin_name);
    if bin.is_file() {
      set_mode(&bin, 0o700)
    } else {
      Err(format!("{bin_name} not found in llama.cpp archive"))
    }
  });
  if let Err(e) = result {
    let _ = fs::remove_dir_all(&staging);
    return Err(e);
  }
  if let Some(parent) = bin_dir.parent() {
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    set_mode(parent, 0o700)?;
  }
  let _ = fs::remove_dir_all(bin_dir);
  fs::rename(&staging, bin_dir).map_err(|e| {
    let _ = fs::remove_dir_all(&staging);
    e.to_string()
  })?;
  set_mode(bin_dir, 0o700)
}

fn progress_emitter<R: Runtime>(app: &AppHandle<R>, target: String) -> impl Fn(u64, u64) + Sync {
  let last_percent = AtomicU64::new(u64::MAX);
  let emitter = app.clone();
  move |received, total| {
    let percent = (received * 100).checked_div(total).unwrap_or(0);
    if last_percent.swap(percent, Ordering::Relaxed) != percent {
      emit_to_manager_windows(
        &emitter,
        LLM_PROGRESS_EVENT,
        LlmProgressPayload {
          target: target.clone(),
          received,
          total,
        },
      );
    }
  }
}

pub async fn ensure_server_binary<R: Runtime>(
  app: &AppHandle<R>,
  app_data: &Path,
  cancel: &AtomicBool,
) -> Result<PathBuf, String> {
  let spec = current_server_spec()
    .ok_or_else(|| "built-in llama-server is not supported on this platform".to_owned())?;
  let bin_dir = llm_bin_dir(app_data);
  let bin_path = bin_dir.join(spec.bin_name);
  if bin_path.is_file() {
    return Ok(bin_path);
  }
  let client = build_download_client(true)?;
  let archive_path = llm_root_dir(app_data).join(spec.archive_name);
  download_file_verified(
    &client,
    spec.url,
    &archive_path,
    &DownloadLimits {
      expected_size: Some(spec.size_bytes),
      expected_sha256: Some(spec.sha256),
      max_bytes: spec.size_bytes,
    },
    cancel,
    &progress_emitter(app, "llama-server".to_owned()),
  )
  .await?;
  let extract_res = tauri::async_runtime::spawn_blocking({
    let archive_path = archive_path.clone();
    move || extract_server_archive(&archive_path, &bin_dir, spec.bin_name, spec.is_zip)
  })
  .await
  .map_err(|e| e.to_string())
  .and_then(|r| r);
  let _ = fs::remove_file(&archive_path);
  extract_res?;
  Ok(bin_path)
}

fn pick_ephemeral_port() -> Result<u16, String> {
  let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("failed to allocate port: {e}"))?;
  let port = listener
    .local_addr()
    .map_err(|e| format!("failed to read port: {e}"))?
    .port();
  drop(listener);
  Ok(port)
}

fn random_api_key() -> Result<Zeroizing<String>, String> {
  let mut bytes = [0u8; 32];
  getrandom::fill(&mut bytes).map_err(|e| format!("random source unavailable: {e}"))?;
  Ok(Zeroizing::new(hex(&bytes)))
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
struct PidRecord {
  pid: u32,
  port: u16,
  exe: String,
}

fn write_pidfile(path: &Path, record: &PidRecord) -> Result<(), String> {
  let bytes = serde_json::to_vec(record).map_err(|e| e.to_string())?;
  fs::write(path, bytes).map_err(|e| e.to_string())
}

fn is_managed_exe(actual: &Path, managed: &Path) -> bool {
  let actual = fs::canonicalize(actual).unwrap_or_else(|_| actual.to_path_buf());
  actual == managed
}

#[cfg(target_os = "macos")]
fn process_exe_path(pid: u32) -> Option<PathBuf> {
  use std::os::unix::ffi::OsStringExt;
  let mut buf = vec![0u8; 4096];
  let len = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
  if len <= 0 {
    return None;
  }
  buf.truncate(len as usize);
  Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

#[cfg(target_os = "linux")]
fn process_exe_path(pid: u32) -> Option<PathBuf> {
  fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn process_exe_path(_pid: u32) -> Option<PathBuf> {
  None
}

#[cfg(unix)]
fn kill_pid(pid: u32) {
  if pid > 1 {
    unsafe {
      libc::kill(pid as i32, libc::SIGKILL);
    }
  }
}

#[cfg(not(unix))]
fn kill_pid(_pid: u32) {}

pub fn reap_stale_server(app_data: &Path) {
  let path = pidfile_path(app_data);
  let Ok(bytes) = fs::read(&path) else {
    return;
  };
  let _ = fs::remove_file(&path);
  let Ok(record) = serde_json::from_slice::<PidRecord>(&bytes) else {
    return;
  };
  let Some(managed) = server_binary_path(app_data).and_then(|p| fs::canonicalize(p).ok()) else {
    return;
  };
  if process_exe_path(record.pid).is_some_and(|exe| is_managed_exe(&exe, &managed)) {
    kill_pid(record.pid);
  }
}

fn spawn_stderr_drain(stderr: std::process::ChildStderr) -> Arc<Mutex<VecDeque<String>>> {
  let tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL_LINES)));
  let sink = tail.clone();
  std::thread::spawn(move || {
    for line in BufReader::new(stderr).lines() {
      let Ok(line) = line else { break };
      let mut buf = lock(&sink);
      if buf.len() >= STDERR_TAIL_LINES {
        buf.pop_front();
      }
      buf.push_back(line.chars().take(300).collect());
    }
  });
  tail
}

async fn wait_for_health(state: &LlmRuntimeState, port: u16, timeout: Duration) -> Result<(), String> {
  let client = reqwest::Client::builder()
    .timeout(Duration::from_secs(2))
    .no_proxy()
    .build()
    .map_err(|e| e.to_string())?;
  let url = format!("http://127.0.0.1:{port}/health");
  let deadline = Instant::now() + timeout;
  loop {
    state.poll_child(port)?;
    if let Ok(resp) = client.get(&url).send().await {
      if resp.status().is_success() {
        return Ok(());
      }
    }
    if Instant::now() >= deadline {
      return Err(with_tail(
        "llama-server did not become healthy in time",
        &state.tail_for_port(port),
      ));
    }
    tokio::time::sleep(Duration::from_millis(250)).await;
  }
}

async fn warm_up(port: u16, api_key: Zeroizing<String>) {
  let Ok(client) = reqwest::Client::builder()
    .timeout(Duration::from_secs(60))
    .no_proxy()
    .build()
  else {
    return;
  };
  let body = serde_json::json!({
    "messages": [{ "role": "user", "content": "ok" }],
    "max_tokens": 1,
    "temperature": 0
  });
  let Ok(bytes) = serde_json::to_vec(&body) else {
    return;
  };
  let _ = client
    .post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
    .header(reqwest::header::CONTENT_TYPE, "application/json")
    .bearer_auth(api_key.as_str())
    .body(bytes)
    .send()
    .await;
}

fn build_server_command(bin_path: &Path, model_path: &Path, port: u16, api_key: &str) -> Command {
  let mut cmd = Command::new(bin_path);
  cmd
    .arg("--model")
    .arg(model_path)
    .arg("--host")
    .arg("127.0.0.1")
    .arg("--port")
    .arg(port.to_string())
    .arg("--ctx-size")
    .arg("4096")
    .arg("--parallel")
    .arg("1")
    .arg("--n-gpu-layers")
    .arg("auto")
    .arg("--reasoning")
    .arg("off")
    .arg("--no-webui")
    .env("LLAMA_API_KEY", api_key)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped());
  for (name, _) in std::env::vars_os() {
    if name.to_string_lossy().starts_with("LLAMA_") && name != "LLAMA_API_KEY" {
      cmd.env_remove(name);
    }
  }
  if let Some(parent) = bin_path.parent() {
    cmd.current_dir(parent);
  }
  #[cfg(unix)]
  {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
  }
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
  }
  cmd
}

fn saved_builtin_model<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
  let settings = cloud::load_settings(app).ok()?;
  Some(settings.llm.builtin_model).filter(|m| settings.llm.enabled && !m.is_empty())
}

fn canonical_model_id(app_data: &Path, raw: &str) -> String {
  resolve_model(app_data, Some(raw), None)
    .map(|m| m.id)
    .unwrap_or_else(|_| raw.to_owned())
}

fn start_allowed<R: Runtime>(app: &AppHandle<R>, app_data: &Path, model_id: &str, background: bool) -> bool {
  let saved = saved_builtin_model(app).map(|raw| canonical_model_id(app_data, &raw));
  start_still_wanted(model_id, saved.as_deref(), background)
}

async fn start_locked<R: Runtime>(
  app: &AppHandle<R>,
  state: &LlmRuntimeState,
  app_data: &Path,
  model: &ResolvedModel,
  background: bool,
) -> Result<LlmRuntimeStatus, String> {
  if !start_allowed(app, app_data, &model.id, background) {
    return Err(SUPERSEDED.to_owned());
  }
  if state.is_running_model(&model.id) {
    return Ok(state.status_snapshot(app_data));
  }
  if background && !is_server_binary_installed(app_data) {
    return Err(SUPERSEDED.to_owned());
  }
  state.stop_sync();
  lock(&state.inner).phase = ProcessPhase::Starting;

  let cancel = Arc::new(AtomicBool::new(false));
  *lock(&state.binary_cancel) = Some(cancel.clone());
  let bin_path = ensure_server_binary(app, app_data, &cancel).await;
  *lock(&state.binary_cancel) = None;
  let bin_path = bin_path?;
  if cancel.load(Ordering::SeqCst) {
    return Err(CANCELLED.to_owned());
  }
  if !start_allowed(app, app_data, &model.id, background) {
    return Err(SUPERSEDED.to_owned());
  }

  let port = pick_ephemeral_port()?;
  let api_key = random_api_key()?;
  let mut child = build_server_command(&bin_path, &model.path, port, &api_key)
    .spawn()
    .map_err(|e| format!("failed to start llama-server: {e}"))?;
  let stderr_tail = match child.stderr.take() {
    Some(stderr) => spawn_stderr_drain(stderr),
    None => Arc::new(Mutex::new(VecDeque::new())),
  };
  let pidfile = pidfile_path(app_data);
  let record = PidRecord {
    pid: child.id(),
    port,
    exe: bin_path.to_string_lossy().into_owned(),
  };
  if let Err(e) = write_pidfile(&pidfile, &record) {
    log::warn!("[llm] cannot write pidfile: {e}");
  }
  lock(&state.inner).running = Some(RunningServer {
    child,
    port,
    model_id: model.id.clone(),
    model_label: model.label.clone(),
    api_key: api_key.clone(),
    stderr_tail,
    pidfile,
  });

  let health = wait_for_health(state, port, HEALTH_TIMEOUT).await;
  match health.and_then(|()| state.mark_running(port)) {
    Ok(()) => {
      tauri::async_runtime::spawn(warm_up(port, api_key));
      Ok(state.status_snapshot(app_data))
    }
    Err(err) => {
      state.stop_if_port(port);
      Err(err)
    }
  }
}

pub async fn start_managed_server<R: Runtime>(
  app: &AppHandle<R>,
  model_id: Option<&str>,
  custom_path: Option<&str>,
) -> Result<LlmRuntimeStatus, String> {
  start_managed_server_inner(app, model_id, custom_path, false).await
}

async fn start_managed_server_inner<R: Runtime>(
  app: &AppHandle<R>,
  model_id: Option<&str>,
  custom_path: Option<&str>,
  background: bool,
) -> Result<LlmRuntimeStatus, String> {
  let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
  let mut model = resolve_model(&app_data, model_id, custom_path)?;
  let state = app.state::<LlmRuntimeState>();
  let lifecycle = state.start_lock.lock().await;
  if background {
    model = resolve_model(&app_data, model_id, custom_path)?;
  }
  let result = start_locked(app, &state, &app_data, &model, background).await;
  if let Err(e) = &result {
    state.record_failure(e);
  }
  drop(lifecycle);
  if matches!(&result, Err(e) if e == SUPERSEDED) {
    if let Some(saved) = saved_builtin_model(app) {
      if canonical_model_id(&app_data, &saved) != model.id {
        start_in_background_if_installed(app, &saved, false);
      }
    }
  }
  result
}

fn spawn_background_start<R: Runtime>(app: &AppHandle<R>, model: String, respect_backoff: bool) {
  let state = app.state::<LlmRuntimeState>();
  if respect_backoff && state.in_backoff() {
    return;
  }
  if respect_backoff {
    if state.lazy_pending.swap(true, Ordering::SeqCst) {
      return;
    }
  } else {
    *lock(&state.last_failure) = None;
  }
  let app = app.clone();
  tauri::async_runtime::spawn(async move {
    if let Err(e) = start_managed_server_inner(&app, Some(&model), None, true).await {
      log::warn!("[llm] background start failed: {e}");
    }
    if respect_backoff {
      app.state::<LlmRuntimeState>().lazy_pending.store(false, Ordering::SeqCst);
    }
  });
}

pub fn start_in_background_if_installed<R: Runtime>(app: &AppHandle<R>, model: &str, respect_backoff: bool) {
  let Ok(app_data) = app.path().app_data_dir() else {
    return;
  };
  if is_server_binary_installed(&app_data) && resolve_model(&app_data, Some(model), None).is_ok() {
    spawn_background_start(app, model.to_owned(), respect_backoff);
  }
}

pub fn apply_voice_llm_target<R: Runtime>(app: &AppHandle<R>, target: Option<&str>) {
  let Some(state) = app.try_state::<LlmRuntimeState>() else {
    return;
  };
  let Some(model) = target else {
    state.cancel_and_stop();
    return;
  };
  let installed = app
    .path()
    .app_data_dir()
    .ok()
    .filter(|d| is_server_binary_installed(d))
    .and_then(|d| resolve_model(&d, Some(model), None).ok());
  match installed {
    Some(resolved) => {
      state.stop_unless_model(&resolved.id);
      start_in_background_if_installed(app, model, false);
    }
    None => state.cancel_and_stop(),
  }
}

pub fn running_credentials<R: Runtime>(app: &AppHandle<R>, configured_model: &str) -> Option<(String, Zeroizing<String>)> {
  let app_data = app.path().app_data_dir().ok()?;
  let model_id = canonical_model_id(&app_data, configured_model);
  let (port, key) = app.try_state::<LlmRuntimeState>()?.running_credentials(&model_id)?;
  Some((format!("http://127.0.0.1:{port}/v1"), key))
}

pub fn setup<R: Runtime>(app: &AppHandle<R>) {
  if let Ok(app_data) = app.path().app_data_dir() {
    reap_stale_server(&app_data);
  }
  if let Ok(settings) = cloud::load_settings(app) {
    if settings.llm.enabled && !settings.llm.builtin_model.is_empty() {
      start_in_background_if_installed(app, &settings.llm.builtin_model, false);
    }
  }
}

pub fn stop_on_exit<R: Runtime>(app: &AppHandle<R>) {
  if let Some(state) = app.try_state::<LlmRuntimeState>() {
    state.stop_sync();
  }
}

#[tauri::command]
pub async fn manager_llm_catalog<R: Runtime>(app: AppHandle<R>) -> Result<Vec<LlmCatalogItem>, String> {
  let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
  let active_download = lock(&app.state::<LlmRuntimeState>().download)
    .as_ref()
    .map(|(id, _)| id.clone());
  let mut items: Vec<LlmCatalogItem> = CURATED_MODELS
    .iter()
    .map(|spec| LlmCatalogItem {
      id: spec.id.to_owned(),
      label: spec.label.to_owned(),
      badge: spec.badge.to_owned(),
      file_name: spec.file_name.to_owned(),
      size_bytes: spec.size_bytes,
      installed: is_curated_model_installed(&app_data, spec),
      installing: active_download.as_deref() == Some(spec.id),
      custom: false,
    })
    .collect();
  for (name, size) in list_custom_models(&app_data) {
    let id = format!("custom:{name}");
    items.push(LlmCatalogItem {
      installing: active_download.as_deref() == Some(id.as_str()),
      id,
      label: name.clone(),
      badge: "custom".to_owned(),
      file_name: name,
      size_bytes: size,
      installed: true,
      custom: true,
    });
  }
  Ok(items)
}

#[tauri::command]
pub async fn manager_llm_download<R: Runtime>(
  app: AppHandle<R>,
  model_id: Option<String>,
  custom_url: Option<String>,
) -> Result<String, String> {
  let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
  let (target_id, url, dest, expected_size, expected_sha, max_bytes) =
    if let Some(custom_url) = custom_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
      let parsed = validate_custom_gguf_url(custom_url)?;
      let filename = sanitize_gguf_filename(&parsed)?;
      let dest = custom_models_dir(&app_data).join(&filename);
      (
        format!("custom:{filename}"),
        parsed.to_string(),
        dest,
        None,
        None,
        MAX_CUSTOM_DOWNLOAD_BYTES,
      )
    } else {
      let id = model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing modelId or customUrl".to_owned())?;
      let spec = find_curated_model(id).ok_or_else(|| format!("unknown local LLM model: {id}"))?;
      (
        spec.id.to_owned(),
        spec.url.to_owned(),
        curated_model_path(&app_data, spec),
        Some(spec.size_bytes),
        Some(spec.sha256),
        spec.size_bytes,
      )
    };

  let client = build_download_client(false)?;
  let cancel = Arc::new(AtomicBool::new(false));
  {
    let state = app.state::<LlmRuntimeState>();
    let mut slot = lock(&state.download);
    if slot.is_some() {
      return Err("a local LLM model is already being downloaded".to_owned());
    }
    *slot = Some((target_id.clone(), cancel.clone()));
  }

  let res = download_file_verified(
    &client,
    &url,
    &dest,
    &DownloadLimits {
      expected_size,
      expected_sha256: expected_sha,
      max_bytes,
    },
    &cancel,
    &progress_emitter(&app, target_id),
  )
  .await;

  *lock(&app.state::<LlmRuntimeState>().download) = None;
  res?;
  Ok(dest.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn manager_llm_cancel_download<R: Runtime>(app: AppHandle<R>) {
  let state = app.state::<LlmRuntimeState>();
  if let Some((_, cancel)) = lock(&state.download).as_ref() {
    cancel.store(true, Ordering::SeqCst);
  }
  if let Some(cancel) = lock(&state.binary_cancel).as_ref() {
    cancel.store(true, Ordering::SeqCst);
  };
}

#[tauri::command]
pub async fn manager_llm_remove<R: Runtime>(app: AppHandle<R>, model_id: String) -> Result<(), String> {
  let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
  let id = model_id.trim();
  let (target_id, path) = if let Some(name) = id.strip_prefix("custom:") {
    if !is_safe_gguf_file_name(name) {
      return Err("invalid custom model name".to_owned());
    }
    (format!("custom:{name}"), custom_models_dir(&app_data).join(name))
  } else {
    let spec = find_curated_model(id).ok_or_else(|| format!("unknown local LLM model: {model_id}"))?;
    (spec.id.to_owned(), curated_model_path(&app_data, spec))
  };
  let state = app.state::<LlmRuntimeState>();
  if lock(&state.download)
    .as_ref()
    .is_some_and(|(active, _)| *active == target_id)
  {
    return Err("model is currently being downloaded".to_owned());
  }
  let running_this = lock(&state.inner)
    .running
    .as_ref()
    .is_some_and(|r| r.model_id == target_id);
  if running_this {
    state.stop_sync();
  }
  let _ = fs::remove_file(path.with_extension("part"));
  match fs::remove_file(&path) {
    Ok(()) => Ok(()),
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
    Err(e) => Err(e.to_string()),
  }
}

#[tauri::command]
pub async fn manager_llm_status<R: Runtime>(app: AppHandle<R>) -> Result<LlmRuntimeStatus, String> {
  let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
  Ok(app.state::<LlmRuntimeState>().status_snapshot(&app_data))
}

#[tauri::command]
pub async fn manager_llm_start<R: Runtime>(
  app: AppHandle<R>,
  model_id: Option<String>,
  custom_path: Option<String>,
) -> Result<LlmRuntimeStatus, String> {
  start_managed_server(&app, model_id.as_deref(), custom_path.as_deref()).await
}

#[tauri::command]
pub async fn manager_llm_stop<R: Runtime>(app: AppHandle<R>) -> Result<LlmRuntimeStatus, String> {
  let app_data = app.path().app_data_dir().map_err(|e| e.to_string())?;
  let state = app.state::<LlmRuntimeState>();
  state.cancel_and_stop();
  Ok(state.status_snapshot(&app_data))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn tar_gz_with(path: &Path, build: impl FnOnce(&mut tar::Builder<flate2::write::GzEncoder<fs::File>>)) {
    let file = fs::File::create(path).unwrap();
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::fast()));
    build(&mut builder);
    builder.into_inner().unwrap().finish().unwrap();
  }

  fn append_raw(
    builder: &mut tar::Builder<flate2::write::GzEncoder<fs::File>>,
    name: &str,
    kind: tar::EntryType,
    link: &str,
    data: &[u8],
  ) {
    let mut header = tar::Header::new_old();
    {
      let old = header.as_old_mut();
      old.name[..name.len()].copy_from_slice(name.as_bytes());
      old.linkname[..link.len()].copy_from_slice(link.as_bytes());
    }
    header.set_entry_type(kind);
    header.set_size(data.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    builder.append(&header, data).unwrap();
  }

  fn extract(tmp: &Path, archive: &Path) -> Result<PathBuf, String> {
    let bin_dir = tmp.join("bin").join("x");
    extract_server_archive_limited(archive, &bin_dir, "llama-server", false, 1024).map(|()| bin_dir)
  }

  #[test]
  fn curated_catalog_is_valid() {
    assert_eq!(CURATED_MODELS.len(), 5);
    let mut ids = std::collections::HashSet::new();
    let mut files = std::collections::HashSet::new();
    for m in CURATED_MODELS {
      assert!(ids.insert(m.id), "duplicate id {}", m.id);
      assert!(files.insert(m.file_name), "duplicate file {}", m.file_name);
      let url = validate_custom_gguf_url(m.url).unwrap_or_else(|e| panic!("{}: {e}", m.id));
      assert_eq!(sanitize_gguf_filename(&url).unwrap(), m.file_name);
      assert!(is_safe_gguf_file_name(m.file_name));
      assert_eq!(m.sha256.len(), 64, "invalid sha256 len for {}", m.id);
      assert!(m.sha256.chars().all(|c| c.is_ascii_hexdigit()), "non-hex sha256 for {}", m.id);
      assert!(m.size_bytes > 1_000_000_000, "unexpected size for {}", m.id);
      assert!(find_curated_model(m.id).is_some());
    }
  }

  #[test]
  fn custom_gguf_url_allowlist_rejects_unsafe_inputs() {
    assert!(validate_custom_gguf_url(
      "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf"
    )
    .is_ok());
    for bad in [
      "http://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf",
      "https://evil.example.com/a/b/c/model.gguf",
      "https://huggingface.co/unsloth/repo/resolve/main/../../etc/passwd.gguf",
      "https://huggingface.co/unsloth/repo/resolve/main/model.bin",
      "https://user:pass@huggingface.co/unsloth/repo/resolve/main/model.gguf",
      "https://huggingface.co/unsloth/repo/resolve/main/model.gguf?download=1",
      "",
    ] {
      assert!(validate_custom_gguf_url(bad).is_err(), "{bad}");
    }
  }

  #[test]
  fn local_gguf_path_requires_absolute_gguf_without_traversal() {
    assert!(validate_local_gguf_path("/tmp/models/qwen.gguf").is_ok());
    assert!(validate_local_gguf_path("/tmp/models/qwen.GGUF").is_ok());
    for bad in ["", "models/qwen.gguf", "/tmp/models/../secret.gguf", "/tmp/models/script.sh"] {
      assert!(validate_local_gguf_path(bad).is_err(), "{bad}");
    }
  }

  #[test]
  fn resolve_model_handles_all_id_forms() {
    let tmp = tempfile::tempdir().unwrap();
    let app_data = tmp.path();
    fs::create_dir_all(custom_models_dir(app_data)).unwrap();
    fs::write(custom_models_dir(app_data).join("mine.gguf"), b"x").unwrap();
    let outside = tmp.path().join("outside.gguf");
    fs::write(&outside, b"x").unwrap();

    let custom = resolve_model(app_data, Some("custom:mine.gguf"), None).unwrap();
    assert_eq!(custom.id, "custom:mine.gguf");
    assert_eq!(custom.label, "mine.gguf");
    assert!(resolve_model(app_data, Some("custom:../outside.gguf"), None).is_err());
    assert!(resolve_model(app_data, Some("custom:missing.gguf"), None).is_err());

    let by_file = resolve_model(app_data, Some(&format!("file:{}", outside.display())), None).unwrap();
    let by_path = resolve_model(app_data, None, Some(&outside.to_string_lossy())).unwrap();
    assert_eq!(by_file, by_path);
    assert!(by_file.id.starts_with("file:"));
    assert!(resolve_model(app_data, Some("file:relative.gguf"), None).is_err());
    assert!(resolve_model(app_data, Some("file:/nonexistent/none.gguf"), None).is_err());

    assert!(resolve_model(app_data, Some("qwen-3.5-4b"), None).unwrap_err().contains("not downloaded"));
    assert!(resolve_model(app_data, Some("nope"), None).is_err());

    let items = list_custom_models(app_data);
    assert_eq!(items, vec![("mine.gguf".to_owned(), 1)]);
  }

  #[test]
  fn extraction_keeps_layout_and_relative_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("a.tgz");
    tar_gz_with(&archive, |b| {
      append_raw(b, "llama-x/", tar::EntryType::Directory, "", b"");
      append_raw(b, "llama-x/llama-server", tar::EntryType::Regular, "", b"bin");
      append_raw(b, "llama-x/libllama.1.dylib", tar::EntryType::Regular, "", b"lib");
      append_raw(b, "llama-x/libllama.dylib", tar::EntryType::Symlink, "libllama.1.dylib", b"");
    });
    let bin_dir = extract(tmp.path(), &archive).unwrap();
    assert_eq!(fs::read(bin_dir.join("llama-server")).unwrap(), b"bin");
    let link = bin_dir.join("libllama.dylib");
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), PathBuf::from("libllama.1.dylib"));
    assert_eq!(fs::read(&link).unwrap(), b"lib");
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt;
      assert_eq!(fs::metadata(bin_dir.join("llama-server")).unwrap().permissions().mode() & 0o777, 0o700);
    }
  }

  #[test]
  fn extraction_rejects_unsafe_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let cases: [(&str, tar::EntryType, &str); 5] = [
      ("llama-x/link", tar::EntryType::Symlink, "../../etc/passwd"),
      ("llama-x/link", tar::EntryType::Symlink, "/etc/passwd"),
      ("llama-x/link", tar::EntryType::Symlink, "sub/../../x"),
      ("llama-x/../evil", tar::EntryType::Regular, ""),
      ("/abs/evil", tar::EntryType::Regular, ""),
    ];
    for (i, (name, kind, link)) in cases.into_iter().enumerate() {
      let archive = tmp.path().join(format!("{i}.tgz"));
      tar_gz_with(&archive, |b| {
        append_raw(b, "llama-x/llama-server", tar::EntryType::Regular, "", b"bin");
        append_raw(b, name, kind, link, b"data");
      });
      let err = extract(&tmp.path().join(format!("o{i}")), &archive).unwrap_err();
      assert!(err.contains("unsafe"), "case {i}: {err}");
    }
    assert!(!tmp.path().join("evil").exists());
  }

  #[test]
  fn extraction_enforces_size_cap_and_requires_binary() {
    let tmp = tempfile::tempdir().unwrap();
    let big = tmp.path().join("big.tgz");
    tar_gz_with(&big, |b| {
      append_raw(b, "llama-x/llama-server", tar::EntryType::Regular, "", &vec![1u8; 2048]);
    });
    assert!(extract(tmp.path(), &big).unwrap_err().contains("larger"));

    let none = tmp.path().join("none.tgz");
    tar_gz_with(&none, |b| {
      append_raw(b, "llama-x/readme", tar::EntryType::Regular, "", b"x");
    });
    assert!(extract(&tmp.path().join("n"), &none).unwrap_err().contains("not found"));
  }

  #[test]
  fn download_checks_detect_size_hash_and_space_problems() {
    assert!(check_download_size(Some(10), Some(10), 100).is_ok());
    assert!(check_download_size(Some(11), Some(10), 100).is_err());
    assert!(check_download_size(Some(101), None, 100).is_err());
    assert!(check_download_size(None, None, 100).is_ok());
    assert!(check_free_space(Some(FREE_SPACE_MARGIN + 10), 10).is_ok());
    assert!(check_free_space(Some(FREE_SPACE_MARGIN + 9), 10).is_err());
    assert!(check_free_space(None, u64::MAX).is_ok());
    let digest = hex(&Sha256::digest(b"abc"));
    assert!(verify_download(3, Some(3), &digest, Some(&digest)).is_ok());
    assert!(verify_download(3, None, &digest, None).is_ok());
    assert!(verify_download(4, Some(3), &digest, Some(&digest)).unwrap_err().contains("size"));
    assert!(verify_download(3, Some(3), &digest, Some(&"0".repeat(64))).unwrap_err().contains("SHA-256"));
  }

  #[test]
  fn pidfile_roundtrip_and_exe_match() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(PIDFILE_NAME);
    let record = PidRecord { pid: 42, port: 1234, exe: "/x/llama-server".to_owned() };
    write_pidfile(&path, &record).unwrap();
    assert_eq!(serde_json::from_slice::<PidRecord>(&fs::read(&path).unwrap()).unwrap(), record);

    let exe = tmp.path().join("llama-server");
    fs::write(&exe, b"x").unwrap();
    let managed = fs::canonicalize(&exe).unwrap();
    assert!(is_managed_exe(&exe, &managed));
    assert!(!is_managed_exe(&path, &managed));
  }

  #[test]
  fn stale_pidfile_is_removed_and_foreign_process_survives() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(llm_root_dir(tmp.path())).unwrap();
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let record = PidRecord { pid: child.id(), port: 1, exe: "sleep".to_owned() };
    write_pidfile(&pidfile_path(tmp.path()), &record).unwrap();
    reap_stale_server(tmp.path());
    assert!(!pidfile_path(tmp.path()).exists());
    assert!(child.try_wait().unwrap().is_none());
    let _ = child.kill();
    let _ = child.wait();
  }

  #[test]
  fn api_key_is_random_hex() {
    let a = random_api_key().unwrap();
    let b = random_api_key().unwrap();
    assert_eq!(a.len(), 64);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(*a, *b);
  }

  #[test]
  fn server_command_binds_loopback_with_env_key_and_no_key_in_argv() {
    let cmd = build_server_command(Path::new("/x/llama-server"), Path::new("/m/a.gguf"), 4242, "secret-key");
    let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert!(!args.iter().any(|a| a.contains("secret-key")));
    for (flag, value) in [("--host", "127.0.0.1"), ("--parallel", "1"), ("--reasoning", "off"), ("--ctx-size", "4096")] {
      let i = args.iter().position(|a| a == flag).unwrap_or_else(|| panic!("{flag} missing"));
      assert_eq!(args[i + 1], value);
    }
    assert!(args.iter().any(|a| a == "--no-webui"));
    assert!(cmd
      .get_envs()
      .any(|(k, v)| k == "LLAMA_API_KEY" && v.is_some_and(|v| v == "secret-key")));
  }

  #[test]
  fn runtime_state_defaults_to_stopped_and_stop_is_idempotent() {
    let state = LlmRuntimeState::default();
    let tmp = std::env::temp_dir().join(format!("tmgr-llm-test-{}", std::process::id()));
    let snap = state.status_snapshot(&tmp);
    assert_eq!(snap.state, "stopped");
    assert!(snap.port.is_none());
    assert!(state.running_credentials("qwen-3.5-4b").is_none());
    state.stop_sync();
    assert_eq!(state.status_snapshot(&tmp).state, "stopped");
  }

  #[test]
  fn failure_backoff_and_cancel_phase() {
    let state = LlmRuntimeState::default();
    assert!(!state.in_backoff());
    state.record_failure("boom");
    assert!(state.in_backoff());
    assert_eq!(lock(&state.inner).phase, ProcessPhase::Error("boom".to_owned()));
    state.record_failure(CANCELLED);
    assert_eq!(lock(&state.inner).phase, ProcessPhase::Stopped);
  }

  #[test]
  fn cancelled_and_superseded_do_not_set_backoff() {
    let state = LlmRuntimeState::default();
    state.record_failure(CANCELLED);
    assert!(!state.in_backoff());
    state.record_failure(SUPERSEDED);
    assert!(!state.in_backoff());
    assert_eq!(lock(&state.inner).phase, ProcessPhase::Stopped);
    state.record_failure("boom");
    assert!(state.in_backoff());
  }

  #[test]
  fn start_proceeds_only_for_saved_target() {
    assert!(start_still_wanted("a", Some("a"), true));
    assert!(start_still_wanted("a", Some("a"), false));
    assert!(!start_still_wanted("a", Some("b"), true));
    assert!(!start_still_wanted("a", Some("b"), false));
    assert!(!start_still_wanted("a", None, true));
    assert!(start_still_wanted("a", None, false));
  }

  #[test]
  fn every_llm_command_is_granted_only_to_the_manager_window() {
    let build = include_str!("../../../build.rs");
    let capability = include_str!("../../../capabilities/manager.json");
    let commands: Vec<&str> = build
      .lines()
      .filter_map(|l| l.trim().strip_prefix('"'))
      .filter_map(|l| l.strip_suffix("\","))
      .filter(|c| c.starts_with("manager_llm_"))
      .collect();
    assert_eq!(commands.len(), 7, "{commands:?}");
    for command in commands {
      let permission = format!("\"allow-{}\"", command.replace('_', "-"));
      assert!(capability.contains(&permission), "{permission} missing in manager.json");
    }
  }

  #[test]
  #[ignore]
  fn extracts_real_archive_from_env() {
    let archive = std::env::var("TMGR_LLAMA_ARCHIVE").unwrap();
    let out = std::env::var("TMGR_LLAMA_OUT").unwrap();
    extract_server_archive(Path::new(&archive), Path::new(&out), "llama-server", false).unwrap();
  }
}
