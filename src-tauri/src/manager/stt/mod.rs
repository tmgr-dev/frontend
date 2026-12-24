pub mod cloud;
pub mod denoiser_pack;
#[cfg(unix)]
pub mod ipc;
pub mod llm_runtime;
pub mod pack;

#[cfg_attr(not(any(target_os = "macos", target_os = "linux", all(target_os = "windows", target_arch = "x86_64"))), path = "denoiser_stub.rs")]
pub mod denoiser;

#[cfg_attr(not(any(target_os = "macos", target_os = "linux", all(target_os = "windows", target_arch = "x86_64"))), path = "engine_stub.rs")]
pub mod engine;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use base64::Engine as _;
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use super::emit_to_manager_windows;
use cloud::{SttSettingsInput, SttSettingsView};
use engine::LangMode;
use pack::ModelId;

const PROGRESS_EVENT: &str = "manager://stt-progress";
const DENOISER_PROGRESS_EVENT: &str = "manager://stt-denoiser-progress";
const MIN_SAMPLE_RATE: u32 = 8_000;
const MAX_SAMPLE_RATE: u32 = 48_000;
const MAX_AUDIO_SECONDS: u32 = 60;
const MAX_AUDIO_SAMPLES: usize = (16_000 * MAX_AUDIO_SECONDS) as usize;
const MAX_PCM_BYTES: usize = MAX_AUDIO_SAMPLES * 2;
const MAX_PCM_B64_LEN: usize = MAX_PCM_BYTES.div_ceil(3) * 4 + 16;

#[derive(Default)]
pub struct SttState {
  active_engine: Mutex<Option<(ModelId, LangMode, Arc<engine::Engine>)>>,
  model_lifecycle: Mutex<()>,
  install: Mutex<Option<(ModelId, Arc<AtomicBool>)>>,
  denoiser_offline: Mutex<Option<Arc<denoiser::OfflineDenoiser>>>,
  denoiser_lifecycle: Mutex<()>,
  denoiser_install: Mutex<Option<Arc<AtomicBool>>>,
  denoise_enabled: AtomicBool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
  pub model: &'static str,
  pub label: &'static str,
  pub supported: bool,
  pub installed: bool,
  pub installing: bool,
  pub size_bytes: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
  model: &'static str,
  received: u64,
  total: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeResult {
  pub text: String,
  pub engine: String,
  pub duration_ms: u64,
}

pub(super) fn dir_of<R: Runtime>(app: &AppHandle<R>, model: ModelId) -> Result<PathBuf, String> {
  app.path().app_data_dir().map(|d| pack::pack_dir(&d, model)).map_err(|e| e.to_string())
}

fn denoiser_dir_of<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
  app.path().app_data_dir().map(|d| denoiser_pack::denoiser_dir(&d)).map_err(|e| e.to_string())
}

pub(super) fn denoiser_installed<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
  if !denoiser::SUPPORTED {
    return Ok(false);
  }
  let dir = denoiser_dir_of(app)?;
  Ok(pack::is_installed(&dir, &denoiser_pack::DENOISER_FILES)
    || dir.join(denoiser_pack::DENOISER_FAST_OVERRIDE_FILE).is_file())
}

pub(super) fn offline_denoiser_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<denoiser::OfflineDenoiser>, String> {
  let state = app.state::<SttState>();
  {
    let guard = state.denoiser_offline.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(d) = guard.as_ref() {
      return Ok(d.clone());
    }
  }
  let _lifecycle = state.denoiser_lifecycle.lock().unwrap_or_else(|e| e.into_inner());
  {
    let guard = state.denoiser_offline.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(d) = guard.as_ref() {
      return Ok(d.clone());
    }
  }
  if !denoiser_installed(app)? {
    return Err("speech denoiser is not installed".to_owned());
  }
  let dir = denoiser_dir_of(app)?;
  let loaded = Arc::new(denoiser::OfflineDenoiser::load(&dir)?);
  let mut guard = state.denoiser_offline.lock().unwrap_or_else(|e| e.into_inner());
  *guard = Some(loaded.clone());
  Ok(loaded)
}

pub fn is_denoise_enabled<R: Runtime>(app: &AppHandle<R>) -> bool {
  app
    .try_state::<SttState>()
    .is_some_and(|s| s.denoise_enabled.load(Ordering::Relaxed))
}

pub fn sync_denoise_enabled<R: Runtime>(app: &AppHandle<R>) {
  if let Ok(settings) = cloud::load_settings(app) {
    if let Some(state) = app.try_state::<SttState>() {
      state.denoise_enabled.store(settings.denoise_enabled, Ordering::Relaxed);
    }
  }
}

pub fn open_streaming_denoiser<R: Runtime>(app: &AppHandle<R>) -> Option<denoiser::StreamingDenoiser> {
  if !denoiser::SUPPORTED || !is_denoise_enabled(app) {
    return None;
  }
  if !denoiser_installed(app).unwrap_or(false) {
    return None;
  }
  let dir = denoiser_dir_of(app).ok()?;
  denoiser::StreamingDenoiser::load(&dir).ok()
}

fn decode_pcm16_b64(b64: &str, sample_rate: u32) -> Result<Vec<i16>, String> {
  if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
    return Err(format!("unsupported sample rate: {sample_rate} Hz"));
  }
  if b64.len() > MAX_PCM_B64_LEN {
    return Err("audio segment exceeds maximum allowed duration".to_owned());
  }
  let raw = base64::engine::general_purpose::STANDARD
    .decode(b64.trim())
    .map_err(|e| format!("invalid audio payload: {e}"))?;
  if raw.is_empty() || raw.len() % 2 != 0 {
    return Err("audio payload must contain 16-bit PCM samples".to_owned());
  }
  let max_samples = (sample_rate as usize)
    .saturating_mul(MAX_AUDIO_SECONDS as usize)
    .min(MAX_AUDIO_SAMPLES);
  let samples: Vec<i16> = raw.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect();
  if samples.len() > max_samples {
    return Err("audio segment exceeds maximum allowed duration".to_owned());
  }
  Ok(samples)
}

pub(super) fn pcm16_to_f32(samples: &[i16]) -> Vec<f32> {
  samples.iter().map(|&s| f32::from(s) / 32768.0).collect()
}

fn cache_lang_for(model: ModelId, lang: LangMode) -> LangMode {
  match pack::spec(model).kind {
    pack::PackKind::Whisper { .. } => lang,
    pack::PackKind::NemoTransducer { .. } => LangMode::Auto,
  }
}

fn maybe_denoise_samples(
  samples: Vec<i16>,
  enabled: bool,
  denoise: impl FnOnce(&[i16]) -> Result<Vec<i16>, String>,
) -> Vec<i16> {
  if !enabled {
    return samples;
  }
  match denoise(&samples) {
    Ok(clean) if !clean.is_empty() => clean,
    _ => samples,
  }
}

pub(super) fn engine_of<R: Runtime>(app: &AppHandle<R>, model: ModelId, lang: LangMode) -> Result<Arc<engine::Engine>, String> {
  let lang = cache_lang_for(model, lang);
  let state = app.state::<SttState>();
  {
    let guard = state.active_engine.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((m, l, eng)) = guard.as_ref() {
      if *m == model && *l == lang {
        return Ok(eng.clone());
      }
    }
  }
  let _lifecycle = state.model_lifecycle.lock().unwrap_or_else(|e| e.into_inner());
  {
    let guard = state.active_engine.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((m, l, eng)) = guard.as_ref() {
      if *m == model && *l == lang {
        return Ok(eng.clone());
      }
    }
  }
  let dir = dir_of(app, model)?;
  if !pack::is_installed(&dir, pack::spec(model).files) {
    return Err(format!("{} is not installed", model.label()));
  }
  let loaded = Arc::new(engine::Engine::load(&dir, model, lang)?);
  let mut guard = state.active_engine.lock().unwrap_or_else(|e| e.into_inner());
  *guard = Some((model, lang, loaded.clone()));
  Ok(loaded)
}

#[tauri::command]
pub async fn manager_stt_models<R: Runtime>(app: AppHandle<R>) -> Result<Vec<ModelStatus>, String> {
  let installing_model = app
    .state::<SttState>()
    .install
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .as_ref()
    .map(|(m, _)| *m);
  let mut out = Vec::with_capacity(ModelId::ALL.len());
  for model in ModelId::ALL {
    let spec = pack::spec(model);
    let dir = dir_of(&app, model)?;
    out.push(ModelStatus {
      model: model.code(),
      label: model.label(),
      supported: engine::SUPPORTED,
      installed: engine::SUPPORTED && pack::is_installed(&dir, spec.files),
      installing: installing_model == Some(model),
      size_bytes: pack::total_size(spec.files),
    });
  }
  Ok(out)
}

#[tauri::command]
pub async fn manager_stt_install<R: Runtime>(app: AppHandle<R>, model: Option<String>) -> Result<(), String> {
  let model = ModelId::parse(model.as_deref())?;
  if !engine::SUPPORTED {
    return Err("local speech recognition is not available on this platform".to_owned());
  }
  let spec = pack::spec(model);
  let dir = dir_of(&app, model)?;
  let cancel = Arc::new(AtomicBool::new(false));
  {
    let state = app.state::<SttState>();
    let mut slot = state.install.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_some() {
      return Err("a speech model is already being downloaded".to_owned());
    }
    *slot = Some((model, cancel.clone()));
  }
  let last_percent = AtomicU64::new(u64::MAX);
  let emitter = app.clone();
  let result = pack::install(&dir, spec.base_url, spec.files, &cancel, &move |received, total| {
    let percent = (received * 100).checked_div(total).unwrap_or(0);
    if last_percent.swap(percent, Ordering::Relaxed) != percent {
      emit_to_manager_windows(
        &emitter,
        PROGRESS_EVENT,
        Progress { model: model.code(), received, total },
      );
    }
  })
  .await;
  {
    let state = app.state::<SttState>();
    let mut slot = state.install.lock().unwrap_or_else(|e| e.into_inner());
    *slot = None;
  }
  result
}

#[tauri::command]
pub fn manager_stt_cancel_install<R: Runtime>(app: AppHandle<R>, model: Option<String>) {
  let Ok(model) = ModelId::parse(model.as_deref()) else { return };
  let state = app.state::<SttState>();
  let slot = state.install.lock().unwrap_or_else(|e| e.into_inner());
  if let Some((installing, cancel)) = slot.as_ref() {
    if *installing == model {
      cancel.store(true, Ordering::SeqCst);
    }
  }
}

#[tauri::command]
pub async fn manager_stt_remove<R: Runtime>(app: AppHandle<R>, model: Option<String>) -> Result<(), String> {
  let model = ModelId::parse(model.as_deref())?;
  let dir = dir_of(&app, model)?;
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<SttState>();
    let _lifecycle = state.model_lifecycle.lock().unwrap_or_else(|e| e.into_inner());
    if state.install.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
      return Err("a speech model is currently being downloaded".to_owned());
    }
    {
      let mut guard = state.active_engine.lock().unwrap_or_else(|e| e.into_inner());
      if guard.as_ref().is_some_and(|(m, _, _)| *m == model) {
        *guard = None;
      }
    }
    pack::remove(&dir)
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn manager_stt_denoiser_status<R: Runtime>(app: AppHandle<R>) -> Result<ModelStatus, String> {
  let installing = app
    .state::<SttState>()
    .denoiser_install
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .is_some();
  let installed = denoiser_installed(&app)?;
  Ok(ModelStatus {
    model: denoiser_pack::DENOISER_CODE,
    label: denoiser_pack::DENOISER_LABEL,
    supported: denoiser::SUPPORTED,
    installed,
    installing,
    size_bytes: pack::total_size(&denoiser_pack::DENOISER_FILES),
  })
}

#[tauri::command]
pub async fn manager_stt_denoiser_install<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
  if !denoiser::SUPPORTED {
    return Err("speech denoising is not available on this platform".to_owned());
  }
  let dir = denoiser_dir_of(&app)?;
  let cancel = Arc::new(AtomicBool::new(false));
  {
    let state = app.state::<SttState>();
    let mut slot = state.denoiser_install.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_some() {
      return Err("the speech denoiser is already being downloaded".to_owned());
    }
    *slot = Some(cancel.clone());
  }
  let last_percent = AtomicU64::new(u64::MAX);
  let emitter = app.clone();
  let result = pack::install(
    &dir,
    denoiser_pack::DENOISER_BASE_URL,
    &denoiser_pack::DENOISER_FILES,
    &cancel,
    &move |received, total| {
      let percent = (received * 100).checked_div(total).unwrap_or(0);
      if last_percent.swap(percent, Ordering::Relaxed) != percent {
        emit_to_manager_windows(
          &emitter,
          DENOISER_PROGRESS_EVENT,
          Progress { model: denoiser_pack::DENOISER_CODE, received, total },
        );
      }
    },
  )
  .await;
  {
    let state = app.state::<SttState>();
    let mut slot = state.denoiser_install.lock().unwrap_or_else(|e| e.into_inner());
    *slot = None;
  }
  result
}

#[tauri::command]
pub fn manager_stt_denoiser_cancel_install<R: Runtime>(app: AppHandle<R>) {
  let state = app.state::<SttState>();
  let slot = state.denoiser_install.lock().unwrap_or_else(|e| e.into_inner());
  if let Some(cancel) = slot.as_ref() {
    cancel.store(true, Ordering::SeqCst);
  }
}

#[tauri::command]
pub async fn manager_stt_denoiser_remove<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
  let dir = denoiser_dir_of(&app)?;
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<SttState>();
    let _lifecycle = state.denoiser_lifecycle.lock().unwrap_or_else(|e| e.into_inner());
    if state.denoiser_install.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
      return Err("the speech denoiser is currently being downloaded".to_owned());
    }
    {
      let mut guard = state.denoiser_offline.lock().unwrap_or_else(|e| e.into_inner());
      *guard = None;
    }
    pack::remove(&dir)
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn manager_stt_settings_get<R: Runtime>(app: AppHandle<R>) -> Result<SttSettingsView, String> {
  tauri::async_runtime::spawn_blocking(move || {
    let settings = cloud::load_settings(&app)?;
    if let Some(state) = app.try_state::<SttState>() {
      state.denoise_enabled.store(settings.denoise_enabled, Ordering::Relaxed);
    }
    let has_api_key = if settings.cloud.base_url.is_empty() {
      false
    } else {
      cloud::get_api_key_for_base(&settings.cloud.base_url).ok().flatten().is_some()
    };
    let has_llm_api_key = if settings.llm.base_url.is_empty() {
      false
    } else {
      cloud::get_llm_api_key_for_base(&settings.llm.base_url).ok().flatten().is_some()
    };
    Ok(SttSettingsView { settings, has_api_key, has_llm_api_key })
  })
  .await
  .map_err(|e| e.to_string())?
}

fn builtin_target(settings: &cloud::SttSettings) -> Option<&str> {
  Some(settings.llm.builtin_model.as_str()).filter(|m| settings.llm.enabled && !m.is_empty())
}

#[tauri::command]
pub async fn manager_stt_settings_set<R: Runtime>(app: AppHandle<R>, input: SttSettingsInput) -> Result<SttSettingsView, String> {
  tauri::async_runtime::spawn_blocking(move || {
    let validated = cloud::validate(&input.settings)?;
    if let Some(key) = input.api_key {
      if !validated.cloud.base_url.is_empty() {
        cloud::set_api_key_for_base(&validated.cloud.base_url, &key)?;
      }
    }
    if let Some(key) = input.llm_api_key {
      if !validated.llm.base_url.is_empty() {
        cloud::set_llm_api_key_for_base(&validated.llm.base_url, &key)?;
      }
    }
    let previous = cloud::load_settings(&app)?;
    cloud::save_settings(&app, &validated)?;
    if let Some(state) = app.try_state::<SttState>() {
      state.denoise_enabled.store(validated.denoise_enabled, Ordering::Relaxed);
    }
    let builtin = builtin_target(&validated);
    if builtin != builtin_target(&previous) {
      llm_runtime::apply_voice_llm_target(&app, builtin);
    }
    let has_api_key = if validated.cloud.base_url.is_empty() {
      false
    } else {
      cloud::get_api_key_for_base(&validated.cloud.base_url).ok().flatten().is_some()
    };
    let has_llm_api_key = if validated.llm.base_url.is_empty() {
      false
    } else {
      cloud::get_llm_api_key_for_base(&validated.llm.base_url).ok().flatten().is_some()
    };
    Ok(SttSettingsView { settings: validated, has_api_key, has_llm_api_key })
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn manager_stt_llm_chat<R: Runtime>(
  app: AppHandle<R>,
  system_prompt: String,
  user_prompt: String,
  timeout_ms: Option<u64>,
) -> Result<String, String> {
  let (settings, api_key) = tauri::async_runtime::spawn_blocking({
    let app = app.clone();
    move || -> Result<_, String> {
      let settings = cloud::load_settings(&app)?;
      let builtin = settings.llm.enabled && !settings.llm.builtin_model.is_empty();
      let api_key = if builtin || settings.llm.base_url.is_empty() {
        None
      } else {
        cloud::get_llm_api_key_for_base(&settings.llm.base_url)?
      };
      Ok((settings, api_key))
    }
  })
  .await
  .map_err(|e| e.to_string())??;
  if settings.llm.enabled && !settings.llm.builtin_model.is_empty() {
    let Some((base_url, key)) = llm_runtime::running_credentials(&app, &settings.llm.builtin_model) else {
      llm_runtime::start_in_background_if_installed(&app, &settings.llm.builtin_model, true);
      return Err("the built-in Voice LLM is not running yet".to_owned());
    };
    let mut llm = settings.llm.clone();
    llm.base_url = base_url;
    llm.allow_remote = false;
    return cloud::llm_chat(&llm, Some(key), &system_prompt, &user_prompt, timeout_ms.unwrap_or(2500)).await;
  }
  cloud::llm_chat(&settings.llm, api_key, &system_prompt, &user_prompt, timeout_ms.unwrap_or(2500)).await
}

#[tauri::command]
pub async fn manager_stt_transcribe<R: Runtime>(
  app: AppHandle<R>,
  audio_pcm_b64: String,
  sample_rate: u32,
  language: Option<String>,
  prompt: Option<String>,
) -> Result<TranscribeResult, String> {
  let started = Instant::now();
  let samples_i16 = decode_pcm16_b64(&audio_pcm_b64, sample_rate)?;
  let mut result = transcribe_samples(app, samples_i16, sample_rate, language, prompt).await?;
  result.duration_ms = started.elapsed().as_millis() as u64;
  Ok(result)
}

pub(crate) async fn transcribe_samples<R: Runtime>(
  app: AppHandle<R>,
  samples_i16: Vec<i16>,
  sample_rate: u32,
  language: Option<String>,
  prompt: Option<String>,
) -> Result<TranscribeResult, String> {
  let started = Instant::now();
  let settings = tauri::async_runtime::spawn_blocking({
    let app = app.clone();
    move || cloud::load_settings(&app)
  })
  .await
  .map_err(|e| e.to_string())??;
  let samples_i16 = if settings.denoise_enabled && denoiser::SUPPORTED {
    let app_for_denoise = app.clone();
    let raw_for_denoise = samples_i16;
    tauri::async_runtime::spawn_blocking(move || {
      maybe_denoise_samples(raw_for_denoise, true, |raw| {
        offline_denoiser_of(&app_for_denoise)?.denoise_pcm16(raw, sample_rate)
      })
    })
    .await
    .map_err(|e| e.to_string())?
  } else {
    samples_i16
  };
  let lang = LangMode::parse(language.as_deref().or(Some(&settings.language)))?;
  if settings.engine == "cloud" {
    let base_url = settings.cloud.base_url.clone();
    let api_key = tauri::async_runtime::spawn_blocking(move || cloud::get_api_key_for_base(&base_url))
      .await
      .map_err(|e| e.to_string())??;
    let text = cloud::transcribe_cloud_with_prompt(&settings.cloud, api_key, sample_rate, &samples_i16, lang, prompt.as_deref()).await?;
    return Ok(TranscribeResult {
      text,
      engine: "cloud".to_owned(),
      duration_ms: started.elapsed().as_millis() as u64,
    });
  }
  let model = ModelId::parse(Some(&settings.local_model))?;
  let text = tauri::async_runtime::spawn_blocking(move || {
    let eng = engine_of(&app, model, lang)?;
    let samples_f32 = pcm16_to_f32(&samples_i16);
    eng.transcribe(sample_rate as i32, &samples_f32)
  })
  .await
  .map_err(|e| e.to_string())??;
  Ok(TranscribeResult {
    text,
    engine: format!("local:{}", model.code()),
    duration_ms: started.elapsed().as_millis() as u64,
  })
}

#[cfg(target_os = "macos")]
pub(crate) fn local_engine_ready<R: Runtime>(app: &AppHandle<R>) -> bool {
  let Ok(settings) = cloud::load_settings(app) else { return false };
  let Ok(model) = ModelId::parse(Some(&settings.local_model)) else { return false };
  let Ok(dir) = dir_of(app, model) else { return false };
  settings.engine != "cloud" && engine::SUPPORTED && pack::is_installed(&dir, pack::spec(model).files)
}

#[cfg(target_os = "macos")]
pub(crate) fn preload_local_engine<R: Runtime>(app: &AppHandle<R>) {
  let Ok(settings) = cloud::load_settings(app) else { return };
  if settings.engine == "cloud" {
    return;
  }
  let (Ok(model), Ok(lang)) = (ModelId::parse(Some(&settings.local_model)), LangMode::parse(Some(&settings.language))) else { return };
  if let Err(error) = engine_of(app, model, lang) {
    log::warn!("[system-voice] model preload failed: {error}");
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn builtin_target_only_changes_with_the_enabled_model() {
    let mut s = cloud::SttSettings::default();
    assert_eq!(builtin_target(&s), None);
    s.llm.builtin_model = "qwen".to_owned();
    assert_eq!(builtin_target(&s), None);
    s.llm.enabled = true;
    assert_eq!(builtin_target(&s), Some("qwen"));
    let before = builtin_target(&s).map(str::to_owned);
    s.language = "ru".to_owned();
    s.llm.base_url = "http://127.0.0.1:1/v1".to_owned();
    assert_eq!(builtin_target(&s).map(str::to_owned), before);
    s.llm.builtin_model = "other".to_owned();
    assert_ne!(builtin_target(&s).map(str::to_owned), before);
  }

  #[test]
  fn every_stt_command_is_granted_only_to_the_manager_window() {
    let build = include_str!("../../../build.rs");
    let capability = include_str!("../../../capabilities/manager.json");
    let commands: Vec<&str> = build
      .lines()
      .filter_map(|l| l.trim().strip_prefix('"'))
      .filter_map(|l| l.strip_suffix("\","))
      .filter(|c| c.starts_with("manager_stt_"))
      .collect();
    assert!(commands.len() >= 7, "{commands:?}");
    for command in commands {
      let permission = format!("\"allow-{}\"", command.replace('_', "-"));
      assert!(capability.contains(&permission), "{permission} missing in manager.json");
    }
  }

  #[test]
  fn decode_pcm16_enforces_rate_and_duration_bounds() {
    assert!(decode_pcm16_b64("AAAA", 4000).is_err());
    assert!(decode_pcm16_b64("AAAA", 96000).is_err());
    assert!(decode_pcm16_b64("", 16000).is_err());
    let valid = base64::engine::general_purpose::STANDARD.encode([0u8, 0u8, 0x00, 0x40]);
    let samples = decode_pcm16_b64(&valid, 16000).unwrap();
    assert_eq!(samples, vec![0i16, 16384i16]);
  }

  #[test]
  fn cache_lang_is_language_independent_for_gigaam() {
    assert_eq!(cache_lang_for(ModelId::Base, LangMode::Ru), LangMode::Ru);
    assert_eq!(cache_lang_for(ModelId::Turbo, LangMode::En), LangMode::En);
    assert_eq!(cache_lang_for(ModelId::GigaAm, LangMode::Ru), LangMode::Auto);
    assert_eq!(cache_lang_for(ModelId::GigaAm, LangMode::En), LangMode::Auto);
  }

  #[test]
  fn denoiser_runs_before_stt_when_enabled_and_falls_back_safely() {
    let raw = vec![100i16, -200, 300];
    let cleaned = maybe_denoise_samples(raw.clone(), true, |_| Ok(vec![10, -20, 30]));
    assert_eq!(cleaned, vec![10, -20, 30]);

    let skipped = maybe_denoise_samples(raw.clone(), false, |_| panic!("denoiser must not run when disabled"));
    assert_eq!(skipped, raw);

    let on_err = maybe_denoise_samples(raw.clone(), true, |_| Err("not installed".to_owned()));
    assert_eq!(on_err, raw);

    let on_empty = maybe_denoise_samples(raw.clone(), true, |_| Ok(Vec::new()));
    assert_eq!(on_empty, raw);
  }
}
