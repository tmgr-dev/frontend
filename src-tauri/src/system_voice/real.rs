use std::sync::{Arc, OnceLock};
use std::time::Instant;

use tauri::{AppHandle, Runtime};

use super::appmatch::{self, AppEntry, MatchOutcome};
use super::capture::{LevelCallback, Recording};
use super::insert::{self, FrontApp, InsertError};
use super::pill::{self, PillPhase};
use super::pipeline::{local_engine_only, Audio, Cue, Pill, Services, Stt, Take};
use super::router::{self, RouteOptions, Routed};
use super::types::DictEntry;
use crate::manager::stt::{self, cloud};

pub struct RealServices;

impl Services for RealServices {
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

  fn paste(&self, text: &str, pid: i32, blocked: &[String]) -> Result<(), InsertError> {
    insert::paste_text(text, pid, blocked)
  }

  fn enter(&self, pid: i32, blocked: &[String]) -> Result<(), InsertError> {
    insert::press_enter(pid, blocked)
  }

  fn frontmost(&self) -> Option<FrontApp> {
    insert::frontmost()
  }

  fn now(&self) -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
  }
}

struct RecordingTake(Recording);

impl Take for RecordingTake {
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

pub struct LocalStt<R: Runtime>(pub AppHandle<R>);

impl<R: Runtime> Stt for LocalStt<R> {
  fn transcribe(&self, samples: Vec<i16>) -> Result<String, String> {
    let settings = cloud::load_settings(&self.0)?;
    local_engine_only(&settings.engine)?;
    tauri::async_runtime::block_on(stt::transcribe_samples(self.0.clone(), samples, super::capture::TARGET_RATE, None, None)).map(|r| r.text)
  }
}
