use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Runtime};

use super::appmatch::{self, AppEntry, MatchOutcome};
use super::capture::{LevelCallback, Recording};
use super::hotkey::{self, HotkeyEvent};
use super::insert::{self, FrontApp, InsertError};
use super::pill::{self, PillPhase};
use super::pipeline::{local_engine_only, ActionOutcome, Audio, Cue, Pill, Services, Stt, SttOutput, Take};
use super::router::{self, RouteOptions, Routed};
use super::stats::{self, DictationEventInput, StatsStore};
use super::types::DictEntry;
use super::{ActionRequestPayload, ACTION_REQUEST_EVENT};
use crate::manager::stt::{self, cloud};

const POST_PROCESS_TIMEOUT_MS: u64 = 8_000;
const ACTIVATE_WAIT: Duration = Duration::from_millis(250);
const ACTIVATE_POLL: Duration = Duration::from_millis(20);
const LAYOUT_LANG_TIMEOUT: Duration = Duration::from_millis(50);
const ACTION_TIMEOUT_SECS: u64 = 15;

pub type PendingActionSlot = Arc<Mutex<Option<(String, Sender<ActionOutcome>)>>>;

struct SessionHotkeysGuard<R: Runtime> {
  app: AppHandle<R>,
  shortcuts: Vec<tauri_plugin_global_shortcut::Shortcut>,
}

impl<R: Runtime> Drop for SessionHotkeysGuard<R> {
  fn drop(&mut self) {
    for shortcut in &self.shortcuts {
      hotkey::unregister(&self.app, *shortcut);
    }
  }
}

pub fn now_ms() -> u64 {
  static START: OnceLock<Instant> = OnceLock::new();
  START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub struct RealServices<R: Runtime> {
  app: AppHandle<R>,
  in_app_voice_active: Arc<AtomicBool>,
  tx: Sender<HotkeyEvent>,
  pending_action: PendingActionSlot,
}

impl<R: Runtime> RealServices<R> {
  pub fn new(
    app: AppHandle<R>,
    in_app_voice_active: Arc<AtomicBool>,
    tx: Sender<HotkeyEvent>,
    pending_action: PendingActionSlot,
  ) -> Self {
    Self { app, in_app_voice_active, tx, pending_action }
  }
}

impl<R: Runtime> Services for RealServices<R> {
  fn route(&self, utterance: &str, opts: &RouteOptions) -> Routed {
    router::route(utterance, opts)
  }

  fn apply_dictionary(&self, text: &str, entries: &[DictEntry]) -> String {
    router::apply_dictionary(text, entries)
  }

  fn sanitize(&self, text: &str) -> String {
    router::sanitize_dictation(text)
  }

  fn resolve_app(&self, query: &str, user_aliases: &str) -> MatchOutcome {
    appmatch::resolve(query, user_aliases, &appmatch::list_apps())
  }

  fn activate(&self, app: &AppEntry) -> Result<(), String> {
    appmatch::activate(app)
  }

  fn activate_pid(&self, pid: i32) -> Result<(), String> {
    appmatch::activate_pid(pid)?;
    let deadline = Instant::now() + ACTIVATE_WAIT;
    while Instant::now() < deadline {
      if insert::frontmost().is_some_and(|f| f.pid == pid) {
        return Ok(());
      }
      std::thread::sleep(ACTIVATE_POLL);
    }
    Ok(())
  }

  fn paste(&self, text: &str, pid: i32, blocked: &[String]) -> Result<(), InsertError> {
    insert::paste_text(text, pid, blocked)
  }

  fn enter(&self, pid: i32, blocked: &[String]) -> Result<(), InsertError> {
    insert::press_enter(pid, blocked)
  }

  fn frontmost(&self) -> Option<FrontApp> {
    insert::frontmost()
  }

  fn active_url(&self, front: &FrontApp) -> Option<String> {
    insert::active_browser_url(front)
  }

  fn keyboard_layout_lang(&self) -> Option<String> {
    if unsafe { libc::pthread_main_np() == 1 } {
      return insert::current_keyboard_layout_lang();
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    if self
      .app
      .run_on_main_thread(move || {
        let _ = tx.send(insert::current_keyboard_layout_lang());
      })
      .is_err()
    {
      return None;
    }
    rx.recv_timeout(LAYOUT_LANG_TIMEOUT).ok().flatten()
  }

  fn bind_session_hotkeys(&self, enable_space_lock: bool) -> Option<Box<dyn Send>> {
    let shortcuts = hotkey::register_session_keys(&self.app, self.tx.clone(), enable_space_lock);
    if shortcuts.is_empty() {
      None
    } else {
      Some(Box::new(SessionHotkeysGuard { app: self.app.clone(), shortcuts }) as Box<dyn Send>)
    }
  }

  fn selected_text(&self) -> Option<String> {
    insert::selected_text()
  }

  fn post_process(&self, system_prompt: &str, user_prompt: &str) -> Result<Option<String>, String> {
    let settings = cloud::load_settings(&self.app)?;
    if !settings.llm.enabled {
      return Ok(None);
    }
    let reply = tauri::async_runtime::block_on(stt::manager_stt_llm_chat(
      self.app.clone(),
      system_prompt.to_owned(),
      user_prompt.to_owned(),
      Some(POST_PROCESS_TIMEOUT_MS),
    ))?;
    let cleaned = cloud::strip_think(&reply);
    if cleaned.is_empty() {
      Ok(None)
    } else {
      Ok(Some(cleaned))
    }
  }

  fn now(&self) -> u64 {
    now_ms()
  }

  fn in_app_voice_active(&self) -> bool {
    self.in_app_voice_active.load(Ordering::SeqCst)
  }

  fn record_dictation(&self, event: &DictationEventInput) {
    let result = stats::stats_db_path(&self.app)
      .and_then(|path| StatsStore::open(&path))
      .and_then(|store| store.record(event));
    if let Err(error) = result {
      log::warn!("[system-voice] failed to record dictation stats: {error}");
    }
  }

  fn dispatch_action(&self, payload: &ActionRequestPayload) -> Result<ActionOutcome, String> {
    let (tx, rx) = channel();
    {
      let mut slot = self.pending_action.lock().unwrap_or_else(|e| e.into_inner());
      *slot = Some((payload.id.clone(), tx));
    }
    if let Err(err) = self.app.emit_to("main", ACTION_REQUEST_EVENT, payload) {
      let mut slot = self.pending_action.lock().unwrap_or_else(|e| e.into_inner());
      if slot.as_ref().is_some_and(|(id, _)| id == &payload.id) {
        *slot = None;
      }
      return Err(format!("Failed to send voice action: {err}"));
    }
    match rx.recv_timeout(Duration::from_secs(ACTION_TIMEOUT_SECS)) {
      Ok(outcome) => Ok(outcome),
      Err(RecvTimeoutError::Timeout) => {
        let mut slot = self.pending_action.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(id, _)| id == &payload.id) {
          *slot = None;
        }
        Err("Voice action timed out".to_owned())
      }
      Err(RecvTimeoutError::Disconnected) => Err("Voice action cancelled".to_owned()),
    }
  }
}

struct RecordingTake(Recording);

impl Take for RecordingTake {
  fn snapshot(&self) -> Vec<i16> {
    self.0.snapshot_16k()
  }

  fn finish(self: Box<Self>) -> Vec<i16> {
    self.0.finish()
  }

  fn cancel(self: Box<Self>) {
    self.0.cancel()
  }
}

pub struct RealAudio {
  on_level: Option<LevelCallback>,
}

impl RealAudio {
  pub fn new<R: Runtime>(app: AppHandle<R>) -> Self {
    Self {
      on_level: Some(Arc::new(move |level| pill::emit_level(&app, level))),
    }
  }
}

impl Audio for RealAudio {
  fn start(&self, device_name: &str) -> Result<Box<dyn Take>, String> {
    Recording::start_with_level(device_name, self.on_level.clone()).map(|r| Box::new(RecordingTake(r)) as Box<dyn Take>)
  }

  fn cue(&self, cue: Cue) {
    let sound = match cue {
      Cue::Start => "/System/Library/Sounds/Tink.aiff",
      Cue::Stop => "/System/Library/Sounds/Pop.aiff",
      Cue::Cancel => "/System/Library/Sounds/Basso.aiff",
    };
    if let Ok(mut child) = std::process::Command::new("/usr/bin/afplay").arg(sound).spawn() {
      std::thread::spawn(move || child.wait());
    }
  }
}

pub struct RealPill<R: Runtime>(pub AppHandle<R>);

impl<R: Runtime> Pill for RealPill<R> {
  fn show(&self, phase: PillPhase, message: Option<String>) {
    pill::show_phase(&self.0, phase, message);
  }
}

pub struct LocalStt<R: Runtime> {
  app: AppHandle<R>,
  preview_busy: Arc<AtomicBool>,
}

impl<R: Runtime> LocalStt<R> {
  pub fn new(app: AppHandle<R>) -> Self {
    Self { app, preview_busy: Arc::new(AtomicBool::new(false)) }
  }
}

struct BusyReset(Arc<AtomicBool>);

impl Drop for BusyReset {
  fn drop(&mut self) {
    self.0.store(false, Ordering::SeqCst);
  }
}

impl<R: Runtime> Stt for LocalStt<R> {
  fn transcribe(&self, samples: Vec<i16>, language: Option<&str>, prompt: Option<&str>) -> Result<SttOutput, String> {
    let settings = cloud::load_settings(&self.app)?;
    local_engine_only(&settings.engine)?;
    let res = tauri::async_runtime::block_on(stt::transcribe_samples(
      self.app.clone(),
      samples,
      super::capture::TARGET_RATE,
      language.map(str::to_owned),
      prompt.map(str::to_owned),
    ))?;
    let model = res.engine.strip_prefix("local:").unwrap_or(&res.engine).trim().to_owned();
    Ok(SttOutput {
      text: res.text,
      model: if model.is_empty() { None } else { Some(model) },
      infer_ms: res.duration_ms,
    })
  }

  fn start_preview(
    &self,
    samples: Vec<i16>,
    language: Option<String>,
    prompt: Option<String>,
    still_listening: Arc<AtomicBool>,
  ) {
    if self
      .preview_busy
      .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
      .is_err()
    {
      return;
    }
    let app = self.app.clone();
    let busy = self.preview_busy.clone();
    std::thread::spawn(move || {
      let _reset = BusyReset(busy);
      if !still_listening.load(Ordering::SeqCst) {
        return;
      }
      let Ok(settings) = cloud::load_settings(&app) else { return };
      if local_engine_only(&settings.engine).is_err() {
        return;
      }
      let Ok(res) = tauri::async_runtime::block_on(stt::transcribe_samples(
        app.clone(),
        samples,
        super::capture::TARGET_RATE,
        language,
        prompt,
      )) else {
        return;
      };
      if !still_listening.load(Ordering::SeqCst) {
        return;
      }
      let trimmed = res.text.trim();
      if !trimmed.is_empty() {
        pill::show_phase(&app, PillPhase::Listening, Some(trimmed.to_owned()));
      }
    });
  }
}
