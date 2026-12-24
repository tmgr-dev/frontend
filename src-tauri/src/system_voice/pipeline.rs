use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::appmatch::{AppEntry, MatchOutcome};
use super::capture::speech_ms;
use super::cleanup;
use super::dictionary;
use super::hotkey::HotkeyEvent;
use super::insert::{FrontApp, InsertError};
use super::media_pause::MediaPause;
use super::modes;
use super::pill::PillPhase;
use super::router::{RouteOptions, Routed};
use super::snippets;
use super::state::{Machine, RateLimiter, Shared, RATE_LIMIT};
use super::stats::{count_words, now_epoch_ms, DictationEventInput};
use super::types::{DictEntry, SystemVoiceSettings, TriggerMode};
use super::ActionRequestPayload;

static ACTION_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionOutcome {
  pub ok: bool,
  pub message: String,
}

#[cfg(test)]
pub const OWN_BUNDLE_ID: &str = "dev.tmgr.desktop";
pub const MIN_SPEECH_MS: u32 = 250;
pub const UNDO_WINDOW_MS: u64 = 10_000;
pub const SILENCE_MAX_ABS: f32 = 0.004;
pub const SILENCE_RMS: f32 = 0.0015;
pub const RETRY_AUDIO_TTL_MS: u64 = 180_000;

pub fn is_silence(samples: &[i16]) -> bool {
  if samples.is_empty() {
    return true;
  }
  let mut max_abs = 0.0f32;
  let mut sum_sq = 0.0f64;
  for &s in samples {
    let v = (f32::from(s) / 32768.0).abs();
    if v > max_abs {
      max_abs = v;
    }
    let vf = f64::from(v);
    sum_sq += vf * vf;
  }
  let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
  max_abs < SILENCE_MAX_ABS && rms < SILENCE_RMS
}

#[derive(Clone, Debug)]
pub struct CachedAudio {
  pub samples: Vec<f32>,
  pub target_pid: i32,
  pub captured_at_ms: u64,
}

#[derive(Default)]
pub struct FailedAudioCache {
  entry: Mutex<Option<CachedAudio>>,
}

impl FailedAudioCache {
  pub fn store_i16(&self, samples: &[i16], target_pid: i32, now_ms: u64) {
    if samples.is_empty() {
      return;
    }
    let f32s: Vec<f32> = samples.iter().map(|&s| f32::from(s) / 32768.0).collect();
    *self.entry.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedAudio {
      samples: f32s,
      target_pid,
      captured_at_ms: now_ms,
    });
  }

  pub fn has_valid(&self, now_ms: u64) -> bool {
    let mut guard = self.entry.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
      Some(c) if !c.samples.is_empty() && now_ms.saturating_sub(c.captured_at_ms) <= RETRY_AUDIO_TTL_MS => true,
      Some(_) => {
        *guard = None;
        false
      }
      None => false,
    }
  }

  pub fn take_if_valid(&self, now_ms: u64) -> Option<CachedAudio> {
    let mut guard = self.entry.lock().unwrap_or_else(|e| e.into_inner());
    let valid = guard
      .as_ref()
      .is_some_and(|c| !c.samples.is_empty() && now_ms.saturating_sub(c.captured_at_ms) <= RETRY_AUDIO_TTL_MS);
    if valid {
      guard.take()
    } else {
      *guard = None;
      None
    }
  }

  pub fn clear(&self) {
    *self.entry.lock().unwrap_or_else(|e| e.into_inner()) = None;
  }
}

pub fn f32_to_i16(samples: &[f32]) -> Vec<i16> {
  samples
    .iter()
    .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
    .collect()
}

const REWRITE_PREFIXES: &[&str] = &[
  "translate",
  "shorten",
  "shorter",
  "summarize",
  "summarise",
  "rewrite",
  "rephrase",
  "paraphrase",
  "fix",
  "correct",
  "improve",
  "polish",
  "proofread",
  "expand",
  "elaborate",
  "format",
  "reformat",
  "clean up",
  "simplify",
  "make it",
  "make this",
  "turn this",
  "convert",
  "change",
  "replace",
  "remove",
  "delete",
  "add ",
  "explain",
  "reply",
  "bullet",
  "переведи",
  "перевести",
  "перевод",
  "сократи",
  "сократить",
  "короче",
  "сделай",
  "перепиши",
  "переформулируй",
  "исправь",
  "поправь",
  "улучши",
  "вычитай",
  "почисти",
  "отформатируй",
  "оформи",
  "резюмируй",
  "тезисно",
  "подробнее",
  "раскрой",
  "упрости",
  "поменяй",
  "замени",
  "убери",
  "удали",
  "добавь",
  "объясни",
  "списком",
  "пунктами",
  "вежливее",
  "формальнее",
  "дружелюбнее",
  "проще",
];

pub fn looks_like_rewrite_instruction(utterance: &str) -> bool {
  let normalized = utterance
    .trim()
    .to_lowercase()
    .replace('ё', "е");
  if normalized.is_empty() {
    return false;
  }
  REWRITE_PREFIXES.iter().any(|prefix| {
    if prefix.ends_with(' ') {
      normalized.starts_with(prefix)
    } else {
      normalized == *prefix
        || normalized
          .strip_prefix(prefix)
          .is_some_and(|rest| rest.starts_with(|c: char| !c.is_alphanumeric()))
    }
  })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
  Start,
  Stop,
  Cancel,
}

pub trait Services: Send + Sync {
  fn route(&self, utterance: &str, opts: &RouteOptions) -> Routed;
  fn apply_dictionary(&self, text: &str, entries: &[DictEntry]) -> String;
  fn sanitize(&self, text: &str) -> String;
  fn resolve_app(&self, query: &str, user_aliases: &str) -> MatchOutcome;
  fn activate(&self, app: &AppEntry) -> Result<(), String>;
  fn activate_pid(&self, _pid: i32) -> Result<(), String> {
    Err("activate_pid unsupported".to_owned())
  }
  fn paste(&self, text: &str, pid: i32, blocked: &[String]) -> Result<(), InsertError>;
  fn enter(&self, pid: i32, blocked: &[String]) -> Result<(), InsertError>;
  fn frontmost(&self) -> Option<FrontApp>;
  fn active_url(&self, _front: &FrontApp) -> Option<String> {
    None
  }
  fn keyboard_layout_lang(&self) -> Option<String> {
    None
  }
  fn bind_session_hotkeys(&self, _enable_space_lock: bool) -> Option<Box<dyn Send>> {
    None
  }
  fn selected_text(&self) -> Option<String>;
  fn post_process(&self, system_prompt: &str, user_prompt: &str) -> Result<Option<String>, String>;
  fn now(&self) -> u64;
  fn in_app_voice_active(&self) -> bool {
    false
  }
  fn record_dictation(&self, _event: &DictationEventInput) {}
  fn dispatch_action(&self, _payload: &ActionRequestPayload) -> Result<ActionOutcome, String> {
    Err("Voice actions are unavailable".to_owned())
  }
}

pub trait Take {
  fn snapshot(&self) -> Vec<i16> {
    Vec::new()
  }
  fn finish(self: Box<Self>) -> Vec<i16>;
  fn cancel(self: Box<Self>);
}

pub trait Audio: Send + Sync {
  fn start(&self, device_name: &str) -> Result<Box<dyn Take>, String>;
  fn cue(&self, cue: Cue);
}

#[derive(Clone, Debug, PartialEq)]
pub struct SttOutput {
  pub text: String,
  pub model: Option<String>,
  pub infer_ms: u64,
}

pub trait Stt: Send + Sync {
  fn transcribe(&self, samples: Vec<i16>, language: Option<&str>, prompt: Option<&str>) -> Result<SttOutput, String>;
  fn start_preview(
    &self,
    _samples: Vec<i16>,
    _language: Option<String>,
    _prompt: Option<String>,
    _still_listening: Arc<AtomicBool>,
  ) {
  }
}

pub trait Pill: Send + Sync {
  fn show(&self, phase: PillPhase, message: Option<String>);
}

struct MediaResumeGuard<'a, M: MediaPause> {
  media: &'a M,
  should_resume: bool,
}

impl<M: MediaPause> Drop for MediaResumeGuard<'_, M> {
  fn drop(&mut self) {
    if self.should_resume {
      self.media.resume();
    }
  }
}

pub fn local_engine_only(engine: &str) -> Result<(), String> {
  if engine == "cloud" {
    return Err("System voice uses the local engine only".to_owned());
  }
  Ok(())
}

fn describe(error: &InsertError) -> String {
  match error {
    InsertError::NotTrusted => "Accessibility permission is missing".to_owned(),
    InsertError::SecureInput => "Secure input is active, nothing was typed".to_owned(),
    InsertError::FrontmostChanged => "The focused app changed, command cancelled".to_owned(),
    InsertError::Blocked => "This app is on the block list".to_owned(),
    InsertError::ModifiersHeld => "Release the modifier keys and try again".to_owned(),
    InsertError::TooLong => "The text is too long to paste".to_owned(),
    InsertError::Pasteboard(e) => format!("Clipboard error: {e}"),
    InsertError::Event(e) => format!("Keyboard event error: {e}"),
  }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
  Skipped,
  Done { command: String, pasted_pid: Option<i32> },
}

fn ensure_target_frontmost(svc: &dyn Services, target_pid: i32, pin_target_window: bool) -> Result<FrontApp, String> {
  if let Some(front) = svc.frontmost().filter(|f| f.pid == target_pid) {
    return Ok(front);
  }
  if pin_target_window && svc.activate_pid(target_pid).is_ok() {
    if let Some(front) = svc.frontmost().filter(|f| f.pid == target_pid) {
      return Ok(front);
    }
  }
  Err(describe(&InsertError::FrontmostChanged))
}

pub fn process(
  settings: &SystemVoiceSettings,
  release_pid: i32,
  samples: Vec<i16>,
  svc: &dyn Services,
  stt: &dyn Stt,
  limiter: &mut RateLimiter,
  on_stage: &mut dyn FnMut(Stage) -> bool,
) -> Result<Outcome, String> {
  if is_silence(&samples) {
    return Ok(Outcome::Skipped);
  }
  let speech = speech_ms(&samples);
  if speech < MIN_SPEECH_MS {
    return Ok(Outcome::Skipped);
  }
  if !on_stage(Stage::Transcribing) {
    return Ok(Outcome::Skipped);
  }
  let initial_front = svc.frontmost().filter(|f| f.pid == release_pid);
  let active_url = if settings.auto_modes_enabled {
    initial_front.as_ref().and_then(|f| svc.active_url(f))
  } else {
    None
  };
  let selected = if settings.selected_text_rewrite_enabled && initial_front.is_some() {
    svc.selected_text().filter(|s| !s.trim().is_empty())
  } else {
    None
  };
  let duration_ms = (samples.len() as u64 * 1_000) / (super::capture::TARGET_RATE as u64);
  let lang_hint = if settings.follow_keyboard_layout_lang {
    svc.keyboard_layout_lang()
  } else {
    None
  };
  let stt_prompt = dictionary::build_stt_prompt(&settings.dictionary_terms);
  let stt_out = stt.transcribe(samples, lang_hint.as_deref(), stt_prompt.as_deref())?;
  let text = svc.apply_dictionary(&stt_out.text, &settings.dictionary);
  let text = dictionary::apply_replacements(&text, &settings.replacements);
  let opts = RouteOptions {
    switch_enabled: settings.switch_command_enabled,
    send_enabled: settings.send_command_enabled,
    custom_send_phrases: settings.send_phrases.clone(),
    speech_ms: speech,
  };
  let routed = svc.route(&text, &opts);
  if matches!(routed, Routed::Reject(_)) {
    return Ok(Outcome::Skipped);
  }
  if !limiter.allow(svc.now()) {
    return Err(format!("Rate limit reached: at most {RATE_LIMIT} voice commands per minute"));
  }
  if !on_stage(Stage::Executing) {
    return Ok(Outcome::Skipped);
  }
  let blocked = &settings.blocked_apps;
  match routed {
    Routed::Reject(_) => Ok(Outcome::Skipped),
    Routed::Switch { app } => match svc.resolve_app(&app, &settings.aliases) {
      MatchOutcome::Matched(entry) => {
        svc.activate(&entry)?;
        Ok(Outcome::Done { command: text, pasted_pid: None })
      }
      MatchOutcome::Ambiguous(found) => {
        let names: Vec<&str> = found.iter().take(2).map(|a| a.name.as_str()).collect();
        Err(format!("ambiguous: {}", names.join(" or ")))
      }
      MatchOutcome::NoMatch => Err(format!("No app matched: {app}")),
    },
    Routed::Send => {
      if !settings.send_command_enabled {
        return Err("The send command is disabled".to_owned());
      }
      let _ = ensure_target_frontmost(svc, release_pid, settings.pin_target_window)?;
      svc.enter(release_pid, blocked).map_err(|e| describe(&e))?;
      Ok(Outcome::Done { command: text, pasted_pid: None })
    }
    Routed::Dictate(raw) => {
      let clean = svc.sanitize(&raw);
      if clean.is_empty() {
        return Ok(Outcome::Skipped);
      }
      let (bundle_id, app_name) = initial_front
        .as_ref()
        .map(|f| (f.bundle_id.as_str(), f.app_name.as_str()))
        .unwrap_or(("", ""));
      let mode = modes::resolve_mode(
        bundle_id,
        app_name,
        active_url.as_deref(),
        settings.auto_modes_enabled,
        &settings.app_mode_overrides,
      );
      let final_text = if let Some(expanded) = snippets::match_snippet(&clean, &settings.snippets) {
        expanded.to_owned()
      } else if let Some(ref sel) = selected.filter(|_| looks_like_rewrite_instruction(&clean)) {
        let sys = modes::build_rewrite_system_prompt_with_overrides(
          mode,
          &settings.dictionary_terms,
          &settings.custom_mode_prompts,
        );
        let usr = modes::build_rewrite_user_prompt(sel, &clean);
        match svc.post_process(&sys, &usr) {
          Ok(Some(rewritten)) if !rewritten.trim().is_empty() => {
            dictionary::apply_replacements(rewritten.trim(), &settings.replacements)
          }
          _ => clean,
        }
      } else {
        let sys = modes::build_postprocess_system_prompt_with_options(
          mode,
          &settings.dictionary_terms,
          &modes::PostprocessPromptOptions {
            filler_cleanup_enabled: settings.filler_cleanup_enabled,
            self_correction_enabled: settings.self_correction_enabled,
            translate_target_lang: &settings.translate_target_lang,
            custom_mode_prompts: &settings.custom_mode_prompts,
          },
        );
        match svc.post_process(&sys, &clean) {
          Ok(Some(polished)) if !polished.trim().is_empty() => {
            dictionary::apply_replacements(polished.trim(), &settings.replacements)
          }
          _ if settings.filler_cleanup_enabled => cleanup::strip_fillers(&clean),
          _ => clean,
        }
      };
      if final_text.is_empty() {
        return Ok(Outcome::Skipped);
      }
      let front_app = ensure_target_frontmost(svc, release_pid, settings.pin_target_window)?;
      svc.paste(&final_text, release_pid, blocked).map_err(|e| describe(&e))?;
      let target_app = if !front_app.app_name.trim().is_empty() {
        Some(front_app.app_name)
      } else if !front_app.bundle_id.trim().is_empty() {
        Some(front_app.bundle_id)
      } else {
        None
      };
      svc.record_dictation(&DictationEventInput {
        ts: now_epoch_ms(),
        word_count: count_words(&final_text),
        duration_ms,
        infer_ms: stt_out.infer_ms,
        target_app,
        model: stt_out.model,
        text: final_text.clone(),
      });
      Ok(Outcome::Done { command: final_text, pasted_pid: Some(release_pid) })
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
  Transcribing,
  Executing,
}

pub struct LastPaste {
  pub pid: i32,
  pub at_ms: u64,
}

pub struct Timing {
  pub cap: Duration,
  pub tail: Duration,
  pub min_hold_ms: u64,
  pub preview_initial: Duration,
  pub preview_interval: Duration,
}

impl Default for Timing {
  fn default() -> Self {
    Self {
      cap: Duration::from_secs(30),
      tail: Duration::from_millis(150),
      min_hold_ms: 250,
      preview_initial: Duration::from_secs(2),
      preview_interval: Duration::from_millis(2_500),
    }
  }
}

pub struct Worker<S, A, T, M, P> {
  pub settings: Arc<Mutex<SystemVoiceSettings>>,
  pub shared: Arc<Shared>,
  pub last_paste: Arc<Mutex<Option<LastPaste>>>,
  pub failed_audio: Arc<FailedAudioCache>,
  pub services: S,
  pub audio: A,
  pub stt: T,
  pub media: M,
  pub pill: P,
  pub timing: Timing,
}

impl<S: Services, A: Audio, T: Stt, M: MediaPause, P: Pill> Worker<S, A, T, M, P> {
  pub fn run(&self, rx: Receiver<HotkeyEvent>) {
    let mut limiter = RateLimiter::default();
    while let Ok(event) = rx.recv() {
      match event {
        HotkeyEvent::Pressed => {
          self.session(&rx, &mut limiter);
          while rx.try_recv().is_ok() {}
        }
        HotkeyEvent::RetryLast => {
          self.retry_last(&mut limiter);
        }
        HotkeyEvent::ActionPressed => {
          self.action_session(&rx, &mut limiter);
          while rx.try_recv().is_ok() {}
        }
        _ => {}
      }
    }
  }

  fn settings(&self) -> SystemVoiceSettings {
    self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
  }

  fn fail(&self, reason: String, settings: &SystemVoiceSettings) {
    log::warn!("[system-voice] failed, reason length {}", reason.len());
    self.pill.show(PillPhase::Error, Some(reason.clone()));
    if self.shared.apply(|m| m.fail(reason)) && settings.cues {
      self.audio.cue(Cue::Cancel);
    }
  }

  fn execute_samples(
    &self,
    settings: &SystemVoiceSettings,
    target_pid: i32,
    samples: Vec<i16>,
    limiter: &mut RateLimiter,
  ) {
    if is_silence(&samples) {
      self.shared.apply(|m| m.finish(None));
      self.pill.show(PillPhase::Error, Some("No speech detected".to_owned()));
      return;
    }
    let backup = samples.clone();
    let mut stage = |stage: Stage| match stage {
      Stage::Transcribing => {
        let ok = self.shared.apply(Machine::transcribe);
        if ok {
          self.pill.show(PillPhase::Transcribing, None);
        }
        ok
      }
      Stage::Executing => self.shared.apply(Machine::execute),
    };
    match process(settings, target_pid, samples, &self.services, &self.stt, limiter, &mut stage) {
      Ok(Outcome::Skipped) => {
        self.shared.apply(|m| m.finish(None));
        self.pill.show(PillPhase::Hidden, None);
      }
      Ok(Outcome::Done { command, pasted_pid }) => {
        self.failed_audio.clear();
        if let Some(pid) = pasted_pid {
          *self.last_paste.lock().unwrap_or_else(|e| e.into_inner()) = Some(LastPaste { pid, at_ms: self.services.now() });
        }
        log::info!("[system-voice] executed, command length {}", command.len());
        self.shared.apply(|m| m.finish(Some(command)));
        self.pill.show(PillPhase::Done, None);
      }
      Err(reason) => {
        self.failed_audio.store_i16(&backup, target_pid, self.services.now());
        self.fail(reason, settings);
      }
    }
  }

  fn retry_last(&self, limiter: &mut RateLimiter) {
    let settings = self.settings();
    let Some(cached) = self.failed_audio.take_if_valid(self.services.now()) else {
      return;
    };
    if !self.shared.apply(Machine::listen) {
      return;
    }
    let samples = f32_to_i16(&cached.samples);
    let target_pid = if settings.pin_target_window {
      cached.target_pid
    } else {
      self.services.frontmost().map(|f| f.pid).unwrap_or(cached.target_pid)
    };
    self.execute_samples(&settings, target_pid, samples, limiter);
  }

  fn session(&self, rx: &Receiver<HotkeyEvent>, limiter: &mut RateLimiter) {
    let settings = self.settings();
    if !settings.enabled {
      return;
    }
    if self.services.in_app_voice_active() {
      return;
    }
    if !self.shared.apply(Machine::listen) {
      return;
    }
    let start_front = self.services.frontmost();
    let _media_guard = MediaResumeGuard {
      media: &self.media,
      should_resume: settings.pause_media_during_dictation && self.media.pause_if_playing(),
    };
    let take = match self.audio.start(&settings.input_device_name) {
      Ok(take) => take,
      Err(e) => return self.fail(format!("Microphone unavailable: {e}"), &settings),
    };
    let space_lock = settings.trigger_mode == TriggerMode::Hold && !settings.hotkey.to_ascii_lowercase().contains("space");
    let _session_guard = self.services.bind_session_hotkeys(space_lock);
    self.pill.show(PillPhase::Listening, None);
    if settings.cues {
      self.audio.cue(Cue::Start);
    }
    let pressed_at = self.services.now();
    let started = Instant::now();
    let deadline = started + self.timing.cap;
    let mut hands_free = settings.trigger_mode == TriggerMode::Toggle;
    let mut last_preview: Option<Instant> = None;
    let still_listening = Arc::new(AtomicBool::new(true));
    let preview_prompt = dictionary::build_stt_prompt(&settings.dictionary_terms);
    let preview_lang = if settings.follow_keyboard_layout_lang {
      self.services.keyboard_layout_lang()
    } else {
      None
    };
    loop {
      let remaining = deadline.saturating_duration_since(Instant::now());
      let wait = if settings.live_streaming_preview {
        remaining.min(Duration::from_millis(250))
      } else {
        remaining
      };
      match rx.recv_timeout(wait) {
        Ok(HotkeyEvent::Cancel) => {
          still_listening.store(false, Ordering::SeqCst);
          take.cancel();
          self.shared.apply(|m| m.finish(None));
          if settings.cues {
            self.audio.cue(Cue::Cancel);
          }
          self.pill.show(PillPhase::Hidden, None);
          return;
        }
        Ok(HotkeyEvent::LockHandsFree) if !hands_free => {
          hands_free = true;
          self.pill.show(PillPhase::Listening, Some("Hands-free".to_owned()));
        }
        Ok(HotkeyEvent::Released) if !hands_free => break,
        Ok(HotkeyEvent::Pressed) if hands_free => break,
        Ok(_) => {}
        Err(RecvTimeoutError::Timeout) => {
          if Instant::now() >= deadline {
            still_listening.store(false, Ordering::SeqCst);
            take.cancel();
            return self.fail(format!("Recording exceeded {} s and was cancelled", self.timing.cap.as_secs()), &settings);
          }
          if settings.live_streaming_preview
            && started.elapsed() >= self.timing.preview_initial
            && last_preview.is_none_or(|t| t.elapsed() >= self.timing.preview_interval)
          {
            let snap = take.snapshot();
            if !is_silence(&snap) {
              last_preview = Some(Instant::now());
              self.stt.start_preview(snap, preview_lang.clone(), preview_prompt.clone(), still_listening.clone());
            }
          }
        }
        Err(RecvTimeoutError::Disconnected) => {
          still_listening.store(false, Ordering::SeqCst);
          take.cancel();
          self.pill.show(PillPhase::Hidden, None);
          return;
        }
      }
    }
    still_listening.store(false, Ordering::SeqCst);
    drop(_session_guard);
    if !hands_free
      && settings.trigger_mode == TriggerMode::Hold
      && self.services.now().saturating_sub(pressed_at) < self.timing.min_hold_ms
    {
      take.cancel();
      self.shared.apply(|m| m.finish(None));
      self.pill.show(PillPhase::Hidden, None);
      return;
    }
    let target_front = if settings.pin_target_window {
      start_front.or_else(|| self.services.frontmost())
    } else {
      self.services.frontmost()
    };
    let Some(front) = target_front else {
      take.cancel();
      return self.fail("No focused app".to_owned(), &settings);
    };
    std::thread::sleep(self.timing.tail);
    let samples = take.finish();
    if settings.cues {
      self.audio.cue(Cue::Stop);
    }
    log::info!("[system-voice] captured {} samples", samples.len());
    self.execute_samples(&settings, front.pid, samples, limiter);
  }

  fn action_session(&self, rx: &Receiver<HotkeyEvent>, limiter: &mut RateLimiter) {
    let settings = self.settings();
    if !settings.action_enabled {
      return;
    }
    if !self.shared.apply(Machine::listen) {
      return;
    }
    let _media_guard = MediaResumeGuard {
      media: &self.media,
      should_resume: settings.pause_media_during_dictation && self.media.pause_if_playing(),
    };
    let take = match self.audio.start(&settings.input_device_name) {
      Ok(take) => take,
      Err(e) => return self.fail(format!("Microphone unavailable: {e}"), &settings),
    };
    self.pill.show(PillPhase::Listening, None);
    if settings.cues {
      self.audio.cue(Cue::Start);
    }
    let pressed_at = self.services.now();
    let deadline = Instant::now() + self.timing.cap;
    let stop_event = match settings.trigger_mode {
      TriggerMode::Hold => HotkeyEvent::ActionReleased,
      TriggerMode::Toggle => HotkeyEvent::ActionPressed,
    };
    loop {
      match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(ev) if ev == stop_event => break,
        Ok(_) => {}
        Err(RecvTimeoutError::Timeout) => {
          take.cancel();
          return self.fail(format!("Recording exceeded {} s and was cancelled", self.timing.cap.as_secs()), &settings);
        }
        Err(RecvTimeoutError::Disconnected) => {
          take.cancel();
          self.pill.show(PillPhase::Hidden, None);
          return;
        }
      }
    }
    if settings.trigger_mode == TriggerMode::Hold
      && self.services.now().saturating_sub(pressed_at) < self.timing.min_hold_ms
    {
      take.cancel();
      self.shared.apply(|m| m.finish(None));
      self.pill.show(PillPhase::Hidden, None);
      return;
    }
    std::thread::sleep(self.timing.tail);
    let samples = take.finish();
    if settings.cues {
      self.audio.cue(Cue::Stop);
    }
    if speech_ms(&samples) < MIN_SPEECH_MS {
      self.shared.apply(|m| m.finish(None));
      self.pill.show(PillPhase::Hidden, None);
      return;
    }
    if !self.shared.apply(Machine::transcribe) {
      self.pill.show(PillPhase::Hidden, None);
      return;
    }
    self.pill.show(PillPhase::Transcribing, None);
    let stt_prompt = dictionary::build_stt_prompt(&settings.dictionary_terms);
    let stt_out = match self.stt.transcribe(samples, None, stt_prompt.as_deref()) {
      Ok(out) => out,
      Err(reason) => return self.fail(reason, &settings),
    };
    let text = self.services.apply_dictionary(&stt_out.text, &settings.dictionary);
    let text = dictionary::apply_replacements(&text, &settings.replacements);
    let transcript = self.services.sanitize(&text);
    if transcript.is_empty() {
      self.shared.apply(|m| m.finish(None));
      self.pill.show(PillPhase::Hidden, None);
      return;
    }
    if !limiter.allow(self.services.now()) {
      return self.fail(format!("Rate limit reached: at most {RATE_LIMIT} voice commands per minute"), &settings);
    }
    if !self.shared.apply(Machine::execute) {
      self.pill.show(PillPhase::Hidden, None);
      return;
    }
    let id = format!("action-{}-{}", ACTION_SEQ.fetch_add(1, Ordering::Relaxed), self.services.now());
    let payload = ActionRequestPayload {
      id,
      transcript: transcript.clone(),
      default_page: settings.action_default_page.clone(),
    };
    match self.services.dispatch_action(&payload) {
      Ok(outcome) if outcome.ok => {
        let msg = if outcome.message.trim().is_empty() {
          transcript
        } else {
          outcome.message
        };
        self.shared.apply(|m| m.finish(Some(msg.clone())));
        self.pill.show(PillPhase::Done, Some(msg));
      }
      Ok(outcome) => {
        let reason = if outcome.message.trim().is_empty() {
          "Action failed".to_owned()
        } else {
          outcome.message
        };
        self.fail(reason, &settings);
      }
      Err(reason) => self.fail(reason, &settings),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::system_voice::router::RejectReason;
  use crate::system_voice::state::VoiceState;
  use std::collections::VecDeque;
  use std::sync::atomic::{AtomicU64, Ordering};
  use std::sync::mpsc::channel;

  fn entry(name: &str) -> AppEntry {
    AppEntry { name: name.to_owned(), names: vec![], bundle_id: String::new(), path: String::new(), running: true, pid: Some(7) }
  }

  struct Fake {
    routed: Mutex<Routed>,
    route_passthrough: Mutex<bool>,
    resolve: Mutex<MatchOutcome>,
    front_pid: AtomicU64,
    front_bundle: Mutex<String>,
    front_name: Mutex<String>,
    front_url: Mutex<Option<String>>,
    layout_lang: Mutex<Option<String>>,
    can_reactivate: std::sync::atomic::AtomicBool,
    in_app_voice: std::sync::atomic::AtomicBool,
    selected: Mutex<Option<String>>,
    llm_reply: Mutex<Option<String>>,
    llm_prompts: Mutex<Vec<(String, String)>>,
    clock: AtomicU64,
    calls: Mutex<Vec<String>>,
    recorded: Mutex<Vec<DictationEventInput>>,
    paste_result: Mutex<Result<(), InsertError>>,
    dispatched_actions: Mutex<Vec<ActionRequestPayload>>,
    action_reply: Mutex<Result<ActionOutcome, String>>,
  }

  impl Fake {
    fn new(routed: Routed) -> Arc<Self> {
      Arc::new(Self {
        routed: Mutex::new(routed),
        route_passthrough: Mutex::new(false),
        resolve: Mutex::new(MatchOutcome::NoMatch),
        front_pid: AtomicU64::new(100),
        front_bundle: Mutex::new("com.example.app".to_owned()),
        front_name: Mutex::new("Example".to_owned()),
        front_url: Mutex::new(None),
        layout_lang: Mutex::new(None),
        can_reactivate: std::sync::atomic::AtomicBool::new(false),
        in_app_voice: std::sync::atomic::AtomicBool::new(false),
        selected: Mutex::new(None),
        llm_reply: Mutex::new(None),
        llm_prompts: Mutex::new(vec![]),
        clock: AtomicU64::new(1_000),
        calls: Mutex::new(vec![]),
        recorded: Mutex::new(vec![]),
        paste_result: Mutex::new(Ok(())),
        dispatched_actions: Mutex::new(vec![]),
        action_reply: Mutex::new(Ok(ActionOutcome { ok: true, message: "Task created: hi".into() })),
      })
    }
    fn calls(&self) -> Vec<String> {
      self.calls.lock().unwrap().clone()
    }
    fn log(&self, s: &str) {
      self.calls.lock().unwrap().push(s.to_owned());
    }
  }

  impl Services for Arc<Fake> {
    fn route(&self, utterance: &str, _: &RouteOptions) -> Routed {
      if *self.route_passthrough.lock().unwrap() {
        return Routed::Dictate(utterance.to_owned());
      }
      self.routed.lock().unwrap().clone()
    }
    fn apply_dictionary(&self, text: &str, _: &[DictEntry]) -> String {
      text.to_owned()
    }
    fn sanitize(&self, text: &str) -> String {
      text.trim().to_owned()
    }
    fn resolve_app(&self, _: &str, _: &str) -> MatchOutcome {
      self.resolve.lock().unwrap().clone()
    }
    fn activate(&self, app: &AppEntry) -> Result<(), String> {
      self.log(&format!("activate {}", app.name));
      Ok(())
    }
    fn activate_pid(&self, pid: i32) -> Result<(), String> {
      if self.can_reactivate.load(Ordering::SeqCst) {
        self.log(&format!("activate_pid {pid}"));
        self.front_pid.store(pid as u64, Ordering::SeqCst);
        Ok(())
      } else {
        Err(format!("cannot activate {pid}"))
      }
    }
    fn paste(&self, text: &str, _: i32, _: &[String]) -> Result<(), InsertError> {
      self.log(&format!("paste {text}"));
      self.paste_result.lock().unwrap().clone()
    }
    fn enter(&self, _: i32, _: &[String]) -> Result<(), InsertError> {
      self.log("enter");
      Ok(())
    }
    fn frontmost(&self) -> Option<FrontApp> {
      let pid = self.front_pid.load(Ordering::SeqCst) as i32;
      let bundle_id = if pid == 1 {
        OWN_BUNDLE_ID.to_owned()
      } else {
        self.front_bundle.lock().unwrap().clone()
      };
      let app_name = self.front_name.lock().unwrap().clone();
      Some(FrontApp { pid, bundle_id, app_name })
    }
    fn active_url(&self, _: &FrontApp) -> Option<String> {
      self.front_url.lock().unwrap().clone()
    }
    fn keyboard_layout_lang(&self) -> Option<String> {
      self.layout_lang.lock().unwrap().clone()
    }
    fn selected_text(&self) -> Option<String> {
      self.selected.lock().unwrap().clone()
    }
    fn post_process(&self, system_prompt: &str, user_prompt: &str) -> Result<Option<String>, String> {
      self.llm_prompts.lock().unwrap().push((system_prompt.to_owned(), user_prompt.to_owned()));
      Ok(self.llm_reply.lock().unwrap().clone())
    }
    fn now(&self) -> u64 {
      self.clock.load(Ordering::SeqCst)
    }
    fn in_app_voice_active(&self) -> bool {
      self.in_app_voice.load(Ordering::SeqCst)
    }
    fn record_dictation(&self, event: &DictationEventInput) {
      self.recorded.lock().unwrap().push(event.clone());
    }
    fn dispatch_action(&self, payload: &ActionRequestPayload) -> Result<ActionOutcome, String> {
      self.dispatched_actions.lock().unwrap().push(payload.clone());
      self.action_reply.lock().unwrap().clone()
    }
  }

  struct FakeStt {
    text: String,
    calls: Mutex<u32>,
    last_lang: Mutex<Option<String>>,
    last_prompt: Mutex<Option<String>>,
    fail_next: Mutex<Option<String>>,
    previews: Mutex<u32>,
  }

  impl Stt for FakeStt {
    fn transcribe(&self, _: Vec<i16>, language: Option<&str>, prompt: Option<&str>) -> Result<SttOutput, String> {
      *self.calls.lock().unwrap() += 1;
      *self.last_lang.lock().unwrap() = language.map(str::to_owned);
      *self.last_prompt.lock().unwrap() = prompt.map(str::to_owned);
      if let Some(err) = self.fail_next.lock().unwrap().take() {
        return Err(err);
      }
      if self.text == "cloud" {
        local_engine_only("cloud")?;
      }
      Ok(SttOutput {
        text: self.text.clone(),
        model: Some("whisper-base".into()),
        infer_ms: 120,
      })
    }
    fn start_preview(&self, _: Vec<i16>, _: Option<String>, _: Option<String>, _: Arc<AtomicBool>) {
      *self.previews.lock().unwrap() += 1;
    }
  }

  fn speech() -> Vec<i16> {
    (0..16_000).map(|i| ((i as f32 * 0.3).sin() * 8000.0) as i16).collect()
  }

  fn settings(send: bool) -> SystemVoiceSettings {
    SystemVoiceSettings { enabled: true, send_command_enabled: send, ..SystemVoiceSettings::default() }
  }

  fn run(fake: &Arc<Fake>, s: &SystemVoiceSettings, samples: Vec<i16>, stt: &FakeStt, limiter: &mut RateLimiter) -> Result<Outcome, String> {
    process(s, 100, samples, fake, stt, limiter, &mut |_| true)
  }

  fn stt(text: &str) -> FakeStt {
    FakeStt {
      text: text.to_owned(),
      calls: Mutex::new(0),
      last_lang: Mutex::new(None),
      last_prompt: Mutex::new(None),
      fail_next: Mutex::new(None),
      previews: Mutex::new(0),
    }
  }

  #[test]
  fn send_presses_enter_only_when_enabled() {
    let fake = Fake::new(Routed::Send);
    let ok = run(&fake, &settings(true), speech(), &stt("send"), &mut RateLimiter::default());
    assert!(matches!(ok, Ok(Outcome::Done { .. })));
    assert_eq!(fake.calls(), vec!["enter"]);
    let fake = Fake::new(Routed::Send);
    assert!(run(&fake, &settings(false), speech(), &stt("send"), &mut RateLimiter::default()).is_err());
    assert!(fake.calls().is_empty());
  }

  #[test]
  fn dictation_pastes_the_sanitized_text_and_reports_the_pid() {
    let fake = Fake::new(Routed::Dictate("  hello world  ".into()));
    let out = run(&fake, &settings(false), speech(), &stt("hello world"), &mut RateLimiter::default());
    assert_eq!(out, Ok(Outcome::Done { command: "hello world".into(), pasted_pid: Some(100) }));
    assert_eq!(fake.calls(), vec!["paste hello world"]);
    let events = fake.recorded.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].word_count, 2);
    assert_eq!(events[0].duration_ms, 1_000);
    assert_eq!(events[0].infer_ms, 120);
    assert_eq!(events[0].target_app.as_deref(), Some("Example"));
    assert_eq!(events[0].model.as_deref(), Some("whisper-base"));
    assert_eq!(events[0].text, "hello world");
  }

  #[test]
  fn a_switch_activates_the_matched_app() {
    let fake = Fake::new(Routed::Switch { app: "mail".into() });
    *fake.resolve.lock().unwrap() = MatchOutcome::Matched(entry("Mail"));
    assert!(run(&fake, &settings(false), speech(), &stt("open mail"), &mut RateLimiter::default()).is_ok());
    assert_eq!(fake.calls(), vec!["activate Mail"]);
  }

  #[test]
  fn a_failed_switch_never_pastes() {
    let routed = Routed::Switch { app: "teligram".into() };
    let fake = Fake::new(routed);
    let err = run(&fake, &settings(true), speech(), &stt("switch to teligram"), &mut RateLimiter::default()).unwrap_err();
    assert_eq!(err, "No app matched: teligram");
    assert!(fake.calls().is_empty());
  }

  #[test]
  fn an_ambiguous_switch_does_nothing() {
    let fake = Fake::new(Routed::Switch { app: "code".into() });
    *fake.resolve.lock().unwrap() = MatchOutcome::Ambiguous(vec![entry("Code"), entry("Codex")]);
    let err = run(&fake, &settings(true), speech(), &stt("open code"), &mut RateLimiter::default()).unwrap_err();
    assert_eq!(err, "ambiguous: Code or Codex");
    assert!(fake.calls().is_empty());
  }

  #[test]
  fn the_eleventh_command_in_a_minute_is_refused() {
    let fake = Fake::new(Routed::Dictate("x".into()));
    let mut limiter = RateLimiter::default();
    for _ in 0..10 {
      assert!(run(&fake, &settings(false), speech(), &stt("x"), &mut limiter).is_ok());
    }
    let err = run(&fake, &settings(false), speech(), &stt("x"), &mut limiter).unwrap_err();
    assert!(err.starts_with("Rate limit"), "{err}");
    assert_eq!(fake.calls().len(), 10);
  }

  #[test]
  fn a_changed_frontmost_app_aborts_paste_and_enter() {
    for routed in [Routed::Dictate("x".into()), Routed::Send] {
      let fake = Fake::new(routed);
      fake.front_pid.store(999, Ordering::SeqCst);
      let err = run(&fake, &settings(true), speech(), &stt("x"), &mut RateLimiter::default()).unwrap_err();
      assert!(err.contains("focused app changed"), "{err}");
      assert!(fake.calls().is_empty());
    }
  }

  #[test]
  fn silence_skips_stt_entirely() {
    let fake = Fake::new(Routed::Dictate("x".into()));
    let s = stt("x");
    let out = run(&fake, &settings(false), vec![0; 16_000], &s, &mut RateLimiter::default());
    assert_eq!(out, Ok(Outcome::Skipped));
    assert_eq!(*s.calls.lock().unwrap(), 0);
  }

  #[test]
  fn rejected_text_is_dropped_quietly() {
    let fake = Fake::new(Routed::Reject(RejectReason::Hallucination));
    assert_eq!(run(&fake, &settings(true), speech(), &stt("thanks"), &mut RateLimiter::default()), Ok(Outcome::Skipped));
    assert!(fake.calls().is_empty());
  }

  #[test]
  fn a_cloud_engine_is_refused_before_any_audio_leaves() {
    assert_eq!(local_engine_only("cloud").unwrap_err(), "System voice uses the local engine only");
    assert!(local_engine_only("local").is_ok());
    let fake = Fake::new(Routed::Dictate("x".into()));
    let err = run(&fake, &settings(false), speech(), &stt("cloud"), &mut RateLimiter::default()).unwrap_err();
    assert_eq!(err, "System voice uses the local engine only");
    assert!(fake.calls().is_empty());
  }

  #[test]
  fn a_paste_failure_is_reported() {
    let fake = Fake::new(Routed::Dictate("x".into()));
    *fake.paste_result.lock().unwrap() = Err(InsertError::SecureInput);
    let err = run(&fake, &settings(false), speech(), &stt("x"), &mut RateLimiter::default()).unwrap_err();
    assert!(err.contains("Secure input"), "{err}");
  }

  struct FakeTake {
    samples: Vec<i16>,
    log: Arc<Mutex<Vec<String>>>,
  }

  impl Take for FakeTake {
    fn snapshot(&self) -> Vec<i16> {
      self.samples.clone()
    }
    fn finish(self: Box<Self>) -> Vec<i16> {
      self.log.lock().unwrap().push("finish".into());
      self.samples
    }
    fn cancel(self: Box<Self>) {
      self.log.lock().unwrap().push("cancel".into());
    }
  }

  struct FakeAudio {
    log: Arc<Mutex<Vec<String>>>,
    starts: Mutex<VecDeque<Result<(), String>>>,
    samples: Mutex<Vec<i16>>,
  }

  impl Audio for FakeAudio {
    fn start(&self, _: &str) -> Result<Box<dyn Take>, String> {
      let samples = self.samples.lock().unwrap().clone();
      self
        .starts
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or(Ok(()))
        .map(|_| Box::new(FakeTake { samples, log: self.log.clone() }) as Box<dyn Take>)
    }
    fn cue(&self, cue: Cue) {
      self.log.lock().unwrap().push(format!("{cue:?}"));
    }
  }

  struct FakeMedia {
    was_playing: std::sync::atomic::AtomicBool,
    log: Arc<Mutex<Vec<String>>>,
  }

  impl MediaPause for Arc<FakeMedia> {
    fn pause_if_playing(&self) -> bool {
      self.log.lock().unwrap().push("media:pause".into());
      self.was_playing.load(Ordering::SeqCst)
    }
    fn resume(&self) {
      self.log.lock().unwrap().push("media:resume".into());
    }
  }

  struct FakePill {
    phases: Arc<Mutex<Vec<PillPhase>>>,
    messages: Arc<Mutex<Vec<Option<String>>>>,
  }

  impl Pill for Arc<FakePill> {
    fn show(&self, phase: PillPhase, message: Option<String>) {
      self.phases.lock().unwrap().push(phase);
      self.messages.lock().unwrap().push(message);
    }
  }

  struct Rig {
    fake: Arc<Fake>,
    log: Arc<Mutex<Vec<String>>>,
    media: Arc<FakeMedia>,
    media_log: Arc<Mutex<Vec<String>>>,
    pill_phases: Arc<Mutex<Vec<PillPhase>>>,
    pill_messages: Arc<Mutex<Vec<Option<String>>>>,
    shared: Arc<Shared>,
    settings: Arc<Mutex<SystemVoiceSettings>>,
    last_paste: Arc<Mutex<Option<LastPaste>>>,
    failed_audio: Arc<FailedAudioCache>,
    worker: Worker<Arc<Fake>, Arc<FakeAudio>, Arc<FakeStt>, Arc<FakeMedia>, Arc<FakePill>>,
  }

  impl Audio for Arc<FakeAudio> {
    fn start(&self, d: &str) -> Result<Box<dyn Take>, String> {
      (**self).start(d)
    }
    fn cue(&self, c: Cue) {
      (**self).cue(c)
    }
  }

  impl Stt for Arc<FakeStt> {
    fn transcribe(&self, s: Vec<i16>, language: Option<&str>, prompt: Option<&str>) -> Result<SttOutput, String> {
      (**self).transcribe(s, language, prompt)
    }
    fn start_preview(&self, s: Vec<i16>, language: Option<String>, prompt: Option<String>, still_listening: Arc<AtomicBool>) {
      (**self).start_preview(s, language, prompt, still_listening)
    }
  }

  fn rig(routed: Routed, cap_ms: u64) -> Rig {
    let fake = Fake::new(routed);
    let log = Arc::new(Mutex::new(vec![]));
    let media_log = Arc::new(Mutex::new(vec![]));
    let media = Arc::new(FakeMedia { was_playing: std::sync::atomic::AtomicBool::new(false), log: media_log.clone() });
    let pill_phases = Arc::new(Mutex::new(vec![]));
    let pill_messages = Arc::new(Mutex::new(vec![]));
    let pill = Arc::new(FakePill { phases: pill_phases.clone(), messages: pill_messages.clone() });
    let shared = Arc::new(Shared::new(Box::new(|| {})));
    let settings = Arc::new(Mutex::new(settings(true)));
    let last_paste = Arc::new(Mutex::new(None));
    let failed_audio = Arc::new(FailedAudioCache::default());
    let worker = Worker {
      settings: settings.clone(),
      shared: shared.clone(),
      last_paste: last_paste.clone(),
      failed_audio: failed_audio.clone(),
      services: fake.clone(),
      audio: Arc::new(FakeAudio { log: log.clone(), starts: Mutex::new(VecDeque::new()), samples: Mutex::new(speech()) }),
      stt: Arc::new(stt("hi")),
      media: media.clone(),
      pill,
      timing: Timing {
        cap: Duration::from_millis(cap_ms),
        tail: Duration::ZERO,
        min_hold_ms: 250,
        preview_initial: Duration::from_secs(2),
        preview_interval: Duration::from_millis(2_500),
      },
    };
    Rig { fake, log, media, media_log, pill_phases, pill_messages, shared, settings, last_paste, failed_audio, worker }
  }

  fn drive(rig: &Rig, events: &[HotkeyEvent]) {
    let (tx, rx) = channel();
    for e in events {
      tx.send(*e).unwrap();
    }
    drop(tx);
    rig.worker.run(rx);
  }

  #[test]
  fn hold_then_release_pastes_and_remembers_the_paste() {
    let rig = rig(Routed::Dictate("hello".into()), 5_000);
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    let fake = rig.fake.clone();
    let releaser = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(50));
      fake.clock.fetch_add(800, Ordering::SeqCst);
      tx.send(HotkeyEvent::Released).unwrap();
    });
    rig.worker.run(rx);
    releaser.join().unwrap();
    assert_eq!(rig.fake.calls(), vec!["paste hello"]);
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert_eq!(rig.shared.with(|m| m.last_command().map(str::to_owned)), Some("hello".into()));
    assert_eq!(rig.last_paste.lock().unwrap().as_ref().map(|p| p.pid), Some(100));
    assert_eq!(*rig.log.lock().unwrap(), vec!["Start", "finish", "Stop"]);
  }

  #[test]
  fn a_short_tap_never_reaches_stt_or_the_target() {
    let rig = rig(Routed::Dictate("hello".into()), 5_000);
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    tx.send(HotkeyEvent::Released).unwrap();
    drop(tx);
    rig.worker.run(rx);
    assert!(rig.fake.calls().is_empty());
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert!(rig.log.lock().unwrap().contains(&"cancel".to_owned()));
  }

  #[test]
  fn toggle_mode_starts_on_first_tap_and_stops_on_second_tap() {
    let rig = rig(Routed::Dictate("hands free".into()), 5_000);
    rig.settings.lock().unwrap().trigger_mode = TriggerMode::Toggle;
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    tx.send(HotkeyEvent::Released).unwrap();
    tx.send(HotkeyEvent::Pressed).unwrap();
    tx.send(HotkeyEvent::Released).unwrap();
    drop(tx);
    rig.worker.run(rx);
    assert_eq!(rig.fake.calls(), vec!["paste hands free"]);
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert_eq!(rig.shared.with(|m| m.last_command().map(str::to_owned)), Some("hands free".into()));
    assert_eq!(rig.last_paste.lock().unwrap().as_ref().map(|p| p.pid), Some(100));
    assert_eq!(*rig.log.lock().unwrap(), vec!["Start", "finish", "Stop"]);
  }

  #[test]
  fn browser_url_mode_is_passed_into_llm_post_processing() {
    let fake = Fake::new(Routed::Dictate("fix bug in pull request".into()));
    *fake.front_bundle.lock().unwrap() = "com.google.Chrome".into();
    *fake.front_name.lock().unwrap() = "Google Chrome".into();
    *fake.front_url.lock().unwrap() = Some("https://github.com/tmgr-dev/frontend/pull/1".into());
    *fake.llm_reply.lock().unwrap() = Some("Fix bug in pull request".into());
    let s = SystemVoiceSettings { auto_modes_enabled: true, ..settings(false) };
    let out = run(&fake, &s, speech(), &stt("fix bug in pull request"), &mut RateLimiter::default()).unwrap();
    assert_eq!(out, Outcome::Done { command: "Fix bug in pull request".into(), pasted_pid: Some(100) });
    let prompts = fake.llm_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].0.contains("Mode: Code / Terminal"));
  }

  #[test]
  fn the_hard_cap_cancels_and_never_executes() {
    let rig = rig(Routed::Send, 60);
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    std::thread::scope(|scope| {
      let worker = scope.spawn(|| rig.worker.run(rx));
      std::thread::sleep(Duration::from_millis(300));
      tx.send(HotkeyEvent::Released).unwrap();
      drop(tx);
      worker.join().unwrap();
    });
    assert!(rig.fake.calls().is_empty());
    assert_eq!(rig.shared.state(), VoiceState::Error);
    assert!(rig.shared.with(|m| m.last_error().unwrap().contains("exceeded")));
    let log = rig.log.lock().unwrap();
    assert!(log.contains(&"cancel".to_owned()));
    assert!(!log.contains(&"finish".to_owned()));
  }

  #[test]
  fn presses_are_ignored_when_disabled_or_paused_or_in_app_voice_active() {
    let rig_disabled = rig(Routed::Send, 5_000);
    rig_disabled.settings.lock().unwrap().enabled = false;
    drive(&rig_disabled, &[HotkeyEvent::Pressed, HotkeyEvent::Released]);
    assert!(rig_disabled.log.lock().unwrap().is_empty());

    let rig_paused = rig(Routed::Send, 5_000);
    rig_paused.shared.apply(Machine::pause);
    drive(&rig_paused, &[HotkeyEvent::Pressed, HotkeyEvent::Released]);
    assert!(rig_paused.log.lock().unwrap().is_empty());
    assert_eq!(rig_paused.shared.state(), VoiceState::Paused);

    let rig_in_app = rig(Routed::Send, 5_000);
    rig_in_app.fake.in_app_voice.store(true, Ordering::SeqCst);
    drive(&rig_in_app, &[HotkeyEvent::Pressed, HotkeyEvent::Released]);
    assert!(rig_in_app.log.lock().unwrap().is_empty());
    assert_eq!(rig_in_app.shared.state(), VoiceState::Idle);
  }

  #[test]
  fn dictation_works_inside_tmgr_when_in_app_voice_is_inactive() {
    let rig = rig(Routed::Dictate("hello tmgr".into()), 5_000);
    rig.fake.front_pid.store(1, Ordering::SeqCst);
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    let fake = rig.fake.clone();
    let releaser = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(50));
      fake.clock.fetch_add(800, Ordering::SeqCst);
      tx.send(HotkeyEvent::Released).unwrap();
    });
    rig.worker.run(rx);
    releaser.join().unwrap();
    assert_eq!(rig.fake.frontmost().unwrap().bundle_id, OWN_BUNDLE_ID);
    assert_eq!(rig.fake.calls(), vec!["paste hello tmgr"]);
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert_eq!(rig.last_paste.lock().unwrap().as_ref().map(|p| p.pid), Some(1));
  }

  #[test]
  fn a_missing_microphone_is_an_error_not_a_hang() {
    let rig = rig(Routed::Send, 5_000);
    rig.worker.audio.starts.lock().unwrap().push_back(Err("denied".into()));
    drive(&rig, &[HotkeyEvent::Pressed, HotkeyEvent::Released]);
    assert_eq!(rig.shared.state(), VoiceState::Error);
    assert!(rig.shared.with(|m| m.last_error().unwrap().contains("denied")));
    assert!(rig.fake.calls().is_empty());
    assert_eq!(*rig.pill_phases.lock().unwrap(), vec![PillPhase::Error]);
  }

  #[test]
  fn pill_follows_listening_transcribing_done_and_media_resumes_only_when_playing() {
    let rig = rig(Routed::Dictate("hello".into()), 5_000);
    rig.media.was_playing.store(true, Ordering::SeqCst);
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    let fake = rig.fake.clone();
    let releaser = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(30));
      fake.clock.fetch_add(600, Ordering::SeqCst);
      tx.send(HotkeyEvent::Released).unwrap();
    });
    rig.worker.run(rx);
    releaser.join().unwrap();
    assert_eq!(*rig.pill_phases.lock().unwrap(), vec![PillPhase::Listening, PillPhase::Transcribing, PillPhase::Done]);
    assert_eq!(*rig.media_log.lock().unwrap(), vec!["media:pause", "media:resume"]);
  }

  #[test]
  fn media_is_not_resumed_when_nothing_was_playing_and_skipped_when_setting_off() {
    let rig_idle = rig(Routed::Dictate("hello".into()), 5_000);
    rig_idle.media.was_playing.store(false, Ordering::SeqCst);
    drive(&rig_idle, &[HotkeyEvent::Pressed, HotkeyEvent::Released]);
    assert_eq!(*rig_idle.media_log.lock().unwrap(), vec!["media:pause"]);
    assert_eq!(*rig_idle.pill_phases.lock().unwrap(), vec![PillPhase::Listening, PillPhase::Hidden]);

    let rig_off = rig(Routed::Dictate("hello".into()), 5_000);
    rig_off.media.was_playing.store(true, Ordering::SeqCst);
    rig_off.settings.lock().unwrap().pause_media_during_dictation = false;
    drive(&rig_off, &[HotkeyEvent::Pressed, HotkeyEvent::Released]);
    assert!(rig_off.media_log.lock().unwrap().is_empty());
  }

  #[test]
  fn dictionary_terms_reach_stt_prompt_and_replacements_run_deterministically() {
    use crate::system_voice::types::ReplacementRule;
    let fake = Fake::new(Routed::Dictate(String::new()));
    *fake.route_passthrough.lock().unwrap() = true;
    let s = SystemVoiceSettings {
      dictionary_terms: vec!["TMGR".into(), "Hetzner".into(), "Infisical".into()],
      replacements: vec![
        ReplacementRule { from: "манул".into(), to: "Manul".into() },
        ReplacementRule { from: "тире".into(), to: "—".into() },
      ],
      ..settings(false)
    };
    let mock_stt = stt("Привет манул тире тест");
    let out = run(&fake, &s, speech(), &mock_stt, &mut RateLimiter::default()).unwrap();
    assert_eq!(mock_stt.last_prompt.lock().unwrap().as_deref(), Some("TMGR, Hetzner, Infisical"));
    assert_eq!(out, Outcome::Done { command: "Привет Manul — тест".into(), pasted_pid: Some(100) });
    assert_eq!(fake.calls(), vec!["paste Привет Manul — тест"]);
  }

  #[test]
  fn app_mode_and_terms_are_passed_into_llm_post_processing() {
    let fake = Fake::new(Routed::Dictate("run cargo test".into()));
    *fake.front_bundle.lock().unwrap() = "com.todesktop.230313mzl4w4u92".into();
    *fake.front_name.lock().unwrap() = "Cursor".into();
    *fake.llm_reply.lock().unwrap() = Some("cargo test".into());
    let s = SystemVoiceSettings {
      dictionary_terms: vec!["R2DBC".into()],
      auto_modes_enabled: true,
      ..settings(false)
    };
    let out = run(&fake, &s, speech(), &stt("run cargo test"), &mut RateLimiter::default()).unwrap();
    assert_eq!(out, Outcome::Done { command: "cargo test".into(), pasted_pid: Some(100) });
    let prompts = fake.llm_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].0.contains("Mode: Code / Terminal"));
    assert!(prompts[0].0.contains("R2DBC"));
    assert_eq!(prompts[0].1, "run cargo test");
  }

  #[test]
  fn selected_text_rewrite_routes_selection_and_instruction_to_llm() {
    let fake = Fake::new(Routed::Dictate("переведи на английский".into()));
    *fake.front_bundle.lock().unwrap() = "com.apple.mail".into();
    *fake.front_name.lock().unwrap() = "Mail".into();
    *fake.selected.lock().unwrap() = Some("Привет, коллеги!".into());
    *fake.llm_reply.lock().unwrap() = Some("Hello, colleagues!".into());
    let s = SystemVoiceSettings {
      selected_text_rewrite_enabled: true,
      ..settings(false)
    };
    let out = run(&fake, &s, speech(), &stt("переведи на английский"), &mut RateLimiter::default()).unwrap();
    assert_eq!(out, Outcome::Done { command: "Hello, colleagues!".into(), pasted_pid: Some(100) });
    assert_eq!(fake.calls(), vec!["paste Hello, colleagues!"]);
    let prompts = fake.llm_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].0.contains("Mode: Formal"));
    assert!(prompts[0].1.contains("<selected_text>\nПривет, коллеги!\n</selected_text>"));
    assert!(prompts[0].1.contains("<instruction>\nпереведи на английский\n</instruction>"));
  }

  #[test]
  fn selected_text_rewrite_falls_back_cleanly_when_disabled_or_not_instruction() {
    let fake = Fake::new(Routed::Dictate("обычный текст".into()));
    *fake.selected.lock().unwrap() = Some("old text".into());
    *fake.llm_reply.lock().unwrap() = Some("обычный текст".into());
    let s = SystemVoiceSettings {
      selected_text_rewrite_enabled: true,
      ..settings(false)
    };
    let _ = run(&fake, &s, speech(), &stt("обычный текст"), &mut RateLimiter::default()).unwrap();
    let prompts = fake.llm_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert!(!prompts[0].1.contains("<selected_text>"));

    let fake_off = Fake::new(Routed::Dictate("сократи".into()));
    *fake_off.selected.lock().unwrap() = Some("very long text".into());
    let s_off = SystemVoiceSettings {
      selected_text_rewrite_enabled: false,
      ..settings(false)
    };
    let out = run(&fake_off, &s_off, speech(), &stt("сократи"), &mut RateLimiter::default()).unwrap();
    assert_eq!(out, Outcome::Done { command: "сократи".into(), pasted_pid: Some(100) });
    assert!(!fake_off.llm_prompts.lock().unwrap()[0].1.contains("<selected_text>"));
  }

  #[test]
  fn looks_like_rewrite_instruction_distinguishes_edits_from_dictation() {
    for yes in [
      "переведи на английский",
      "Сократи это",
      "сделай вежливее",
      "исправь ошибки",
      "Translate to Spanish",
      "shorten",
      "make it more formal",
      "fix grammar",
      "rewrite as bullet points",
    ] {
      assert!(looks_like_rewrite_instruction(yes), "expected rewrite: {yes}");
    }
    for no in ["", "привет как дела", "hello world", "собрание в три часа", "meeting at 3pm"] {
      assert!(!looks_like_rewrite_instruction(no), "expected dictation: {no}");
    }
  }

  #[test]
  fn voice_snippet_expands_verbatim_and_bypasses_llm() {
    use crate::system_voice::types::VoiceSnippet;
    let fake = Fake::new(Routed::Dictate("Мой календарь!".into()));
    *fake.llm_reply.lock().unwrap() = Some("should not be used".into());
    let s = SystemVoiceSettings {
      snippets: vec![VoiceSnippet {
        trigger: "мой календарь".into(),
        content: "https://cal.example.com/u/alex\nMon-Fri 10:00".into(),
      }],
      ..settings(false)
    };
    let out = run(&fake, &s, speech(), &stt("Мой календарь!"), &mut RateLimiter::default()).unwrap();
    assert_eq!(
      out,
      Outcome::Done {
        command: "https://cal.example.com/u/alex\nMon-Fri 10:00".into(),
        pasted_pid: Some(100),
      }
    );
    assert!(fake.llm_prompts.lock().unwrap().is_empty());
  }

  #[test]
  fn deterministic_filler_cleanup_runs_when_llm_inactive_and_respects_flag() {
    let fake = Fake::new(Routed::Dictate("Привет, эээ, как дела?".into()));
    let s_on = SystemVoiceSettings { filler_cleanup_enabled: true, ..settings(false) };
    let out_on = run(&fake, &s_on, speech(), &stt("Привет, эээ, как дела?"), &mut RateLimiter::default()).unwrap();
    assert_eq!(out_on, Outcome::Done { command: "Привет, как дела?".into(), pasted_pid: Some(100) });

    let fake_off = Fake::new(Routed::Dictate("Привет, эээ, как дела?".into()));
    let s_off = SystemVoiceSettings { filler_cleanup_enabled: false, ..settings(false) };
    let out_off = run(&fake_off, &s_off, speech(), &stt("Привет, эээ, как дела?"), &mut RateLimiter::default()).unwrap();
    assert_eq!(out_off, Outcome::Done { command: "Привет, эээ, как дела?".into(), pasted_pid: Some(100) });
  }

  #[test]
  fn translation_and_custom_mode_prompt_reach_llm() {
    use std::collections::HashMap;
    let fake = Fake::new(Routed::Dictate("привет команда".into()));
    *fake.front_bundle.lock().unwrap() = "ru.keepcoder.Telegram".into();
    *fake.front_name.lock().unwrap() = "Telegram".into();
    *fake.llm_reply.lock().unwrap() = Some("Hey team".into());
    let s = SystemVoiceSettings {
      translate_target_lang: "en".into(),
      custom_mode_prompts: HashMap::from([("chat".into(), "Use super casual tone.".into())]),
      ..settings(false)
    };
    let out = run(&fake, &s, speech(), &stt("привет команда"), &mut RateLimiter::default()).unwrap();
    assert_eq!(out, Outcome::Done { command: "Hey team".into(), pasted_pid: Some(100) });
    let prompts = fake.llm_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].0.contains("Use super casual tone."));
    assert!(prompts[0].0.contains("Translate the dictated text naturally into English."));
  }

  #[test]
  fn silence_vad_guard_detects_silence_and_skips_stt_with_no_speech_pill() {
    assert!(is_silence(&[]));
    assert!(is_silence(&vec![0; 16_000]));
    assert!(is_silence(&vec![20; 16_000]));
    assert!(!is_silence(&speech()));

    let rig = rig(Routed::Dictate("hallucination".into()), 5_000);
    *rig.worker.audio.samples.lock().unwrap() = vec![15; 16_000];
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    let fake = rig.fake.clone();
    let releaser = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(20));
      fake.clock.fetch_add(600, Ordering::SeqCst);
      tx.send(HotkeyEvent::Released).unwrap();
    });
    rig.worker.run(rx);
    releaser.join().unwrap();

    assert_eq!(*rig.worker.stt.calls.lock().unwrap(), 0);
    assert!(rig.fake.calls().is_empty());
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert_eq!(*rig.pill_phases.lock().unwrap(), vec![PillPhase::Listening, PillPhase::Error]);
    assert_eq!(rig.pill_messages.lock().unwrap().last().and_then(|m| m.as_deref()), Some("No speech detected"));
  }

  #[test]
  fn pin_target_window_reactivates_record_start_pid_when_user_switches_apps() {
    let rig = rig(Routed::Dictate("pinned text".into()), 5_000);
    rig.fake.can_reactivate.store(true, Ordering::SeqCst);
    rig.fake.front_pid.store(100, Ordering::SeqCst);
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    let fake = rig.fake.clone();
    let switcher = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(25));
      fake.front_pid.store(200, Ordering::SeqCst);
      fake.clock.fetch_add(600, Ordering::SeqCst);
      tx.send(HotkeyEvent::Released).unwrap();
    });
    rig.worker.run(rx);
    switcher.join().unwrap();

    assert_eq!(rig.fake.calls(), vec!["activate_pid 100", "paste pinned text"]);
    assert_eq!(rig.last_paste.lock().unwrap().as_ref().map(|p| p.pid), Some(100));
  }

  #[test]
  fn hold_plus_lock_hands_free_ignores_release_and_stops_on_next_press() {
    let rig = rig(Routed::Dictate("locked hands free".into()), 5_000);
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    tx.send(HotkeyEvent::LockHandsFree).unwrap();
    tx.send(HotkeyEvent::Released).unwrap();
    tx.send(HotkeyEvent::Pressed).unwrap();
    drop(tx);
    rig.worker.run(rx);

    assert_eq!(rig.fake.calls(), vec!["paste locked hands free"]);
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert!(rig.pill_messages.lock().unwrap().iter().any(|m| m.as_deref() == Some("Hands-free")));
  }

  #[test]
  fn cancel_event_aborts_recording_cleanly_and_hides_pill() {
    let rig = rig(Routed::Dictate("should not paste".into()), 5_000);
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    tx.send(HotkeyEvent::Cancel).unwrap();
    drop(tx);
    rig.worker.run(rx);

    assert_eq!(*rig.worker.stt.calls.lock().unwrap(), 0);
    assert!(rig.fake.calls().is_empty());
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert_eq!(*rig.pill_phases.lock().unwrap(), vec![PillPhase::Listening, PillPhase::Hidden]);
    assert!(rig.log.lock().unwrap().contains(&"cancel".to_owned()));
    assert!(rig.log.lock().unwrap().contains(&"Cancel".to_owned()));
  }

  #[test]
  fn failed_audio_cache_respects_ttl_and_retry_last_replays_and_clears() {
    let cache = FailedAudioCache::default();
    let samples = speech();
    cache.store_i16(&samples, 100, 1_000);
    assert!(cache.has_valid(1_000 + RETRY_AUDIO_TTL_MS));
    assert!(!cache.has_valid(1_000 + RETRY_AUDIO_TTL_MS + 1));
    assert!(cache.take_if_valid(1_000 + RETRY_AUDIO_TTL_MS + 1).is_none());

    let rig = rig(Routed::Dictate("retried text".into()), 5_000);
    *rig.worker.stt.fail_next.lock().unwrap() = Some("temporary stt error".into());
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::Pressed).unwrap();
    let fake = rig.fake.clone();
    let driver = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(25));
      fake.clock.fetch_add(600, Ordering::SeqCst);
      tx.send(HotkeyEvent::Released).unwrap();
      std::thread::sleep(Duration::from_millis(30));
      tx.send(HotkeyEvent::RetryLast).unwrap();
    });
    rig.worker.run(rx);
    driver.join().unwrap();

    assert_eq!(rig.fake.calls(), vec!["paste retried text"]);
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert!(!rig.failed_audio.has_valid(rig.fake.now()));
  }

  #[test]
  fn follow_keyboard_layout_lang_passes_hint_only_when_enabled() {
    let fake = Fake::new(Routed::Dictate("привет".into()));
    *fake.layout_lang.lock().unwrap() = Some("ru".into());

    let off = settings(false);
    let mock_off = stt("привет");
    run(&fake, &off, speech(), &mock_off, &mut RateLimiter::default()).unwrap();
    assert_eq!(*mock_off.last_lang.lock().unwrap(), None);

    let on = SystemVoiceSettings { follow_keyboard_layout_lang: true, ..settings(false) };
    let mock_on = stt("привет");
    run(&fake, &on, speech(), &mock_on, &mut RateLimiter::default()).unwrap();
    assert_eq!(mock_on.last_lang.lock().unwrap().as_deref(), Some("ru"));
  }

  #[test]
  fn action_hotkey_dispatches_transcript_and_shows_pill_message() {
    let rig = rig(Routed::Dictate("ignored".into()), 5_000);
    {
      let mut s = rig.settings.lock().unwrap();
      s.enabled = false;
      s.action_enabled = true;
      s.action_default_page = "Inbox Notes".into();
    }
    *rig.fake.action_reply.lock().unwrap() = Ok(ActionOutcome {
      ok: true,
      message: "Task created: Buy milk".into(),
    });
    let (tx, rx) = channel();
    tx.send(HotkeyEvent::ActionPressed).unwrap();
    let fake = rig.fake.clone();
    let releaser = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(50));
      fake.clock.fetch_add(600, Ordering::SeqCst);
      tx.send(HotkeyEvent::ActionReleased).unwrap();
    });
    rig.worker.run(rx);
    releaser.join().unwrap();

    let dispatched = rig.fake.dispatched_actions.lock().unwrap();
    assert_eq!(dispatched.len(), 1);
    assert_eq!(dispatched[0].transcript, "hi");
    assert_eq!(dispatched[0].default_page, "Inbox Notes");
    assert!(dispatched[0].id.starts_with("action-"));
    assert_eq!(*rig.pill_phases.lock().unwrap(), vec![PillPhase::Listening, PillPhase::Transcribing, PillPhase::Done]);
    assert_eq!(rig.pill_messages.lock().unwrap().last().cloned().flatten().as_deref(), Some("Task created: Buy milk"));
    assert_eq!(rig.shared.state(), VoiceState::Idle);
    assert_eq!(rig.shared.with(|m| m.last_command().map(str::to_owned)).as_deref(), Some("Task created: Buy milk"));
  }

  #[test]
  fn action_hotkey_ignored_when_disabled_and_reports_errors() {
    let rig = rig(Routed::Dictate("ignored".into()), 5_000);
    rig.settings.lock().unwrap().action_enabled = false;
    drive(&rig, &[HotkeyEvent::ActionPressed, HotkeyEvent::ActionReleased]);
    assert!(rig.fake.dispatched_actions.lock().unwrap().is_empty());

    {
      let mut s = rig.settings.lock().unwrap();
      s.action_enabled = true;
      s.trigger_mode = TriggerMode::Toggle;
    }
    *rig.fake.action_reply.lock().unwrap() = Ok(ActionOutcome {
      ok: false,
      message: "Page not found".into(),
    });
    drive(&rig, &[HotkeyEvent::ActionPressed, HotkeyEvent::ActionReleased, HotkeyEvent::ActionPressed]);
    assert_eq!(rig.shared.state(), VoiceState::Error);
    assert_eq!(rig.shared.with(|m| m.last_error().map(str::to_owned)).as_deref(), Some("Page not found"));
    assert_eq!(rig.pill_phases.lock().unwrap().last().copied(), Some(PillPhase::Error));
  }
}
