#[cfg(any(target_os = "macos", test))]
pub mod appmatch;
#[cfg(any(target_os = "macos", test))]
pub mod cleanup;
#[cfg(any(target_os = "macos", test))]
pub mod dictionary;
#[cfg(any(target_os = "macos", test))]
pub mod insert;
#[cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]
pub mod media_pause;
#[cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]
pub mod pill;
#[cfg(any(target_os = "macos", test))]
pub mod modes;
#[cfg(any(target_os = "macos", test))]
pub mod router;
#[cfg(any(target_os = "macos", test))]
pub mod snippets;
pub mod stats;
pub mod types;

#[cfg(target_os = "macos")]
mod capture;
#[cfg(target_os = "macos")]
mod hotkey;
#[cfg(target_os = "macos")]
mod permission;
#[cfg(target_os = "macos")]
mod pipeline;
#[cfg(target_os = "macos")]
mod real;
#[cfg(target_os = "macos")]
mod settings;
#[cfg(target_os = "macos")]
mod state;

use serde::Serialize;
use tauri::{AppHandle, Runtime};

pub use stats::DictationStats;
pub use types::SystemVoiceSettings;

#[cfg(target_os = "macos")]
const STATE_EVENT: &str = "manager://system-voice-state";
#[cfg(target_os = "macos")]
pub const ACTION_REQUEST_EVENT: &str = "system-voice://action-request";

#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionRequestPayload {
  pub id: String,
  pub transcript: String,
  pub default_page: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemVoiceStatus {
  pub supported: bool,
  pub state: &'static str,
  pub mic: &'static str,
  pub accessibility: bool,
  pub hotkey_ok: bool,
  pub hotkey_error: Option<String>,
  pub action_hotkey_ok: bool,
  pub action_hotkey_error: Option<String>,
  pub last_error: Option<String>,
  pub last_command: Option<String>,
  pub engine_ready: bool,
  pub can_retry: bool,
}

#[cfg(not(target_os = "macos"))]
impl SystemVoiceStatus {
  fn unsupported() -> Self {
    Self {
      supported: false,
      state: "idle",
      mic: "undetermined",
      accessibility: false,
      hotkey_ok: false,
      hotkey_error: None,
      action_hotkey_ok: false,
      action_hotkey_error: None,
      last_error: None,
      last_command: None,
      engine_ready: false,
      can_retry: false,
    }
  }
}

#[cfg(target_os = "macos")]
mod runtime;
#[cfg(target_os = "macos")]
pub use runtime::{on_menu_event, setup, tray_items, SystemVoiceState};

#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub struct SystemVoiceState {
  _private: (),
}

#[cfg(not(target_os = "macos"))]
pub fn setup<R: Runtime>(_app: &AppHandle<R>) {}

#[cfg(target_os = "macos")]
use runtime::{action_result, apply, input_devices, request_permission, retry_last, set_in_app_voice_active, status};

#[tauri::command]
pub async fn system_voice_apply<R: Runtime>(app: AppHandle<R>, settings: SystemVoiceSettings) -> Result<SystemVoiceStatus, String> {
  #[cfg(target_os = "macos")]
  return tauri::async_runtime::spawn_blocking(move || apply(&app, settings)).await.map_err(|e| e.to_string())?;
  #[cfg(not(target_os = "macos"))]
  {
    let _ = (app, settings);
    Ok(SystemVoiceStatus::unsupported())
  }
}

#[tauri::command]
pub async fn system_voice_status<R: Runtime>(app: AppHandle<R>) -> Result<SystemVoiceStatus, String> {
  #[cfg(target_os = "macos")]
  return tauri::async_runtime::spawn_blocking(move || status(&app)).await.map_err(|e| e.to_string());
  #[cfg(not(target_os = "macos"))]
  {
    let _ = app;
    Ok(SystemVoiceStatus::unsupported())
  }
}

#[tauri::command]
pub async fn system_voice_request_permission<R: Runtime>(app: AppHandle<R>, kind: String) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  return tauri::async_runtime::spawn_blocking(move || request_permission(&app, &kind)).await.map_err(|e| e.to_string())?;
  #[cfg(not(target_os = "macos"))]
  {
    let _ = (app, kind);
    Err("system voice is available on macOS only".to_owned())
  }
}

#[tauri::command]
pub async fn system_voice_input_devices() -> Result<Vec<String>, String> {
  #[cfg(target_os = "macos")]
  return tauri::async_runtime::spawn_blocking(input_devices).await.map_err(|e| e.to_string());
  #[cfg(not(target_os = "macos"))]
  Ok(Vec::new())
}

#[tauri::command]
pub async fn system_voice_stats<R: Runtime>(app: AppHandle<R>, period: String) -> Result<DictationStats, String> {
  tauri::async_runtime::spawn_blocking(move || stats::query_for_app(&app, &period))
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn system_voice_history_clear<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
  tauri::async_runtime::spawn_blocking(move || stats::clear_for_app(&app))
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn system_voice_set_in_app_voice_active<R: Runtime>(app: AppHandle<R>, active: bool) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  {
    set_in_app_voice_active(&app, active);
    Ok(())
  }
  #[cfg(not(target_os = "macos"))]
  {
    let _ = (app, active);
    Ok(())
  }
}

#[tauri::command]
pub async fn system_voice_retry_last<R: Runtime>(app: AppHandle<R>) -> Result<SystemVoiceStatus, String> {
  #[cfg(target_os = "macos")]
  return tauri::async_runtime::spawn_blocking(move || retry_last(&app)).await.map_err(|e| e.to_string())?;
  #[cfg(not(target_os = "macos"))]
  {
    let _ = app;
    Ok(SystemVoiceStatus::unsupported())
  }
}

#[tauri::command]
pub async fn system_voice_action_result<R: Runtime>(
  app: AppHandle<R>,
  id: String,
  ok: bool,
  message: String,
) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  return tauri::async_runtime::spawn_blocking(move || action_result(&app, &id, ok, &message))
    .await
    .map_err(|e| e.to_string())?;
  #[cfg(not(target_os = "macos"))]
  {
    let _ = (app, id, ok, message);
    Ok(())
  }
}
