use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, Runtime, WebviewWindow, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::recorder;

pub const LABEL: &str = "recorder-overlay";
pub const TRAY_TOGGLE_ID: &str = "recorder-toggle";
pub const TRAY_MUTE_ID: &str = "recorder-mute";
const VISIBLE_EVENT: &str = "recorder-overlay://visible";
const EXPANDED_EVENT: &str = "recorder-overlay://expanded";
const OPEN_MEETINGS_EVENT: &str = "recorder://open-meetings";
const OPEN_INSIGHTS_EVENT: &str = "recorder://open-insights";
const FILE: &str = "recorder-overlay.json";
const EXPANDED: (f64, f64) = (380.0, 440.0);
const COLLAPSED: (f64, f64) = (296.0, 48.0);
const MARGIN: i32 = 16;
const SAVE_DELAY: Duration = Duration::from_millis(600);
const TICK: Duration = Duration::from_secs(1);

pub type Rect = (i32, i32, i32, i32);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
  pub x: Option<i32>,
  pub y: Option<i32>,
  pub shortcut_start: String,
  pub shortcut_mute: String,
  pub consent: bool,
}

static CONSENT: AtomicBool = AtomicBool::new(false);

pub fn consent_given() -> bool {
  CONSENT.load(Ordering::SeqCst)
}

pub fn start_allowed(recording: bool, supported: bool, consent: bool) -> bool {
  recording || (supported && consent)
}

pub struct OverlayState {
  generation: AtomicU64,
  collapsed: AtomicBool,
  visible: AtomicBool,
}

impl Default for OverlayState {
  fn default() -> Self {
    Self {
      generation: AtomicU64::new(0),
      collapsed: AtomicBool::new(true),
      visible: AtomicBool::new(false),
    }
  }
}

pub fn parse_settings(text: &str) -> Settings {
  serde_json::from_str(text).unwrap_or_default()
}

fn settings_path(dir: &Path) -> PathBuf {
  dir.join(FILE)
}

fn load(dir: &Path) -> Settings {
  std::fs::read_to_string(settings_path(dir))
    .map(|text| parse_settings(&text))
    .unwrap_or_default()
}

fn save(dir: &Path, settings: &Settings) -> Result<(), String> {
  std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
  let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
  std::fs::write(settings_path(dir), text).map_err(|e| e.to_string())
}

fn overlap(pos: (i32, i32), size: (i32, i32), area: Rect) -> i64 {
  let w = (pos.0 + size.0).min(area.0 + area.2) - pos.0.max(area.0);
  let h = (pos.1 + size.1).min(area.1 + area.3) - pos.1.max(area.1);
  if w <= 0 || h <= 0 {
    0
  } else {
    i64::from(w) * i64::from(h)
  }
}

fn fit(value: i32, start: i32, extent: i32, len: i32) -> i32 {
  value.min(start + extent - len).max(start)
}

pub fn clamp_position(pos: (i32, i32), size: (i32, i32), areas: &[Rect]) -> Option<(i32, i32)> {
  let area = areas
    .iter()
    .copied()
    .map(|a| (overlap(pos, size, a), a))
    .filter(|(o, _)| *o > 0)
    .max_by_key(|(o, _)| *o)
    .map(|(_, a)| a)?;
  Some((fit(pos.0, area.0, area.2, size.0), fit(pos.1, area.1, area.3, size.1)))
}

pub fn default_position(area: Rect, size: (i32, i32)) -> (i32, i32) {
  (
    fit(area.0 + area.2 - size.0 - MARGIN, area.0, area.2, size.0),
    fit(area.1 + area.3 - size.1 - MARGIN, area.1, area.3, size.1),
  )
}

pub fn restore_position(saved: Option<(i32, i32)>, size: (i32, i32), areas: &[Rect], primary: Option<Rect>) -> Option<(i32, i32)> {
  saved
    .and_then(|pos| clamp_position(pos, size, areas))
    .or_else(|| primary.or_else(|| areas.first().copied()).map(|area| default_position(area, size)))
}

pub fn tray_labels(recording: bool, muted: bool) -> (&'static str, Option<&'static str>) {
  match (recording, muted) {
    (false, _) => ("Start meeting recording", None),
    (true, false) => ("Stop meeting recording", Some("Mute my microphone")),
    (true, true) => ("Stop meeting recording", Some("Unmute my microphone")),
  }
}

pub fn rec_title(secs: i64) -> String {
  let secs = secs.max(0);
  let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
  if h > 0 {
    format!("REC {h}:{m:02}:{s:02}")
  } else {
    format!("REC {m:02}:{s:02}")
  }
}

fn dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
  app.path().app_data_dir().ok()
}

fn areas<R: Runtime>(app: &AppHandle<R>) -> (Vec<Rect>, Option<Rect>) {
  let rect = |m: &tauri::Monitor| {
    let work = m.work_area();
    (work.position.x, work.position.y, work.size.width as i32, work.size.height as i32)
  };
  let all = app.available_monitors().unwrap_or_default().iter().map(rect).collect();
  (all, app.primary_monitor().ok().flatten().as_ref().map(rect))
}

fn size_of<R: Runtime>(window: &WebviewWindow<R>) -> (i32, i32) {
  window
    .outer_size()
    .map(|s| (s.width as i32, s.height as i32))
    .unwrap_or((0, 0))
}

fn place<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, saved: Option<(i32, i32)>) {
  let (all, primary) = areas(app);
  if let Some((x, y)) = restore_position(saved, size_of(window), &all, primary) {
    let _ = window.set_position(PhysicalPosition::new(x, y));
  }
}

fn saved_position<R: Runtime>(app: &AppHandle<R>) -> Option<(i32, i32)> {
  let settings = load(&dir(app)?);
  Some((settings.x?, settings.y?))
}

fn announce<R: Runtime>(app: &AppHandle<R>, visible: bool) {
  if let Some(state) = app.try_state::<OverlayState>() {
    state.visible.store(visible, Ordering::SeqCst);
  }
  let _ = app.emit_to(LABEL, VISIBLE_EVENT, visible);
}

pub fn show<R: Runtime>(app: &AppHandle<R>) {
  let Some(window) = app.get_webview_window(LABEL) else { return };
  let was_visible = app.try_state::<OverlayState>().is_some_and(|s| s.visible.load(Ordering::SeqCst));
  if !was_visible {
    let _ = apply_expanded(app, &window, false);
    place(app, &window, saved_position(app));
  }
  let _ = window.show();
  announce(app, true);
}

pub fn hide<R: Runtime>(app: &AppHandle<R>) {
  if let Some(window) = app.get_webview_window(LABEL) {
    let _ = window.hide();
  }
  announce(app, false);
}

fn remember_position<R: Runtime>(app: &AppHandle<R>, position: PhysicalPosition<i32>) {
  let Some(state) = app.try_state::<OverlayState>() else { return };
  let generation = state.generation.fetch_add(1, Ordering::SeqCst) + 1;
  let handle = app.clone();
  std::thread::spawn(move || {
    std::thread::sleep(SAVE_DELAY);
    let Some(state) = handle.try_state::<OverlayState>() else { return };
    if state.generation.load(Ordering::SeqCst) != generation {
      return;
    }
    let Some(dir) = dir(&handle) else { return };
    let mut settings = load(&dir);
    settings.x = Some(position.x);
    settings.y = Some(position.y);
    if let Err(error) = save(&dir, &settings) {
      log::warn!("[recorder-overlay] position not saved: {error}");
    }
  });
}

fn start_stop<R: Runtime>(app: &AppHandle<R>) {
  if recorder::live(app).is_none() && !start_allowed(false, crate::manager::stt::engine::SUPPORTED, consent_given()) {
    log::info!("[recorder-overlay] start refused: enable the recorder and accept the consent in Meetings first");
    crate::tray::show_main(app);
    return;
  }
  let app = app.clone();
  tauri::async_runtime::spawn(async move {
    let result = if recorder::live(&app).is_some() {
      stop_and_transcribe(app).await.map(|_| ())
    } else {
      recorder::recorder_start(app, None).await.map(|_| ())
    };
    if let Err(error) = result {
      log::warn!("[recorder-overlay] toggle failed: {error}");
    }
  });
}

fn toggle_mute<R: Runtime>(app: &AppHandle<R>) {
  let Some(live) = recorder::live(app) else { return };
  let app = app.clone();
  tauri::async_runtime::spawn(async move {
    if let Err(error) = recorder::recorder_set_muted(app, !live.muted).await {
      log::warn!("[recorder-overlay] mute failed: {error}");
    }
  });
}

pub fn on_tray_item<R: Runtime>(app: &AppHandle<R>, id: &str) -> bool {
  match id {
    TRAY_TOGGLE_ID => start_stop(app),
    TRAY_MUTE_ID => toggle_mute(app),
    _ => return false,
  }
  true
}

fn register_shortcuts<R: Runtime>(app: &AppHandle<R>, settings: &Settings) {
  let start: fn(&AppHandle<R>) = start_stop::<R>;
  let mute: fn(&AppHandle<R>) = toggle_mute::<R>;
  for (keys, action) in [(&settings.shortcut_start, start), (&settings.shortcut_mute, mute)] {
    let keys = keys.trim();
    if keys.is_empty() {
      continue;
    }
    let result = app.global_shortcut().on_shortcut(keys, move |app, _, event| {
      if event.state == ShortcutState::Pressed {
        action(app);
      }
    });
    if let Err(error) = result {
      log::warn!("[recorder-overlay] shortcut {keys} not registered: {error}");
    }
  }
}

pub fn setup<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
  use tauri::utils::config::BackgroundThrottlingPolicy;
  use tauri::{WebviewUrl, WebviewWindowBuilder};

  app.manage(OverlayState::default());
  let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("recorder-overlay.html".into()))
    .title("TMGR")
    .inner_size(COLLAPSED.0, COLLAPSED.1)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .focused(false)
    .focusable(false)
    .accept_first_mouse(true)
    .background_throttling(BackgroundThrottlingPolicy::Disabled)
    .on_navigation(crate::is_app_url_filter(app));
  #[cfg(target_os = "macos")]
  let builder = builder.visible_on_all_workspaces(true);
  let window = builder.build()?;
  let handle = app.clone();
  window.on_window_event(move |event| {
    if let WindowEvent::Moved(position) = event {
      remember_position(&handle, *position);
    }
  });
  if let Some(dir) = dir(app) {
    let settings = load(&dir);
    CONSENT.store(settings.consent, Ordering::SeqCst);
    register_shortcuts(app, &settings);
  }
  crate::tray::refresh_recorder_items(app);
  let handle = app.clone();
  std::thread::spawn(move || loop {
    std::thread::sleep(TICK);
    let live = recorder::live(&handle).map(|l| ((l.elapsed_ms / 1000) as i64, l.muted));
    crate::tray::set_recording(&handle, live);
  });
  Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopResult {
  id: String,
  transcribing: bool,
}

async fn stop_and_transcribe<R: Runtime>(app: AppHandle<R>) -> Result<StopResult, String> {
  let _ = recorder_overlay_set_expanded(app.clone(), false);
  let meta = recorder::recorder_stop(app.clone()).await?;
  let probe = app.clone();
  let ready = tauri::async_runtime::spawn_blocking(move || recorder::model_installed(&probe))
    .await
    .unwrap_or(false);
  let transcribing = ready && recorder::recorder_transcribe(app, meta.id.clone(), None, None).await.is_ok();
  Ok(StopResult { id: meta.id, transcribing })
}

#[tauri::command]
pub async fn recorder_overlay_stop<R: Runtime>(app: AppHandle<R>) -> Result<StopResult, String> {
  stop_and_transcribe(app).await
}

#[tauri::command]
pub fn recorder_set_consent<R: Runtime>(app: AppHandle<R>, consent: bool) -> Result<(), String> {
  let dir = dir(&app).ok_or("app data directory is unavailable")?;
  let mut settings = load(&dir);
  if settings.consent != consent {
    settings.consent = consent;
    save(&dir, &settings)?;
  }
  CONSENT.store(consent, Ordering::SeqCst);
  crate::tray::refresh_recorder_items(&app);
  Ok(())
}

#[tauri::command]
pub fn recorder_overlay_hide<R: Runtime>(app: AppHandle<R>) {
  hide(&app);
}

fn apply_expanded<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, expanded: bool) -> Result<(), String> {
  let (w, h) = if expanded { EXPANDED } else { COLLAPSED };
  window.set_size(LogicalSize::new(w, h)).map_err(|e| e.to_string())?;
  if !expanded {
    let _ = window.set_focusable(false);
  }
  if let Some(state) = app.try_state::<OverlayState>() {
    state.collapsed.store(!expanded, Ordering::SeqCst);
  }
  if let Ok(at) = window.outer_position() {
    place(app, window, Some((at.x, at.y)));
  }
  let _ = app.emit_to(LABEL, EXPANDED_EVENT, expanded);
  Ok(())
}

#[tauri::command]
pub fn recorder_overlay_set_expanded<R: Runtime>(app: AppHandle<R>, expanded: bool) -> Result<(), String> {
  let window = app.get_webview_window(LABEL).ok_or("overlay window is missing")?;
  apply_expanded(&app, &window, expanded)
}

#[tauri::command]
pub fn recorder_overlay_resize<R: Runtime>(app: AppHandle<R>, collapsed: bool) -> Result<(), String> {
  recorder_overlay_set_expanded(app, !collapsed)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayChatSession {
  pub id: String,
  pub title: String,
  pub room: crate::manager::backend::RoomRef,
  pub agent: Option<String>,
  pub state: Option<String>,
  pub last_ts_ms: u64,
  pub is_manager: bool,
}

pub fn room_session_id(room: &crate::manager::backend::RoomRef) -> String {
  match (&room.kind, room.session.as_deref()) {
    (crate::manager::backend::RoomKind::Session, Some(sid)) => format!("session:{}:{sid}", room.machine),
    (crate::manager::backend::RoomKind::Manager, _) => format!("manager:{}", room.machine),
    _ => format!("other:{}", room.machine),
  }
}

pub fn filter_and_sort_sessions(rooms: Vec<crate::manager::backend::RoomInfo>) -> Vec<OverlayChatSession> {
  use crate::manager::backend::RoomKind;
  let mut out: Vec<OverlayChatSession> = rooms
    .into_iter()
    .filter(|info| matches!(info.room.kind, RoomKind::Manager | RoomKind::Session))
    .filter(|info| !matches!(info.state.as_deref(), Some("exited" | "closed" | "stopped")))
    .map(|info| {
      let id = room_session_id(&info.room);
      let is_manager = info.room.kind == RoomKind::Manager;
      let last_ts_ms = info.last.as_ref().map_or(0, |m| m.ts_ms);
      OverlayChatSession {
        id,
        title: info.title,
        room: info.room,
        agent: info.agent,
        state: info.state,
        last_ts_ms,
        is_manager,
      }
    })
    .collect();
  out.sort_by(|a, b| {
    b.last_ts_ms
      .cmp(&a.last_ts_ms)
      .then_with(|| b.is_manager.cmp(&a.is_manager))
      .then_with(|| a.title.cmp(&b.title))
  });
  out
}

#[tauri::command]
pub async fn recorder_overlay_list_sessions<R: Runtime>(app: AppHandle<R>) -> Result<Vec<OverlayChatSession>, String> {
  match crate::manager::manager_rooms(app).await {
    Ok(rooms) => Ok(filter_and_sort_sessions(rooms)),
    Err(err) => {
      log::debug!("[recorder-overlay] manager rooms unavailable: {err}");
      Ok(Vec::new())
    }
  }
}

#[tauri::command]
pub async fn recorder_overlay_send_to_chat<R: Runtime>(
  app: AppHandle<R>,
  room: crate::manager::backend::RoomRef,
  body_md: String,
) -> Result<(), String> {
  let body = body_md.trim();
  if body.is_empty() {
    return Err("message body is empty".to_owned());
  }
  if body.len() > crate::manager::backend::MAX_BODY {
    return Err("message body is too large".to_owned());
  }
  let params = crate::manager::backend::SendParams {
    room,
    body_md: body.to_owned(),
    reply_to: None,
    attachments: Vec::new(),
    id: None,
    ts_ms: None,
    mention: None,
  };
  crate::manager::manager_send(app, params).await?;
  Ok(())
}

#[tauri::command]
pub fn recorder_overlay_focus_note<R: Runtime>(app: AppHandle<R>, focus: bool) -> Result<(), String> {
  let window = app.get_webview_window(LABEL).ok_or("overlay window is missing")?;
  window.set_focusable(focus).map_err(|e| e.to_string())?;
  if focus {
    log::info!("[recorder-overlay] note field takes keyboard focus");
    window.set_focus().map_err(|e| e.to_string())?;
  }
  Ok(())
}

#[tauri::command]
pub fn recorder_overlay_open<R: Runtime>(app: AppHandle<R>, id: String, insights: bool) -> Result<(), String> {
  if !recorder::store::valid_id(&id) {
    return Err("invalid recording id".to_owned());
  }
  crate::tray::show_main(&app);
  let event = if insights { OPEN_INSIGHTS_EVENT } else { OPEN_MEETINGS_EVENT };
  app.emit_to("main", event, serde_json::json!({ "id": id })).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
  use super::*;

  const SCREEN: Rect = (0, 0, 1920, 1080);
  const SIDE: Rect = (1920, 0, 1280, 1024);
  const SIZE: (i32, i32) = (300, 84);

  #[test]
  fn a_position_inside_a_monitor_is_kept() {
    assert_eq!(clamp_position((100, 200), SIZE, &[SCREEN]), Some((100, 200)));
  }

  #[test]
  fn a_window_hanging_off_the_edge_is_pulled_back() {
    assert_eq!(clamp_position((1800, 1050), SIZE, &[SCREEN]), Some((1620, 996)));
    assert_eq!(clamp_position((-100, -20), SIZE, &[SCREEN]), Some((0, 0)));
  }

  #[test]
  fn the_monitor_with_the_larger_overlap_wins() {
    assert_eq!(clamp_position((1900, 10), SIZE, &[SCREEN, SIDE]), Some((1920, 10)));
    assert_eq!(clamp_position((1700, 10), SIZE, &[SCREEN, SIDE]), Some((1620, 10)));
  }

  #[test]
  fn a_position_on_an_unplugged_monitor_has_no_clamp() {
    assert_eq!(clamp_position((5000, 100), SIZE, &[SCREEN]), None);
    assert_eq!(clamp_position((10, 10), SIZE, &[]), None);
  }

  #[test]
  fn the_default_sits_in_the_bottom_right_corner() {
    assert_eq!(default_position(SCREEN, SIZE), (1604, 980));
  }

  #[test]
  fn a_missing_or_stale_position_falls_back_to_the_primary_monitor() {
    assert_eq!(restore_position(None, SIZE, &[SCREEN], Some(SCREEN)), Some((1604, 980)));
    assert_eq!(restore_position(Some((9000, 9000)), SIZE, &[SCREEN], Some(SCREEN)), Some((1604, 980)));
    assert_eq!(restore_position(Some((50, 60)), SIZE, &[SCREEN], Some(SCREEN)), Some((50, 60)));
    assert_eq!(restore_position(None, SIZE, &[], None), None);
  }

  #[test]
  fn a_window_larger_than_the_monitor_sticks_to_its_origin() {
    assert_eq!(fit(500, 0, 200, 300), 0);
  }

  #[test]
  fn settings_default_to_no_position_and_no_shortcuts() {
    let s = parse_settings("");
    assert_eq!(s, Settings::default());
    assert_eq!(parse_settings("{not json"), Settings::default());
    let s = parse_settings(r#"{"x":10,"y":20,"shortcut_mute":"Alt+M","extra":1}"#);
    assert_eq!((s.x, s.y), (Some(10), Some(20)));
    assert_eq!((s.shortcut_start.as_str(), s.shortcut_mute.as_str()), ("", "Alt+M"));
  }

  #[test]
  fn consent_defaults_to_false_and_gates_a_start_but_never_a_stop() {
    assert!(!parse_settings("{}").consent);
    assert!(parse_settings(r#"{"consent":true}"#).consent);
    assert!(!start_allowed(false, true, false));
    assert!(!start_allowed(false, false, true));
    assert!(start_allowed(false, true, true));
    assert!(start_allowed(true, false, false));
  }

  #[test]
  fn consent_survives_a_save_and_a_position_update() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = load(tmp.path());
    s.consent = true;
    save(tmp.path(), &s).unwrap();
    let mut again = load(tmp.path());
    again.x = Some(5);
    save(tmp.path(), &again).unwrap();
    assert!(load(tmp.path()).consent);
  }

  #[test]
  fn settings_round_trip_through_the_file_and_keep_the_shortcuts() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load(dir.path()), Settings::default());
    let mut s = Settings { shortcut_start: "Alt+R".into(), ..Settings::default() };
    save(dir.path(), &s).unwrap();
    s.x = Some(-40);
    s.y = Some(12);
    save(dir.path(), &s).unwrap();
    assert_eq!(load(dir.path()), s);
    assert_eq!(load(dir.path()).shortcut_start, "Alt+R");
  }

  #[test]
  fn tray_labels_follow_the_recording_and_mute_state() {
    assert_eq!(tray_labels(false, false), ("Start meeting recording", None));
    assert_eq!(tray_labels(false, true), ("Start meeting recording", None));
    assert_eq!(tray_labels(true, false), ("Stop meeting recording", Some("Mute my microphone")));
    assert_eq!(tray_labels(true, true), ("Stop meeting recording", Some("Unmute my microphone")));
  }

  #[test]
  fn rec_title_counts_minutes_then_hours() {
    assert_eq!(rec_title(0), "REC 00:00");
    assert_eq!(rec_title(75), "REC 01:15");
    assert_eq!(rec_title(3725), "REC 1:02:05");
    assert_eq!(rec_title(-3), "REC 00:00");
  }
}
