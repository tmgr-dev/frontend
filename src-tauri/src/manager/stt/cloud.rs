use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};
use url::{Host, Url};
use zeroize::Zeroizing;

use super::engine::LangMode;
use super::pack::ModelId;

const FILE_NAME: &str = "stt-settings.json";
const KEYCHAIN_SERVICE: &str = "dev.tmgr.desktop.stt";
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const TECH_PROMPT: &str = "git, PR, MR, rebase, worktree, codex, claude, agy, opencode, tmgr, TypeScript, Rust, Vue, Tauri, Docker, Kubernetes";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloudSettings {
  pub base_url: String,
  pub model: String,
  pub allow_remote: bool,
}

impl Default for CloudSettings {
  fn default() -> Self {
    Self {
      base_url: String::new(),
      model: "whisper-1".to_owned(),
      allow_remote: false,
    }
  }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VoiceLlmSettings {
  pub enabled: bool,
  pub base_url: String,
  pub model: String,
  pub allow_remote: bool,
  pub resolve_commands: bool,
  pub polish_dictation: bool,
  pub builtin_model: String,
  pub suggest_commands: bool,
  pub suggest_commands_origin: String,
}

impl Default for VoiceLlmSettings {
  fn default() -> Self {
    Self {
      enabled: false,
      base_url: String::new(),
      model: "qwen2.5:7b".to_owned(),
      allow_remote: false,
      resolve_commands: true,
      polish_dictation: true,
      builtin_model: String::new(),
      suggest_commands: false,
      suggest_commands_origin: String::new(),
    }
  }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SttSettings {
  pub engine: String,
  pub local_model: String,
  pub language: String,
  pub send_mode: String,
  pub auto_read_replies: bool,
  pub tech_normalize: bool,
  pub ptt_hotkey: String,
  pub wake_phrases: String,
  pub sleep_phrases: String,
  pub send_phrases: String,
  pub allow_background_focus: bool,
  pub focus_phrases: String,
  pub input_device_id: String,
  pub denoise_enabled: bool,
  pub cloud: CloudSettings,
  pub llm: VoiceLlmSettings,
}

impl Default for SttSettings {
  fn default() -> Self {
    Self {
      engine: "local".to_owned(),
      local_model: "base".to_owned(),
      language: "auto".to_owned(),
      send_mode: "explicit".to_owned(),
      auto_read_replies: false,
      tech_normalize: true,
      ptt_hotkey: "Alt+Space".to_owned(),
      wake_phrases: String::new(),
      sleep_phrases: String::new(),
      send_phrases: String::new(),
      allow_background_focus: false,
      focus_phrases: String::new(),
      input_device_id: String::new(),
      denoise_enabled: false,
      cloud: CloudSettings::default(),
      llm: VoiceLlmSettings::default(),
    }
  }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SttSettingsView {
  #[serde(flatten)]
  pub settings: SttSettings,
  pub has_api_key: bool,
  pub has_llm_api_key: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SttSettingsInput {
  #[serde(flatten)]
  pub settings: SttSettings,
  /// `None` keeps existing key; `Some("")` deletes key; `Some(k)` stores key for this origin.
  #[serde(default)]
  pub api_key: Option<String>,
  #[serde(default)]
  pub llm_api_key: Option<String>,
}

fn is_loopback(url: &Url) -> bool {
  match url.host() {
    Some(Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
    Some(Host::Ipv4(ip)) => ip.is_loopback(),
    Some(Host::Ipv6(ip)) => ip.is_loopback(),
    None => false,
  }
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
  match ip {
    IpAddr::V4(v4) => v4.is_unspecified() || v4.is_link_local() || v4.is_broadcast() || v4.is_multicast(),
    IpAddr::V6(v6) => {
      if v6.is_unspecified() || v6.is_multicast() {
        return true;
      }
      if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_forbidden_ip(IpAddr::V4(mapped));
      }
      let seg0 = v6.segments()[0];
      // fe80::/10 link-local
      (seg0 & 0xffc0) == 0xfe80
    }
  }
}

fn is_private_or_lan_host(host: &Host<&str>) -> bool {
  match host {
    Host::Ipv4(v4) => is_private_v4(*v4),
    Host::Ipv6(v6) => is_unique_local_v6(*v6),
    Host::Domain(d) => {
      let lower = d.to_ascii_lowercase();
      lower.ends_with(".local") || lower.ends_with(".ts.net") || !lower.contains('.')
    }
  }
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
  let o = ip.octets();
  ip.is_private() || (o[0] == 100 && (o[1] & 0xc0) == 64)
}

fn is_unique_local_v6(ip: Ipv6Addr) -> bool {
  (ip.segments()[0] & 0xfe00) == 0xfc00
}

pub fn parse_cloud_base(base: &str, allow_remote: bool) -> Result<Url, String> {
  let url = Url::parse(base.trim()).map_err(|e| format!("invalid server address: {e}"))?;
  if !matches!(url.scheme(), "http" | "https") {
    return Err("the server address must start with http:// or https://".to_owned());
  }
  if !url.username().is_empty() || url.password().is_some() {
    return Err("the server address must not contain a user name or password".to_owned());
  }
  if url.query().is_some() || url.fragment().is_some() {
    return Err("the server address must not contain a query or fragment".to_owned());
  }
  let host = url.host().ok_or_else(|| "the server address has no host".to_owned())?;
  match host {
    Host::Ipv4(ip) if is_forbidden_ip(IpAddr::V4(ip)) => {
      return Err("this IP address is not allowed".to_owned());
    }
    Host::Ipv6(ip) if is_forbidden_ip(IpAddr::V6(ip)) => {
      return Err("this IP address is not allowed".to_owned());
    }
    _ => {}
  }
  if is_loopback(&url) {
    return Ok(url);
  }
  if !allow_remote {
    return Err("only localhost is allowed unless remote / LAN servers are enabled".to_owned());
  }
  if url.scheme() != "https" && !is_private_or_lan_host(&host) {
    return Err("a public remote server must use https:// (http:// is allowed only for localhost, LAN, or Tailscale hosts)".to_owned());
  }
  Ok(url)
}

pub fn chat_completions_endpoint(base: &str, allow_remote: bool) -> Result<Url, String> {
  let mut url = parse_cloud_base(base, allow_remote)?;
  let trimmed = url.path().trim_end_matches('/');
  let suffix = if trimmed.ends_with("/v1") { "chat/completions" } else { "v1/chat/completions" };
  let new_path = if trimmed.is_empty() { "/".to_owned() } else { format!("{trimmed}/") };
  url.set_path(&new_path);
  url.join(suffix).map_err(|e| e.to_string())
}

pub fn transcriptions_endpoint(base: &str, allow_remote: bool) -> Result<Url, String> {
  let mut url = parse_cloud_base(base, allow_remote)?;
  let trimmed = url.path().trim_end_matches('/');
  let suffix = if trimmed.ends_with("/v1") { "audio/transcriptions" } else { "v1/audio/transcriptions" };
  let new_path = if trimmed.is_empty() { "/".to_owned() } else { format!("{trimmed}/") };
  url.set_path(&new_path);
  url.join(suffix).map_err(|e| e.to_string())
}

pub fn canonical_origin(base: &str) -> Option<String> {
  let url = Url::parse(base.trim()).ok()?;
  let host = url.host_str()?.to_ascii_lowercase();
  let port = url.port_or_known_default()?;
  Some(format!("{}://{host}:{port}", url.scheme()))
}

pub fn validate(settings: &SttSettings) -> Result<SttSettings, String> {
  let mut out = settings.clone();
  out.cloud.base_url = out.cloud.base_url.trim().to_owned();
  out.cloud.model = out.cloud.model.trim().to_owned();
  out.wake_phrases = out.wake_phrases.trim().chars().take(500).collect();
  out.sleep_phrases = out.sleep_phrases.trim().chars().take(500).collect();
  out.send_phrases = out.send_phrases.trim().chars().take(500).collect();
  out.focus_phrases = out.focus_phrases.trim().chars().take(500).collect();
  out.input_device_id = out.input_device_id.trim().chars().take(256).collect();
  out.llm.base_url = out.llm.base_url.trim().to_owned();
  out.llm.model = out.llm.model.trim().to_owned();
  out.llm.builtin_model = out.llm.builtin_model.trim().chars().take(512).collect();
  out.llm.suggest_commands_origin = if out.llm.suggest_commands {
    out.llm.suggest_commands_origin.trim().chars().take(256).collect()
  } else {
    String::new()
  };
  if out.llm.model.is_empty() {
    out.llm.model = "qwen2.5:7b".to_owned();
  }
  if out.cloud.model.is_empty() {
    out.cloud.model = "whisper-1".to_owned();
  }
  match out.engine.as_str() {
    "local" | "cloud" => {}
    other => return Err(format!("unknown speech engine: {other}")),
  }
  ModelId::parse(Some(&out.local_model))?;
  LangMode::parse(Some(&out.language))?;
  match out.send_mode.as_str() {
    "auto" | "explicit" => {}
    other => return Err(format!("unknown send mode: {other}")),
  }
  match out.ptt_hotkey.as_str() {
    "Alt+Space" | "Ctrl+Shift+Space" | "F9" => {}
    other => return Err(format!("unsupported push-to-talk hotkey: {other}")),
  }
  if out.engine == "cloud" && out.cloud.base_url.is_empty() {
    return Err("enter the transcription server address".to_owned());
  }
  if !out.cloud.base_url.is_empty() {
    parse_cloud_base(&out.cloud.base_url, out.cloud.allow_remote)?;
  }
  if out.llm.enabled && out.llm.base_url.is_empty() && out.llm.builtin_model.is_empty() {
    return Err("enter the Voice LLM server address".to_owned());
  }
  if !out.llm.base_url.is_empty() {
    parse_cloud_base(&out.llm.base_url, out.llm.allow_remote)?;
  }
  Ok(out)
}

fn settings_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
  app.path().app_data_dir().map(|d| d.join(FILE_NAME)).map_err(|e| e.to_string())
}

pub fn load_settings_from(path: &Path) -> SttSettings {
  let Ok(bytes) = std::fs::read(path) else {
    return SttSettings::default();
  };
  serde_json::from_slice::<SttSettings>(&bytes)
    .ok()
    .and_then(|s| validate(&s).ok())
    .unwrap_or_default()
}

pub fn save_settings_to(path: &Path, settings: &SttSettings) -> Result<(), String> {
  if let Some(parent) = path.parent() {
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
  }
  let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
  let tmp = path.with_extension("json.tmp");
  std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
  std::fs::rename(&tmp, path).map_err(|e| {
    let _ = std::fs::remove_file(&tmp);
    e.to_string()
  })
}

pub fn load_settings<R: Runtime>(app: &AppHandle<R>) -> Result<SttSettings, String> {
  Ok(load_settings_from(&settings_path(app)?))
}

pub fn save_settings<R: Runtime>(app: &AppHandle<R>, settings: &SttSettings) -> Result<(), String> {
  save_settings_to(&settings_path(app)?, settings)
}

fn keyring_account(origin: &str) -> String {
  format!("key:{origin}")
}

pub fn get_llm_api_key_for_base(base_url: &str) -> Result<Option<Zeroizing<String>>, String> {
  let origin = canonical_origin(base_url).ok_or_else(|| "invalid Voice LLM server address".to_owned())?;
  let account = format!("llm:{origin}");
  let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &account).map_err(|e| e.to_string())?;
  match entry.get_password() {
    Ok(v) if v.is_empty() => Ok(None),
    Ok(v) => Ok(Some(Zeroizing::new(v))),
    Err(keyring::Error::NoEntry) => Ok(None),
    Err(e) => Err(e.to_string()),
  }
}

pub fn set_llm_api_key_for_base(base_url: &str, key: &str) -> Result<(), String> {
  let origin = canonical_origin(base_url).ok_or_else(|| "invalid Voice LLM server address".to_owned())?;
  let account = format!("llm:{origin}");
  let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &account).map_err(|e| e.to_string())?;
  let trimmed = key.trim();
  if trimmed.is_empty() {
    match entry.delete_credential() {
      Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
      Err(e) => Err(e.to_string()),
    }
  } else {
    entry.set_password(trimmed).map_err(|e| e.to_string())
  }
}

pub fn get_api_key_for_base(base_url: &str) -> Result<Option<Zeroizing<String>>, String> {
  let Some(origin) = canonical_origin(base_url) else {
    return Ok(None);
  };
  let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &keyring_account(&origin)).map_err(|e| e.to_string())?;
  match entry.get_password() {
    Ok(secret) if !secret.is_empty() => Ok(Some(Zeroizing::new(secret))),
    Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
    Err(e) => Err(e.to_string()),
  }
}

pub fn set_api_key_for_base(base_url: &str, key: &str) -> Result<(), String> {
  let origin = canonical_origin(base_url).ok_or_else(|| "cannot store an API key without a valid server URL".to_owned())?;
  let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &keyring_account(&origin)).map_err(|e| e.to_string())?;
  let trimmed = key.trim();
  if trimmed.is_empty() {
    match entry.delete_credential() {
      Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
      Err(e) => Err(e.to_string()),
    }
  } else {
    entry.set_password(trimmed).map_err(|e| e.to_string())
  }
}

pub fn encode_wav_pcm16(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
  let data_bytes = (samples.len() * 2) as u32;
  let byte_rate = sample_rate * 2;
  let mut out = Vec::with_capacity(44 + data_bytes as usize);
  out.extend_from_slice(b"RIFF");
  out.extend_from_slice(&(36u32.saturating_add(data_bytes)).to_le_bytes());
  out.extend_from_slice(b"WAVE");
  out.extend_from_slice(b"fmt ");
  out.extend_from_slice(&16u32.to_le_bytes());
  out.extend_from_slice(&1u16.to_le_bytes());
  out.extend_from_slice(&1u16.to_le_bytes());
  out.extend_from_slice(&sample_rate.to_le_bytes());
  out.extend_from_slice(&byte_rate.to_le_bytes());
  out.extend_from_slice(&2u16.to_le_bytes());
  out.extend_from_slice(&16u16.to_le_bytes());
  out.extend_from_slice(b"data");
  out.extend_from_slice(&data_bytes.to_le_bytes());
  for &s in samples {
    out.extend_from_slice(&s.to_le_bytes());
  }
  out
}

pub fn build_multipart(wav: &[u8], model: &str, language: Option<&str>, prompt: &str, boundary: &str) -> Vec<u8> {
  let mut body = Vec::with_capacity(wav.len() + 512);
  let mut push_field = |name: &str, value: &str| {
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
  };
  push_field("model", model);
  if let Some(lang) = language.filter(|l| !l.is_empty() && *l != "auto") {
    push_field("language", lang);
  }
  if !prompt.is_empty() {
    push_field("prompt", prompt);
  }
  push_field("response_format", "json");
  body.extend_from_slice(
    format!(
      "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
    )
    .as_bytes(),
  );
  body.extend_from_slice(wav);
  body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
  body
}

fn random_boundary() -> Result<String, String> {
  let mut buf = [0u8; 16];
  getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
  let hex: String = buf.iter().map(|b| format!("{b:02x}")).collect();
  Ok(format!("----tmgrSttBoundary{hex}"))
}

#[derive(Deserialize)]
struct TranscriptionResponse {
  text: String,
}

async fn read_bounded(mut resp: reqwest::Response) -> Result<Vec<u8>, String> {
  let mut out = Vec::new();
  while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
    if out.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
      return Err("the transcription server response was too large".to_owned());
    }
    out.extend_from_slice(&chunk);
  }
  Ok(out)
}

fn validate_resolved_addrs(addrs: &[SocketAddr], allow_remote: bool, https: bool) -> Result<Vec<SocketAddr>, String> {
  if addrs.is_empty() {
    return Err("transcription server host did not resolve to any address".to_owned());
  }
  let mut out = Vec::with_capacity(addrs.len());
  for &addr in addrs {
    let ip = addr.ip();
    if is_forbidden_ip(ip) {
      return Err("resolved transcription server address is not allowed".to_owned());
    }
    if !allow_remote && !ip.is_loopback() {
      return Err("localhost-only mode rejected a non-loopback resolved address".to_owned());
    }
    if !https && !ip.is_loopback() {
      let private = match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => is_unique_local_v6(v6),
      };
      if !private {
        return Err("http:// transcription server resolved to a public address; use https://".to_owned());
      }
    }
    out.push(addr);
  }
  Ok(out)
}

#[cfg(test)]
pub async fn transcribe_cloud(
  settings: &CloudSettings,
  api_key: Option<Zeroizing<String>>,
  sample_rate: u32,
  samples_i16: &[i16],
  lang: LangMode,
) -> Result<String, String> {
  transcribe_cloud_with_prompt(settings, api_key, sample_rate, samples_i16, lang, None).await
}

pub async fn transcribe_cloud_with_prompt(
  settings: &CloudSettings,
  api_key: Option<Zeroizing<String>>,
  sample_rate: u32,
  samples_i16: &[i16],
  lang: LangMode,
  extra_prompt: Option<&str>,
) -> Result<String, String> {
  if rustls::crypto::CryptoProvider::get_default().is_none() {
    let _ = rustls::crypto::ring::default_provider().install_default();
  }
  let url = transcriptions_endpoint(&settings.base_url, settings.allow_remote)?;
  let host_str = url.host_str().ok_or_else(|| "the server address has no host".to_owned())?;
  let port = url.port_or_known_default().ok_or_else(|| "the server address has no port".to_owned())?;
  let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host_str, port))
    .await
    .map_err(|e| format!("could not resolve transcription server host: {e}"))?
    .collect();
  let pinned_addrs = validate_resolved_addrs(&resolved, settings.allow_remote, url.scheme() == "https")?;

  let wav = encode_wav_pcm16(sample_rate, samples_i16);
  let boundary = random_boundary()?;
  let lang_opt = match lang {
    LangMode::Auto => None,
    LangMode::Ru => Some("ru"),
    LangMode::En => Some("en"),
  };
  let combined_prompt = match extra_prompt.map(str::trim).filter(|p| !p.is_empty()) {
    Some(extra) => {
      let mut s = format!("{extra}, {TECH_PROMPT}");
      if s.chars().count() > 240 {
        s = s.chars().take(240).collect();
      }
      s
    }
    None => TECH_PROMPT.to_owned(),
  };
  let body = build_multipart(&wav, &settings.model, lang_opt, &combined_prompt, &boundary);
  let client = reqwest::Client::builder()
    .connect_timeout(Duration::from_secs(10))
    .timeout(HTTP_TIMEOUT)
    .redirect(reqwest::redirect::Policy::none())
    .resolve_to_addrs(host_str, &pinned_addrs)
    .user_agent("TMGR-desktop-stt")
    .build()
    .map_err(|e| e.to_string())?;
  let mut req = client
    .post(url)
    .header(reqwest::header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
    .body(body);
  if let Some(secret) = api_key {
    if !secret.is_empty() {
      req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {}", secret.as_str()));
    }
  }
  let resp = req.send().await.map_err(|e| format!("transcription request failed: {e}"))?;
  let status = resp.status();
  let bytes = read_bounded(resp).await?;
  if !status.is_success() {
    let snippet = String::from_utf8_lossy(&bytes);
    let short: String = snippet.trim().chars().take(240).collect();
    return Err(if short.is_empty() {
      format!("transcription server returned HTTP {}", status.as_u16())
    } else {
      format!("transcription server returned HTTP {}: {short}", status.as_u16())
    });
  }
  if let Ok(parsed) = serde_json::from_slice::<TranscriptionResponse>(&bytes) {
    return Ok(parsed.text.trim().to_owned());
  }
  let plain = String::from_utf8_lossy(&bytes).trim().to_owned();
  if !plain.is_empty() {
    return Ok(plain);
  }
  Err("transcription server returned an empty response".to_owned())
}

#[derive(Serialize)]
struct LlmChatMessage<'a> {
  role: &'a str,
  content: &'a str,
}

#[derive(Serialize)]
struct LlmChatRequest<'a> {
  model: &'a str,
  messages: [LlmChatMessage<'a>; 2],
  temperature: f32,
  max_tokens: u32,
}

#[derive(Deserialize)]
struct LlmChatResponse {
  choices: Vec<LlmChatChoice>,
}

#[derive(Deserialize)]
struct LlmChatChoice {
  message: LlmChatChoiceMessage,
  #[serde(default)]
  finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct LlmChatChoiceMessage {
  content: Option<String>,
}

pub fn llm_chat_body(model: &str, system_prompt: &str, user_prompt: &str, max_tokens: u32) -> Result<Vec<u8>, String> {
  let payload = LlmChatRequest {
    model,
    messages: [
      LlmChatMessage { role: "system", content: system_prompt },
      LlmChatMessage { role: "user", content: user_prompt },
    ],
    temperature: 0.0,
    max_tokens,
  };
  serde_json::to_vec(&payload).map_err(|e| e.to_string())
}

pub async fn llm_chat(
  settings: &VoiceLlmSettings,
  api_key: Option<Zeroizing<String>>,
  system_prompt: &str,
  user_prompt: &str,
  timeout_ms: u64,
) -> Result<String, String> {
  llm_chat_with(settings, api_key, system_prompt, user_prompt, timeout_ms, 1024).await
}

pub async fn llm_chat_with(
  settings: &VoiceLlmSettings,
  api_key: Option<Zeroizing<String>>,
  system_prompt: &str,
  user_prompt: &str,
  timeout_ms: u64,
  max_tokens: u32,
) -> Result<String, String> {
  llm_chat_inner(settings, api_key, system_prompt, user_prompt, timeout_ms, max_tokens, false).await
}

const LONG_TIMEOUT_CAP_MS: u64 = 600_000;
const LONG_DNS_TIMEOUT: Duration = Duration::from_secs(5);

pub async fn llm_chat_long(
  settings: &VoiceLlmSettings,
  api_key: Option<Zeroizing<String>>,
  system_prompt: &str,
  user_prompt: &str,
  timeout_ms: u64,
  max_tokens: u32,
) -> Result<String, String> {
  llm_chat_inner(settings, api_key, system_prompt, user_prompt, timeout_ms, max_tokens, true)
    .await
    .map(|reply| strip_think(&reply))
}

pub fn strip_think(text: &str) -> String {
  let mut out = String::with_capacity(text.len());
  let mut rest = text;
  while let Some(open) = rest.find("<think>") {
    out.push_str(&rest[..open]);
    match rest[open..].find("</think>") {
      Some(close) => rest = &rest[open + close + "</think>".len()..],
      None => {
        rest = "";
        break;
      }
    }
  }
  out.push_str(rest);
  out.trim().to_owned()
}

pub async fn remote_host(base: &str, allow_remote: bool) -> Result<Option<String>, String> {
  let url = parse_cloud_base(base, allow_remote)?;
  if is_loopback(&url) {
    return Ok(None);
  }
  let host = url.host_str().ok_or_else(|| "the server address has no host".to_owned())?;
  let port = url.port_or_known_default().ok_or_else(|| "the server address has no port".to_owned())?;
  let resolved: Vec<SocketAddr> = tokio::time::timeout(LONG_DNS_TIMEOUT, tokio::net::lookup_host((host, port)))
    .await
    .map_err(|_| "Voice LLM DNS lookup timed out".to_owned())?
    .map_err(|e| format!("could not resolve Voice LLM server host: {e}"))?
    .collect();
  let addrs = validate_resolved_addrs(&resolved, allow_remote, url.scheme() == "https")?;
  if addrs.iter().all(|a| a.ip().is_loopback()) {
    Ok(None)
  } else {
    Ok(Some(host.to_ascii_lowercase()))
  }
}

async fn llm_chat_inner(
  settings: &VoiceLlmSettings,
  api_key: Option<Zeroizing<String>>,
  system_prompt: &str,
  user_prompt: &str,
  timeout_ms: u64,
  max_tokens: u32,
  long: bool,
) -> Result<String, String> {
  if !settings.enabled {
    return Err("Voice LLM is disabled".to_owned());
  }
  if rustls::crypto::CryptoProvider::get_default().is_none() {
    let _ = rustls::crypto::ring::default_provider().install_default();
  }
  let endpoint = chat_completions_endpoint(&settings.base_url, settings.allow_remote)?;
  let host_str = endpoint.host_str().ok_or_else(|| "the server address has no host".to_owned())?;
  let port = endpoint.port_or_known_default().ok_or_else(|| "the server address has no port".to_owned())?;
  let timeout = Duration::from_millis(timeout_ms.clamp(500, if long { LONG_TIMEOUT_CAP_MS } else { 10_000 }));
  let dns_timeout = if long { LONG_DNS_TIMEOUT } else { timeout };
  let resolved: Vec<SocketAddr> = tokio::time::timeout(dns_timeout, tokio::net::lookup_host((host_str, port)))
    .await
    .map_err(|_| "Voice LLM DNS lookup timed out".to_owned())?
    .map_err(|e| format!("could not resolve Voice LLM server host: {e}"))?
    .collect();
  let pinned_addrs = validate_resolved_addrs(&resolved, settings.allow_remote, endpoint.scheme() == "https")?;
  let client = reqwest::Client::builder()
    .connect_timeout(Duration::from_secs(5))
    .timeout(timeout)
    .redirect(reqwest::redirect::Policy::none())
    .resolve_to_addrs(host_str, &pinned_addrs)
    .user_agent("TMGR-desktop-stt")
    .build()
    .map_err(|e| e.to_string())?;
  let body_bytes = llm_chat_body(&settings.model, system_prompt, user_prompt, max_tokens)?;
  let mut req = client
    .post(endpoint)
    .header(reqwest::header::CONTENT_TYPE, "application/json")
    .body(body_bytes);
  if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
    req = req.bearer_auth(key.trim());
  }
  let resp = req.send().await.map_err(|e| format!("Voice LLM request failed: {e}"))?;
  if !resp.status().is_success() {
    let status = resp.status();
    if status == reqwest::StatusCode::BAD_REQUEST {
      let body = read_bounded(resp).await.unwrap_or_default();
      let snippet: String = String::from_utf8_lossy(&body).trim().chars().take(200).collect();
      return Err(format!("Voice LLM server returned {status}: {snippet}"));
    }
    return Err(format!("Voice LLM server returned {status}"));
  }
  let bytes = read_bounded(resp).await?;
  let parsed: LlmChatResponse = serde_json::from_slice(&bytes).map_err(|e| format!("invalid Voice LLM JSON: {e}"))?;
  let choice = parsed
    .choices
    .into_iter()
    .next()
    .ok_or_else(|| "Voice LLM returned empty choices".to_owned())?;
  if choice.finish_reason.as_deref() == Some("length") {
    return Err("Voice LLM response was truncated".to_owned());
  }
  let content = choice
    .message
    .content
    .ok_or_else(|| "Voice LLM returned empty message".to_owned())?;
  Ok(content.trim().to_owned())
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::{Read, Write};
  use std::net::TcpListener;

  #[test]
  fn cloud_url_rules_allow_localhost_lan_tailscale_and_https_while_blocking_metadata() {
    assert!(parse_cloud_base("http://localhost:8000", false).is_ok());
    assert!(parse_cloud_base("http://127.0.0.1:8000", false).is_ok());
    assert!(parse_cloud_base("http://spark:8000", false).is_err());
    assert!(parse_cloud_base("http://spark:8000", true).is_ok());
    assert!(parse_cloud_base("http://spark.local:8000", true).is_ok());
    assert!(parse_cloud_base("http://spark.tailnet.ts.net:8000", true).is_ok());
    assert!(parse_cloud_base(&format!("http://{}:8000", Ipv4Addr::new(10, 0, 0, 50)), true).is_ok());
    assert!(parse_cloud_base("http://100.64.12.5:8000", true).is_ok());
    assert!(parse_cloud_base("https://api.openai.com", true).is_ok());
    assert!(parse_cloud_base("http://api.openai.com", true).is_err());
    assert!(parse_cloud_base("http://169.254.169.254", true).is_err());
    assert!(parse_cloud_base("http://0.0.0.0:8000", true).is_err());
    assert!(parse_cloud_base("https://user:pass@api.openai.com", true).is_err());
  }

  #[test]
  fn transcriptions_endpoint_handles_root_and_v1_paths() {
    assert_eq!(
      transcriptions_endpoint("https://api.openai.com", true).unwrap().as_str(),
      "https://api.openai.com/v1/audio/transcriptions"
    );
    assert_eq!(
      transcriptions_endpoint("https://api.groq.com/openai/v1", true).unwrap().as_str(),
      "https://api.groq.com/openai/v1/audio/transcriptions"
    );
    assert_eq!(
      transcriptions_endpoint("http://spark:8000/", true).unwrap().as_str(),
      "http://spark:8000/v1/audio/transcriptions"
    );
  }

  #[test]
  fn wav_encoder_produces_valid_16bit_mono_header() {
    let samples = vec![0i16, 16384, -16384, 32767];
    let wav = encode_wav_pcm16(16000, &samples);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(wav.len(), 44 + samples.len() * 2);
    let (rate, decoded) = crate::manager::tts::wav::parse(&wav).unwrap();
    assert_eq!(rate, 16000);
    assert_eq!(decoded.len(), samples.len());
  }

  #[test]
  fn multipart_contains_model_optional_language_and_wav() {
    let wav = encode_wav_pcm16(16000, &[100, -100]);
    let body = build_multipart(&wav, "whisper-1", Some("ru"), "git, tmgr", "BND");
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("name=\"model\"\r\n\r\nwhisper-1"));
    assert!(text.contains("name=\"language\"\r\n\r\nru"));
    assert!(text.contains("filename=\"audio.wav\""));
    assert!(text.ends_with("--BND--\r\n"));

    let auto_body = build_multipart(&wav, "whisper-1", None, "", "BND");
    assert!(!String::from_utf8_lossy(&auto_body).contains("name=\"language\""));
  }

  #[test]
  fn resolved_addr_validator_blocks_metadata_rebinding_and_public_http() {
    let meta: SocketAddr = "169.254.169.254:80".parse().unwrap();
    let lan = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 50)), 8000);
    let ts: SocketAddr = "100.64.12.5:8000".parse().unwrap();
    let pub_ip: SocketAddr = "93.184.216.34:80".parse().unwrap();
    assert!(validate_resolved_addrs(&[meta], true, true).is_err());
    assert!(validate_resolved_addrs(&[lan], false, false).is_err());
    assert!(validate_resolved_addrs(&[lan], true, false).is_ok());
    assert!(validate_resolved_addrs(&[ts], true, false).is_ok());
    assert!(validate_resolved_addrs(&[pub_ip], true, false).is_err());
    assert!(validate_resolved_addrs(&[pub_ip], true, true).is_ok());
  }

  #[tokio::test]
  async fn cloud_transcribe_posts_multipart_and_works_without_api_key() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
      if let Ok((mut stream, _)) = listener.accept() {
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        assert!(req.starts_with("POST /v1/audio/transcriptions HTTP/1.1"), "{req}");
        assert!(!req.to_ascii_lowercase().contains("authorization:"), "{req}");
        let body = r#"{"text":"привет git status"}"#;
        let _ = write!(
          stream,
          "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
          body.len(),
          body
        );
      }
    });
    let settings = CloudSettings {
      base_url: format!("http://127.0.0.1:{port}"),
      model: "Systran/faster-whisper-large-v3".to_owned(),
      allow_remote: false,
    };
    let text = transcribe_cloud(&settings, None, 16000, &[0i16; 320], LangMode::Auto).await.unwrap();
    assert_eq!(text, "привет git status");
  }

  #[test]
  fn stt_settings_round_trip_and_validation() {
    let mut s = SttSettings::default();
    assert!(!s.llm.enabled);
    assert_eq!(s.llm.model, "qwen2.5:7b");
    assert_eq!(s.send_phrases, "");

    s.send_phrases = "  fire, go ahead  ".to_owned();
    s.llm.enabled = true;
    s.llm.base_url = "http://127.0.0.1:11434/v1".to_owned();
    s.llm.model = "  ".to_owned();
    s.llm.resolve_commands = true;
    s.llm.polish_dictation = false;

    let validated = validate(&s).unwrap();
    assert_eq!(validated.send_phrases, "fire, go ahead");
    assert_eq!(validated.llm.model, "qwen2.5:7b");

    let json = serde_json::to_string(&validated).unwrap();
    let decoded: SttSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.send_phrases, "fire, go ahead");
    assert!(decoded.llm.enabled);
    assert_eq!(decoded.llm.base_url, "http://127.0.0.1:11434/v1");
    assert!(!decoded.llm.polish_dictation);

    let mut bad = SttSettings::default();
    bad.llm.enabled = true;
    bad.llm.base_url = String::new();
    assert!(validate(&bad).is_err());
  }

  #[test]
  fn builtin_model_is_optional_and_never_fails_validation() {
    let old_json = r#"{"llm":{"enabled":true,"baseUrl":"http://127.0.0.1:11434/v1","model":"m"}}"#;
    let old: SttSettings = serde_json::from_str(old_json).unwrap();
    assert_eq!(old.llm.builtin_model, "");
    assert!(validate(&old).is_ok());

    let mut s = SttSettings::default();
    s.llm.enabled = true;
    s.llm.builtin_model = "  custom:mine.gguf  ".to_owned();
    let validated = validate(&s).unwrap();
    assert_eq!(validated.llm.builtin_model, "custom:mine.gguf");
    assert!(validated.llm.base_url.is_empty());

    s.llm.builtin_model = "x".repeat(600);
    assert_eq!(validate(&s).unwrap().llm.builtin_model.chars().count(), 512);

    let json = serde_json::to_string(&validated).unwrap();
    assert!(json.contains("\"builtinModel\":\"custom:mine.gguf\""));
    let decoded: SttSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.llm.builtin_model, "custom:mine.gguf");
  }

  #[test]
  fn builtin_endpoint_passes_llm_chat_address_rules() {
    assert!(chat_completions_endpoint("http://127.0.0.1:54321/v1", false).is_ok());
  }

  #[test]
  fn suggest_commands_consent_defaults_off_and_round_trips() {
    let old: SttSettings = serde_json::from_str(r#"{"llm":{"enabled":true,"baseUrl":"http://127.0.0.1:11434/v1"}}"#).unwrap();
    assert!(!old.llm.suggest_commands);
    assert_eq!(old.llm.suggest_commands_origin, "");

    let mut s = SttSettings::default();
    s.llm.enabled = true;
    s.llm.base_url = "http://127.0.0.1:11434/v1".to_owned();
    s.llm.suggest_commands = true;
    s.llm.suggest_commands_origin = "  http://127.0.0.1:11434  ".to_owned();
    let v = validate(&s).unwrap();
    assert_eq!(v.llm.suggest_commands_origin, "http://127.0.0.1:11434");
    let json = serde_json::to_string(&v).unwrap();
    assert!(json.contains("\"suggestCommands\":true") && json.contains("\"suggestCommandsOrigin\":\"http://127.0.0.1:11434\""));

    s.llm.suggest_commands = false;
    assert_eq!(validate(&s).unwrap().llm.suggest_commands_origin, "");
  }

  #[test]
  fn llm_chat_body_carries_max_tokens() {
    let v: serde_json::Value = serde_json::from_slice(&llm_chat_body("m", "s", "u", 64).unwrap()).unwrap();
    assert_eq!(v["max_tokens"], 64);
    assert_eq!(v["messages"][1]["content"], "u");
  }

  #[test]
  fn think_blocks_are_stripped() {
    assert_eq!(strip_think("<think>a\nb</think>\n{\"x\":1}"), "{\"x\":1}");
    assert_eq!(strip_think("one<think>x</think> two<think>y</think> three"), "one two three");
    assert_eq!(strip_think("answer<think>never closed"), "answer");
    assert_eq!(strip_think("plain"), "plain");
  }

  #[tokio::test]
  async fn llm_chat_long_strips_think_and_sends_max_tokens() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
      if let Ok((mut stream, _)) = listener.accept() {
        let mut buf = [0u8; 8192];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        assert!(req.starts_with("POST /v1/chat/completions HTTP/1.1"), "{req}");
        assert!(req.contains("\"max_tokens\":700"), "{req}");
        let body = r#"{"choices":[{"message":{"content":"<think>hmm</think>done"},"finish_reason":"stop"}]}"#;
        let _ = write!(
          stream,
          "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
          body.len(),
          body
        );
      }
    });
    let settings = VoiceLlmSettings {
      enabled: true,
      base_url: format!("http://127.0.0.1:{port}"),
      ..VoiceLlmSettings::default()
    };
    let reply = llm_chat_long(&settings, None, "s", "u", 60_000, 700).await.unwrap();
    assert_eq!(reply, "done");
  }

  #[tokio::test]
  async fn loopback_targets_have_no_remote_host_and_invalid_ones_are_rejected() {
    assert_eq!(remote_host("http://127.0.0.1:8080/v1", false).await.unwrap(), None);
    assert_eq!(remote_host("http://localhost:8080/v1", false).await.unwrap(), None);
    assert!(remote_host("http://100.64.1.2:8080/v1", false).await.is_err());
    assert_eq!(
      remote_host("http://100.64.1.2:8080/v1", true).await.unwrap().as_deref(),
      Some("100.64.1.2")
    );
  }
}
