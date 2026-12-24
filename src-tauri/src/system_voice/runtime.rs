use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use tauri::menu::{CheckMenuItem, CheckMenuItemBuilder, MenuItem, MenuItemBuilder};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_global_shortcut::Shortcut;

use super::hotkey::{self, HotkeyEvent};
use super::insert;
use super::media_pause::RealMediaPause;
use super::pill;
use super::pipeline::{ActionOutcome, FailedAudioCache, LastPaste, Timing, Worker, UNDO_WINDOW_MS};
use super::real::{now_ms, LocalStt, PendingActionSlot, RealAudio, RealPill, RealServices};
use super::state::{Machine, Shared, VoiceState};
use super::types::SystemVoiceSettings;
use super::{capture, permission, settings, SystemVoiceStatus, STATE_EVENT};
use crate::manager::stt;

const ID_STATUS: &str = "system_voice_status";
const ID_PAUSE: &str = "system_voice_pause";
const ID_UNDO: &str = "system_voice_undo";

#[derive(Default)]
struct HotkeyReg {
  shortcut: Option<Shortcut>,
  error: Option<String>,
}

type Hook = Box<dyn Fn() + Send + Sync>;
type TrayUpdate = Box<dyn Fn(&SystemVoiceStatus) + Send + Sync>;

pub struct Inner {
  settings: Arc<Mutex<SystemVoiceSettings>>,
  shared: Arc<Shared>,
  last_paste: Arc<Mutex<Option<LastPaste>>>,
  failed_audio: Arc<FailedAudioCache>,
  in_app_voice_active: Arc<AtomicBool>,
  pending_action: PendingActionSlot,
  hook: Arc<OnceLock<Hook>>,
  hotkey: Mutex<HotkeyReg>,
  action_hotkey: Mutex<HotkeyReg>,
  tx: OnceLock<Sender<HotkeyEvent>>,
  tray: Mutex<Option<TrayUpdate>>,
}

pub struct SystemVoiceState(Arc<Inner>);

impl Default for SystemVoiceState {
  fn default() -> Self {
    let hook: Arc<OnceLock<Hook>> = Arc::new(OnceLock::new());
    let notify = {
      let hook = hook.clone();
      Box::new(move || {
        if let Some(f) = hook.get() {
          f();
        }
      })
    };
    Self(Arc::new(Inner {
      settings: Arc::new(Mutex::new(SystemVoiceSettings::default())),
      shared: Arc::new(Shared::new(notify)),
      last_paste: Arc::new(Mutex::new(None)),
      failed_audio: Arc::new(FailedAudioCache::default()),
      in_app_voice_active: Arc::new(AtomicBool::new(false)),
      pending_action: Arc::new(Mutex::new(None)),
      hook,
      hotkey: Mutex::new(HotkeyReg::default()),
      action_hotkey: Mutex::new(HotkeyReg::default()),
      tx: OnceLock::new(),
      tray: Mutex::new(None),
    }))
  }
}

fn inner<R: Runtime>(app: &AppHandle<R>) -> Arc<Inner> {
  app.state::<SystemVoiceState>().0.clone()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
  m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn status<R: Runtime>(app: &AppHandle<R>) -> SystemVoiceStatus {
  let inner = inner(app);
  let (state, last_error, last_command) =
    inner.shared.with(|m| (m.state(), m.last_error().map(str::to_owned), m.last_command().map(str::to_owned)));
  let reg = lock(&inner.hotkey);
  let action_reg = lock(&inner.action_hotkey);
  SystemVoiceStatus {
    supported: true,
    state: state.code(),
    mic: permission::mic_status().code(),
    accessibility: insert::accessibility_trusted(),
    hotkey_ok: reg.shortcut.is_some(),
    hotkey_error: reg.error.clone(),
    action_hotkey_ok: action_reg.shortcut.is_some(),
    action_hotkey_error: action_reg.error.clone(),
    last_error,
    last_command,
    engine_ready: stt::local_engine_ready(app),
    can_retry: inner.failed_audio.has_valid(now_ms()),
  }
}

fn label(status: &SystemVoiceStatus) -> String {
  match status.state {
    "listening" => "System voice: listening".to_owned(),
    "transcribing" => "System voice: transcribing".to_owned(),
    "executing" => "System voice: working".to_owned(),
    "paused" => "System voice: paused".to_owned(),
    "error" => format!("System voice: {}", crate::tray::truncate(status.last_error.as_deref().unwrap_or("error"), 60)),
    _ if status.hotkey_ok || status.action_hotkey_ok => "System voice: ready".to_owned(),
    _ => "System voice: off".to_owned(),
  }
}

fn publish<R: Runtime>(app: &AppHandle<R>) {
  let current = status(app);
  let _ = app.emit(STATE_EVENT, &current);
  if let Some(update) = lock(&inner(app).tray).as_ref() {
    update(&current);
  }
}

fn reconcile<R: Runtime>(app: &AppHandle<R>, inner: &Inner) {
  let current = lock(&inner.settings).clone();
  let paused = inner.shared.state() == VoiceState::Paused;
  let mut reg = lock(&inner.hotkey);
  let mut action_reg = lock(&inner.action_hotkey);
  if let Some(old) = reg.shortcut.take() {
    hotkey::unregister(app, old);
  }
  if let Some(old) = action_reg.shortcut.take() {
    hotkey::unregister(app, old);
  }
  reg.error = None;
  action_reg.error = None;
  if paused {
    return;
  }
  let Some(tx) = inner.tx.get() else { return };
  if current.enabled {
    match hotkey::validate(&current.hotkey).and_then(|shortcut| hotkey::register(app, shortcut, tx.clone()).map(|()| shortcut)) {
      Ok(shortcut) => reg.shortcut = Some(shortcut),
      Err(error) => reg.error = Some(error),
    }
  }
  if current.action_enabled {
    if current.enabled && hotkey::hotkeys_collide(&current.hotkey, &current.action_hotkey) {
      action_reg.error = Some("Action hotkey conflicts with the dictation hotkey".to_owned());
    } else {
      match hotkey::validate(&current.action_hotkey)
        .and_then(|shortcut| hotkey::register_with(app, shortcut, tx.clone(), HotkeyEvent::ActionPressed, HotkeyEvent::ActionReleased).map(|()| shortcut))
      {
        Ok(shortcut) => action_reg.shortcut = Some(shortcut),
        Err(error) => action_reg.error = Some(error),
      }
    }
  }
}

fn preload<R: Runtime>(app: &AppHandle<R>) {
  let app = app.clone();
  std::thread::spawn(move || stt::preload_local_engine(&app));
}

pub fn apply<R: Runtime>(app: &AppHandle<R>, input: SystemVoiceSettings) -> Result<SystemVoiceStatus, String> {
  let validated = settings::validate(input)?;
  let inner = inner(app);
  settings::save(app, &validated)?;
  let any_enabled = validated.enabled || validated.action_enabled;
  *lock(&inner.settings) = validated;
  if !any_enabled {
    inner.shared.apply(Machine::clear_error);
  }
  reconcile(app, &inner);
  if any_enabled {
    preload(app);
  }
  publish(app);
  Ok(status(app))
}

pub fn action_result<R: Runtime>(app: &AppHandle<R>, id: &str, ok: bool, message: &str) -> Result<(), String> {
  let inner = inner(app);
  let sender = {
    let mut slot = lock(&inner.pending_action);
    if slot.as_ref().is_some_and(|(pending_id, _)| pending_id == id) {
      slot.take().map(|(_, tx)| tx)
    } else {
      None
    }
  };
  if let Some(tx) = sender {
    let _ = tx.send(ActionOutcome { ok, message: message.to_owned() });
  }
  Ok(())
}

pub fn request_permission<R: Runtime>(app: &AppHandle<R>, kind: &str) -> Result<(), String> {
  let handle = app.clone();
  permission::request(kind, move || publish(&handle))
}

pub fn input_devices() -> Vec<String> {
  capture::input_device_names()
}

pub fn set_in_app_voice_active<R: Runtime>(app: &AppHandle<R>, active: bool) {
  inner(app).in_app_voice_active.store(active, Ordering::SeqCst);
}

pub fn retry_last<R: Runtime>(app: &AppHandle<R>) -> Result<SystemVoiceStatus, String> {
  let inner = inner(app);
  if !inner.failed_audio.has_valid(now_ms()) {
    return Err("No recent audio to retry".to_owned());
  }
  let tx = inner.tx.get().ok_or_else(|| "System voice worker is not running".to_owned())?;
  tx.send(HotkeyEvent::RetryLast).map_err(|_| "System voice worker stopped".to_owned())?;
  Ok(status(app))
}

fn set_paused<R: Runtime>(app: &AppHandle<R>, paused: bool) {
  let inner = inner(app);
  inner.shared.apply(|m| if paused { m.pause() } else { m.resume() });
  reconcile(app, &inner);
  publish(app);
}

pub fn setup<R: Runtime>(app: &AppHandle<R>) {
  let _ = super::insert::v_key_code();
  if let Err(error) = pill::setup(app) {
    log::error!("[system-voice] pill unavailable: {error}");
  }
  let inner = inner(app);
  let handle = app.clone();
  let _ = inner.hook.set(Box::new(move || publish(&handle)));
  let (tx, rx) = channel();
  let _ = inner.tx.set(tx.clone());
  let worker = Worker {
    settings: inner.settings.clone(),
    shared: inner.shared.clone(),
    last_paste: inner.last_paste.clone(),
    failed_audio: inner.failed_audio.clone(),
    services: RealServices::new(app.clone(), inner.in_app_voice_active.clone(), tx, inner.pending_action.clone()),
    audio: RealAudio::new(app.clone()),
    stt: LocalStt::new(app.clone()),
    media: RealMediaPause::default(),
    pill: RealPill(app.clone()),
    timing: Timing::default(),
  };
  std::thread::spawn(move || worker.run(rx));
  let loaded = settings::load(app);
  let any_enabled = loaded.enabled || loaded.action_enabled;
  *lock(&inner.settings) = loaded;
  reconcile(app, &inner);
  if any_enabled {
    preload(app);
  }
}

pub fn tray_items<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<(MenuItem<R>, CheckMenuItem<R>, MenuItem<R>)> {
  let current = status(app);
  let status_item = MenuItemBuilder::with_id(ID_STATUS, label(&current)).enabled(false).build(app)?;
  let pause_item = CheckMenuItemBuilder::with_id(ID_PAUSE, "Pause system voice").checked(current.state == "paused").build(app)?;
  let undo_item = MenuItemBuilder::with_id(ID_UNDO, "Undo last paste").build(app)?;
  let (status_ref, pause_ref) = (status_item.clone(), pause_item.clone());
  *lock(&inner(app).tray) = Some(Box::new(move |st| {
    let _ = status_ref.set_text(label(st));
    let _ = pause_ref.set_checked(st.state == "paused");
  }));
  Ok((status_item, pause_item, undo_item))
}

pub fn on_menu_event<R: Runtime>(app: &AppHandle<R>, id: &str) -> bool {
  match id {
    ID_PAUSE => {
      let paused = inner(app).shared.state() == VoiceState::Paused;
      set_paused(app, !paused);
    }
    ID_UNDO => {
      let last = lock(&inner(app).last_paste).take();
      let now = now_ms();
      match last.filter(|p| now.saturating_sub(p.at_ms) <= UNDO_WINDOW_MS) {
        Some(paste) => {
          std::thread::spawn(move || {
            if let Err(error) = insert::undo_paste(paste.pid) {
              log::warn!("[system-voice] undo failed: {error:?}");
            }
          });
        }
        None => log::info!("[system-voice] nothing to undo"),
      }
    }
    ID_STATUS => {}
    _ => return false,
  }
  true
}
