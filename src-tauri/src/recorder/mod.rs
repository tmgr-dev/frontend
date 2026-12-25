pub mod call_detect;
pub mod capture;
pub mod export;
pub mod job;
pub mod playback;
pub mod process;
pub mod session;
pub mod store;
pub mod wav;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::manager::stt::cloud;
use crate::manager::stt::engine::{Engine, LangMode};
use crate::manager::stt::pack::{self, ModelId};
use session::{Session, Starter};
use store::{Note, RecordingMeta, Segment, Speaker, Status};

const SELFTEST_MS: u64 = 3_000;
pub const LIVE_CAPTION_EVENT: &str = "recorder://live-caption";
const MAX_LIVE_CAPTIONS: usize = 400;
const LIVE_STT_THREADS: i32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCaption {
  pub id: u64,
  pub recording_id: String,
  pub start_ms: u64,
  pub end_ms: u64,
  pub speaker: Speaker,
  pub text: String,
}

struct LiveWorker {
  cancel: Arc<AtomicBool>,
  handle: Option<std::thread::JoinHandle<()>>,
}

impl LiveWorker {
  fn stop(&mut self) {
    self.cancel.store(true, Ordering::SeqCst);
    if let Some(handle) = self.handle.take() {
      let _ = handle.join();
    }
  }
}

pub fn pick_live_model(local_model: &str, installed: impl Fn(ModelId) -> bool) -> Option<ModelId> {
  if let Ok(selected) = ModelId::parse(Some(local_model)) {
    if installed(selected) {
      return Some(selected);
    }
  }
  [
    ModelId::GigaAm,
    ModelId::Base,
    ModelId::Small,
    ModelId::Tiny,
    ModelId::Turbo,
    ModelId::Medium,
  ]
  .into_iter()
  .find(|&candidate| installed(candidate))
}

fn spawn_live_worker<R: Runtime>(
  app: AppHandle<R>,
  recording_id: String,
  rx: capture::tap::TapRx,
  enabled: Arc<AtomicBool>,
  captions: Arc<Mutex<Vec<LiveCaption>>>,
) -> Option<LiveWorker> {
  if !crate::manager::stt::engine::SUPPORTED {
    return None;
  }
  let cancel = Arc::new(AtomicBool::new(false));
  let worker_cancel = cancel.clone();
  let handle = std::thread::Builder::new()
    .name("recorder-live-stt".into())
    .spawn(move || {
      let Ok(dir) = app_dir(&app) else { return };
      let settings = cloud::load_settings(&app).unwrap_or_default();
      let Some(model) = pick_live_model(&settings.local_model, |m| {
        pack::is_installed(&pack::pack_dir(&dir, m), pack::spec(m).files)
      }) else {
        return;
      };
      let lang = LangMode::parse(Some(&settings.language)).unwrap_or(LangMode::Auto);
      let engine = match Engine::load_with_threads(&pack::pack_dir(&dir, model), model, lang, LIVE_STT_THREADS) {
        Ok(e) => e,
        Err(e) => {
          log::warn!("[recorder-live] failed to load live STT model: {e}");
          return;
        }
      };

      let mut mic_acc = capture::tap::ChunkAccumulator::new(capture::Channel::Mic);
      let mut sys_acc = capture::tap::ChunkAccumulator::new(capture::Channel::System);
      let mut next_id: u64 = 1;

      let mut decode_chunk = |chunk: capture::tap::PreviewChunk| {
        if worker_cancel.load(Ordering::SeqCst) || !enabled.load(Ordering::Relaxed) {
          return;
        }
        let Ok(text) = engine.transcribe(wav::SAMPLE_RATE as i32, &chunk.samples) else {
          return;
        };
        if worker_cancel.load(Ordering::SeqCst) || !enabled.load(Ordering::Relaxed) {
          return;
        }
        let text = text.trim().to_owned();
        if text.is_empty() || job::is_hallucination(&text) {
          return;
        }
        let caption = LiveCaption {
          id: next_id,
          recording_id: recording_id.clone(),
          start_ms: chunk.start_ms,
          end_ms: chunk.end_ms,
          speaker: match chunk.channel {
            capture::Channel::Mic => Speaker::You,
            capture::Channel::System => Speaker::Others,
          },
          text,
        };
        next_id += 1;
        if let Err(e) = store::append_event(
          &store::root(&dir),
          &recording_id,
          &store::MeetingEvent::LiveCaption {
            ts_ms: chrono::Local::now().timestamp_millis(),
            t_ms: caption.start_ms,
            end_ms: caption.end_ms,
            speaker: caption.speaker,
            text: caption.text.clone(),
          },
        ) {
          log::warn!("[recorder-live] cannot log live_caption event: {e}");
        }
        {
          let mut buf = lock(&captions);
          buf.push(caption.clone());
          if buf.len() > MAX_LIVE_CAPTIONS {
            let drain = buf.len() - MAX_LIVE_CAPTIONS;
            buf.drain(..drain);
          }
        }
        let _ = app.emit_to(crate::recorder_overlay::LABEL, LIVE_CAPTION_EVENT, caption);
      };

      let mut idle_ticks: u8 = 0;
      loop {
        if worker_cancel.load(Ordering::SeqCst) {
          break;
        }
        match rx.recv_timeout(Duration::from_millis(250)) {
          Ok(raw) => {
            idle_ticks = 0;
            if !enabled.load(Ordering::Relaxed) {
              mic_acc.reset();
              sys_acc.reset();
              continue;
            }
            let ready = match raw.channel {
              capture::Channel::Mic => mic_acc.push(raw.t_ns, &raw.samples),
              capture::Channel::System => sys_acc.push(raw.t_ns, &raw.samples),
            };
            if let Some(chunk) = ready {
              decode_chunk(chunk);
            }
          }
          Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            idle_ticks = idle_ticks.saturating_add(1);
            if idle_ticks >= 3 && enabled.load(Ordering::Relaxed) {
              if let Some(chunk) = mic_acc.flush() {
                decode_chunk(chunk);
              }
              if let Some(chunk) = sys_acc.flush() {
                decode_chunk(chunk);
              }
              idle_ticks = 0;
            }
          }
          Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
      }
    })
    .ok()?;
  Some(LiveWorker {
    cancel,
    handle: Some(handle),
  })
}

struct Job {
  id: String,
  cancel: Arc<AtomicBool>,
}

pub struct RecorderState {
  session: Mutex<Option<Session>>,
  stopping: Mutex<Option<String>>,
  job: Mutex<Option<Job>>,
  process: Mutex<Option<process::ProcessJob>>,
  selftest: AtomicBool,
  last_track_error: Mutex<Option<String>>,
  live_enabled: Arc<AtomicBool>,
  live_captions: Arc<Mutex<Vec<LiveCaption>>>,
  live_worker: Mutex<Option<LiveWorker>>,
  starter: Box<Starter>,
}

impl Default for RecorderState {
  fn default() -> Self {
    Self::with_starter(Box::new(capture::start))
  }
}

struct StopMarker<'a>(&'a Mutex<Option<String>>);

impl Drop for StopMarker<'_> {
  fn drop(&mut self) {
    *lock(self.0) = None;
  }
}

struct JobGuard<'a> {
  state: &'a RecorderState,
  root: PathBuf,
  id: String,
}

impl Drop for JobGuard<'_> {
  fn drop(&mut self) {
    job::mark_crashed(&self.root, &self.id);
    *lock(&self.state.job) = None;
  }
}

impl RecorderState {
  fn with_starter(starter: Box<Starter>) -> Self {
    Self {
      session: Mutex::new(None),
      stopping: Mutex::new(None),
      job: Mutex::new(None),
      process: Mutex::new(None),
      selftest: AtomicBool::new(false),
      last_track_error: Mutex::new(None),
      live_enabled: Arc::new(AtomicBool::new(true)),
      live_captions: Arc::new(Mutex::new(Vec::new())),
      live_worker: Mutex::new(None),
      starter,
    }
  }

  fn check_idle(&self, session: &Option<Session>) -> Result<(), String> {
    if self.selftest.load(Ordering::SeqCst) {
      return Err("the audio self-test is running".to_owned());
    }
    if session.is_some() || lock(&self.stopping).is_some() {
      return Err("a recording is already in progress".to_owned());
    }
    if lock(&self.job).is_some() {
      return Err("a transcription is running".to_owned());
    }
    Ok(())
  }

  fn claim_selftest(&self) -> Result<(), String> {
    let session = lock(&self.session);
    if session.is_some() || lock(&self.stopping).is_some() || lock(&self.job).is_some() {
      return Err("a recording or transcription is in progress".to_owned());
    }
    if self.selftest.swap(true, Ordering::SeqCst) {
      return Err("the audio self-test is already running".to_owned());
    }
    Ok(())
  }

  fn take_for_stop(&self) -> Result<Session, String> {
    let mut slot = lock(&self.session);
    let session = slot.take().ok_or("no recording in progress")?;
    *lock(&self.stopping) = Some(session.id().to_owned());
    Ok(session)
  }

  fn in_use(&self, id: &str) -> bool {
    let session = lock(&self.session);
    session.as_ref().is_some_and(|s| s.id() == id)
      || lock(&self.stopping).as_deref() == Some(id)
      || lock(&self.job).as_ref().is_some_and(|j| j.id == id)
      || lock(&self.process).as_ref().is_some_and(|j| j.id == id)
  }

  fn stop_session(&self, extra_error: Option<&str>) -> Result<RecordingMeta, String> {
    let session = self.take_for_stop()?;
    let root = session.root().to_owned();
    let _marker = StopMarker(&self.stopping);
    if let Some(mut worker) = lock(&self.live_worker).take() {
      worker.stop();
    }
    let result = session.stop_with(extra_error);
    if let Ok(ref meta) = result {
      if meta.has_audio && meta.duration_ms > 0 {
        playback::spawn_mp3_generation(root, meta.id.clone());
      }
    }
    result
  }

  fn auto_stop_if_low(&self, free: u64) {
    let low = lock(&self.session)
      .as_ref()
      .is_some_and(|_| free < session::STOP_FREE_BYTES);
    if !low {
      return;
    }
    *lock(&self.last_track_error) = Some(session::DISK_FULL.to_owned());
    if let Err(e) = self.stop_session(Some(session::DISK_FULL)) {
      log::warn!("[recorder] auto-stop failed: {e}");
    }
  }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
  m.lock().unwrap_or_else(|e| e.into_inner())
}

fn app_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
  app.path().app_data_dir().map_err(|e| e.to_string())
}

fn root<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
  Ok(store::root(&app_dir(app)?))
}

pub fn recover(app_dir: &std::path::Path) {
  store::recover(app_dir);
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableSttModel {
  pub code: String,
  pub label: String,
  pub kind: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecorderStatus {
  supported: bool,
  system_audio_supported: bool,
  state: &'static str,
  recording_id: Option<String>,
  elapsed_ms: u64,
  mic_level: f32,
  system_level: f32,
  system_silent: bool,
  muted: bool,
  consent_given: bool,
  track_error: Option<String>,
  free_bytes: u64,
  model_installed: bool,
  model: Option<String>,
  available_models: Vec<AvailableSttModel>,
  live_captions_enabled: bool,
  call_detect_supported: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingDetail {
  meta: RecordingMeta,
  segments: Vec<Segment>,
  notes: Vec<Note>,
  insights: Option<process::Insights>,
  insights_stale: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelftestResult {
  mic_peak: f32,
  system_peak: f32,
  system_supported: bool,
}

fn available_models(dir: &std::path::Path, settings: &cloud::SttSettings) -> Vec<AvailableSttModel> {
  use crate::manager::stt::{engine, pack};
  if !engine::SUPPORTED {
    return Vec::new();
  }
  let mut models = Vec::new();
  for m in job::FALLBACK_ORDER {
    if pack::is_installed(&pack::pack_dir(dir, m), pack::spec(m).files) {
      models.push(AvailableSttModel {
        code: m.code().to_owned(),
        label: m.label().to_owned(),
        kind: "local",
      });
    }
  }
  if job::is_external_configured(settings) {
    let label = if settings.cloud.model.trim().is_empty() {
      "External STT".to_owned()
    } else {
      format!("External STT ({})", settings.cloud.model.trim())
    };
    models.push(AvailableSttModel {
      code: job::EXTERNAL_MODEL_CODE.to_owned(),
      label,
      kind: "external",
    });
  }
  models
}

fn status_of<R: Runtime>(app: &AppHandle<R>) -> Result<RecorderStatus, String> {
  let state = app.state::<RecorderState>();
  let dir = app_dir(app)?;
  let settings = cloud::load_settings(app).unwrap_or_default();
  let models = available_models(&dir, &settings);
  let model = job::resolve_default_model(&dir, &settings);
  let free_bytes = {
    let _ = std::fs::create_dir_all(&dir);
    session::free_bytes(&dir)
  };
  state.auto_stop_if_low(free_bytes);
  let mut out = RecorderStatus {
    supported: crate::manager::stt::engine::SUPPORTED,
    system_audio_supported: capture::system_audio_supported(),
    state: "idle",
    recording_id: None,
    elapsed_ms: 0,
    mic_level: 0.0,
    system_level: 0.0,
    system_silent: false,
    muted: false,
    consent_given: crate::recorder_overlay::consent_given(),
    track_error: None,
    free_bytes,
    model_installed: model.is_some(),
    model,
    available_models: models,
    live_captions_enabled: state.live_enabled.load(Ordering::Relaxed),
    call_detect_supported: cfg!(target_os = "macos"),
  };
  if let Some(s) = lock(&state.session).as_ref() {
    let levels = s.levels();
    out.state = "recording";
    out.recording_id = Some(s.id().to_owned());
    out.elapsed_ms = s.elapsed_ms();
    out.muted = s.muted();
    out.mic_level = if out.muted { 0.0 } else { levels.mic };
    out.system_level = levels.system;
    out.system_silent = s.system_silent();
    out.track_error = s.track_error();
  } else if let Some(id) = lock(&state.stopping).as_ref() {
    out.state = "recording";
    out.recording_id = Some(id.clone());
    out.track_error = lock(&state.last_track_error).clone();
  } else if let Some(j) = lock(&state.job).as_ref() {
    out.state = "transcribing";
    out.recording_id = Some(j.id.clone());
  }
  if out.state == "idle" {
    out.track_error = lock(&state.last_track_error).clone();
  }
  Ok(out)
}

pub(crate) struct Live {
  pub id: String,
  pub muted: bool,
  pub elapsed_ms: u64,
}

pub(crate) fn live<R: Runtime>(app: &AppHandle<R>) -> Option<Live> {
  let state = app.try_state::<RecorderState>()?;
  let session = lock(&state.session);
  session.as_ref().map(|s| Live {
    id: s.id().to_owned(),
    muted: s.muted(),
    elapsed_ms: s.elapsed_ms(),
  })
}

pub(crate) fn model_installed<R: Runtime>(app: &AppHandle<R>) -> bool {
  status_of(app).map(|s| s.model_installed).unwrap_or(false)
}

#[tauri::command]
pub async fn recorder_status<R: Runtime>(app: AppHandle<R>) -> Result<RecorderStatus, String> {
  tauri::async_runtime::spawn_blocking(move || status_of(&app))
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_start<R: Runtime>(app: AppHandle<R>, title: Option<String>) -> Result<RecordingMeta, String> {
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<RecorderState>();
    let mut session = lock(&state.session);
    state.check_idle(&session)?;
    let dir = app_dir(&app)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (tap_tx, tap_rx) = capture::tap::channel(state.live_enabled.clone());
    let started = Session::start_with_tap(
      &store::root(&dir),
      title,
      state.starter.as_ref(),
      session::free_bytes(&dir),
      Some(tap_tx),
    )?;
    let recording_id = started.id().to_owned();
    let meta = store::read_meta(&store::root(&dir), &recording_id)?;
    *lock(&state.last_track_error) = None;
    lock(&state.live_captions).clear();
    if let Some(mut prev) = lock(&state.live_worker).take() {
      prev.stop();
    }
    let worker = spawn_live_worker(
      app.clone(),
      recording_id,
      tap_rx,
      state.live_enabled.clone(),
      state.live_captions.clone(),
    );
    *lock(&state.live_worker) = worker;
    *session = Some(started);
    drop(session);
    crate::recorder_overlay::show(&app);
    Ok(meta)
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_stop<R: Runtime>(app: AppHandle<R>) -> Result<RecordingMeta, String> {
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<RecorderState>();
    state.stop_session(None)
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_list<R: Runtime>(app: AppHandle<R>) -> Result<Vec<RecordingMeta>, String> {
  let root = root(&app)?;
  tauri::async_runtime::spawn_blocking(move || store::list(&root))
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn recorder_get<R: Runtime>(app: AppHandle<R>, id: String) -> Result<RecordingDetail, String> {
  let root = root(&app)?;
  tauri::async_runtime::spawn_blocking(move || {
    store::get(&root, &id).map(|(meta, mut segments)| {
      if segments.is_empty() {
        segments = store::live_caption_segments(&root, &id);
      }
      let notes = store::read_notes(&root, &id);
      let insights = store::read_insights(&root, &id);
      let insights_stale = insights
        .as_ref()
        .is_some_and(|i| i.input_hash != process::input_hash(&segments, &process::load_notes(&root, &id)));
      RecordingDetail {
        meta,
        segments,
        notes,
        insights,
        insights_stale,
      }
    })
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_transcribe<R: Runtime>(
  app: AppHandle<R>,
  id: String,
  resume: Option<bool>,
  model: Option<String>,
) -> Result<(), String> {
  let root = root(&app)?;
  let state = app.state::<RecorderState>();
  if !store::valid_id(&id) {
    return Err("invalid recording id".to_owned());
  }
  let cancel = Arc::new(AtomicBool::new(false));
  let resume_flag = resume.unwrap_or(false);
  {
    let session = lock(&state.session);
    let mut job = lock(&state.job);
    if session.is_some() || lock(&state.stopping).is_some() {
      return Err("a recording is in progress".to_owned());
    }
    if job.is_some() {
      return Err("a transcription is already running".to_owned());
    }
    if lock(&state.process).as_ref().is_some_and(|p| p.id == id) {
      return Err("this recording is being processed".to_owned());
    }
    let mut meta = store::read_meta(&root, &id)?;
    if meta.status == Status::Recording || !meta.has_audio {
      return Err("this recording has no audio to transcribe".to_owned());
    }
    meta.status = Status::Transcribing;
    meta.error = None;
    meta.resumable = false;
    store::write_meta(&root, &meta)?;
    *job = Some(Job {
      id: id.clone(),
      cancel: cancel.clone(),
    });
  }
  std::thread::spawn(move || {
    let state = app.state::<RecorderState>();
    let _guard = JobGuard {
      state: &state,
      root,
      id: id.clone(),
    };
    job::run(&app, &id, &cancel, resume_flag, model.as_deref());
  });
  Ok(())
}

#[tauri::command]
pub async fn recorder_set_muted<R: Runtime>(app: AppHandle<R>, muted: bool) -> Result<(), String> {
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<RecorderState>();
    let mut session = lock(&state.session);
    session.as_mut().ok_or("no recording in progress")?.set_muted(muted);
    Ok(())
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_note_add<R: Runtime>(
  app: AppHandle<R>,
  text: String,
  tag: Option<String>,
) -> Result<Note, String> {
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<RecorderState>();
    let session = lock(&state.session);
    session
      .as_ref()
      .ok_or("no recording in progress")?
      .add_note(&text, tag.as_deref())
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_notes_list<R: Runtime>(app: AppHandle<R>) -> Result<Vec<Note>, String> {
  let root = root(&app)?;
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<RecorderState>();
    let id = lock(&state.session)
      .as_ref()
      .map(|s| s.id().to_owned())
      .or_else(|| lock(&state.stopping).clone());
    match id {
      Some(id) => Ok(store::read_notes(&root, &id)),
      None => Ok(Vec::new()),
    }
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn recorder_live_captions<R: Runtime>(app: AppHandle<R>) -> Vec<LiveCaption> {
  let state = app.state::<RecorderState>();
  let out = lock(&state.live_captions).clone();
  out
}

#[tauri::command]
pub fn recorder_set_live_captions<R: Runtime>(app: AppHandle<R>, enabled: bool) -> bool {
  let state = app.state::<RecorderState>();
  state.live_enabled.store(enabled, Ordering::Relaxed);
  enabled
}

#[tauri::command]
pub async fn recorder_export<R: Runtime>(
  app: AppHandle<R>,
  id: String,
  kind: String,
) -> Result<Option<String>, String> {
  use tauri_plugin_dialog::DialogExt;
  if kind != "md" && kind != "txt" {
    return Err("unknown export kind".to_owned());
  }
  let root = root(&app)?;
  let (name, content) = {
    let kind = kind.clone();
    tauri::async_runtime::spawn_blocking(move || {
      let (meta, segments) = store::get(&root, &id)?;
      let content = if kind == "md" {
        export::to_markdown(&meta, &segments, &store::read_notes(&root, &id))
      } else {
        export::to_txt(&segments)
      };
      Ok::<_, String>((export::file_name(&meta.title, &kind), content))
    })
    .await
    .map_err(|e| e.to_string())??
  };
  let label = if kind == "md" { "Markdown" } else { "Text" };
  let picked = tauri::async_runtime::spawn_blocking(move || {
    app
      .dialog()
      .file()
      .set_title("Export transcript")
      .set_file_name(name)
      .add_filter(label, &[kind.as_str()])
      .blocking_save_file()
  })
  .await
  .map_err(|e| e.to_string())?;
  let Some(picked) = picked else {
    return Ok(None);
  };
  let target = picked.into_path().map_err(|e| e.to_string())?;
  let shown = target.to_string_lossy().into_owned();
  tauri::async_runtime::spawn_blocking(move || crate::skill_library::atomic_write(&target, content.as_bytes()))
    .await
    .map_err(|e| e.to_string())??;
  Ok(Some(shown))
}

#[tauri::command]
pub fn recorder_cancel<R: Runtime>(app: AppHandle<R>) {
  if let Some(j) = lock(&app.state::<RecorderState>().job).as_ref() {
    j.cancel.store(true, Ordering::SeqCst);
  }
}

#[tauri::command]
pub async fn recorder_delete<R: Runtime>(app: AppHandle<R>, id: String, audio_only: bool) -> Result<(), String> {
  let root = root(&app)?;
  let state = app.state::<RecorderState>();
  if state.in_use(&id) {
    return Err("this recording is in use".to_owned());
  }
  tauri::async_runtime::spawn_blocking(move || store::delete(&root, &id, audio_only))
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_selftest<R: Runtime>(app: AppHandle<R>) -> Result<SelftestResult, String> {
  tauri::async_runtime::spawn_blocking(move || {
    use std::sync::atomic::AtomicU32;
    let state = app.state::<RecorderState>();
    state.claim_selftest()?;
    let peaks = Arc::new([AtomicU32::new(0), AtomicU32::new(0)]);
    let sink_peaks = peaks.clone();
    let sink: capture::ChunkSink = Arc::new(move |channel, _t_ns, samples| {
      let slot = &sink_peaks[usize::from(channel == capture::Channel::System)];
      let peak = session::peak_of(samples);
      slot.fetch_max(peak.to_bits(), Ordering::Relaxed);
    });
    let result = (state.starter)(sink).map(|c| {
      std::thread::sleep(std::time::Duration::from_millis(SELFTEST_MS));
      c.stop();
    });
    state.selftest.store(false, Ordering::SeqCst);
    result.map_err(|e| e.to_string())?;
    let peak = |i: usize| f32::from_bits(peaks[i].load(Ordering::Relaxed)).min(1.0);
    Ok(SelftestResult {
      mic_peak: peak(0),
      system_peak: peak(1),
      system_supported: capture::system_audio_supported(),
    })
  })
  .await
  .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
  use super::*;
  use capture::{CaptureError, CaptureSession, ChunkSink, Levels};

  struct Fake;
  impl CaptureSession for Fake {
    fn levels(&self) -> Levels {
      Levels::default()
    }
    fn system_active(&self) -> bool {
      true
    }
    fn stop(self: Box<Self>) {}
  }

  fn state() -> RecorderState {
    RecorderState::with_starter(Box::new(
      |_sink: ChunkSink| -> Result<Box<dyn CaptureSession>, CaptureError> { Ok(Box::new(Fake)) },
    ))
  }

  const GB: u64 = 10_000_000_000;
  const ID: &str = "aaaaaaaa-0000-4000-8000-000000000001";

  fn begin(state: &RecorderState, root: &std::path::Path) -> String {
    let mut slot = lock(&state.session);
    let s = Session::start(root, None, state.starter.as_ref(), GB).unwrap();
    let id = s.id().to_owned();
    *slot = Some(s);
    id
  }

  fn meta(status: Status) -> RecordingMeta {
    RecordingMeta {
      id: ID.into(),
      title: "t".into(),
      started_at: 0,
      ended_at: None,
      duration_ms: 0,
      status,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
      resumable: false,
      muted_ranges: Vec::new(),
    }
  }

  #[test]
  fn a_panicking_job_frees_the_slot_and_marks_the_recording_failed() {
    let tmp = tempfile::tempdir().unwrap();
    store::write_meta(tmp.path(), &meta(Status::Transcribing)).unwrap();
    let st = state();
    *lock(&st.job) = Some(Job {
      id: ID.into(),
      cancel: Arc::new(AtomicBool::new(false)),
    });
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      let _guard = JobGuard {
        state: &st,
        root: tmp.path().to_owned(),
        id: ID.into(),
      };
      panic!("engine exploded");
    }));
    assert!(result.is_err());
    assert!(lock(&st.job).is_none());
    let m = store::read_meta(tmp.path(), ID).unwrap();
    assert_eq!(m.status, Status::Failed);
    assert!(m.error.is_some());
  }

  #[test]
  fn a_finished_job_leaves_its_final_status_alone() {
    let tmp = tempfile::tempdir().unwrap();
    store::write_meta(tmp.path(), &meta(Status::Done)).unwrap();
    let st = state();
    *lock(&st.job) = Some(Job {
      id: ID.into(),
      cancel: Arc::new(AtomicBool::new(false)),
    });
    drop(JobGuard {
      state: &st,
      root: tmp.path().to_owned(),
      id: ID.into(),
    });
    assert!(lock(&st.job).is_none());
    assert_eq!(store::read_meta(tmp.path(), ID).unwrap().status, Status::Done);
  }

  #[test]
  fn while_stopping_everything_else_is_refused_and_the_id_is_in_use() {
    let tmp = tempfile::tempdir().unwrap();
    let st = state();
    let id = begin(&st, tmp.path());
    let session = st.take_for_stop().unwrap();
    assert!(st.in_use(&id));
    assert!(st.check_idle(&lock(&st.session)).is_err());
    assert!(st.claim_selftest().is_err());
    assert!(st.take_for_stop().is_err());
    let marker = StopMarker(&st.stopping);
    session.stop_with(None).unwrap();
    drop(marker);
    assert!(!st.in_use(&id));
    assert!(st.check_idle(&lock(&st.session)).is_ok());
  }

  #[test]
  fn only_one_selftest_runs_and_it_blocks_start() {
    let st = state();
    st.claim_selftest().unwrap();
    assert!(st.claim_selftest().is_err());
    assert!(st.check_idle(&lock(&st.session)).is_err());
    st.selftest.store(false, Ordering::SeqCst);
    assert!(st.check_idle(&lock(&st.session)).is_ok());
  }

  #[test]
  fn selftest_is_refused_during_a_recording() {
    let tmp = tempfile::tempdir().unwrap();
    let st = state();
    begin(&st, tmp.path());
    assert!(st.claim_selftest().is_err());
    assert!(!st.selftest.load(Ordering::SeqCst));
  }

  #[test]
  fn low_disk_stops_the_recording_and_records_the_reason() {
    let tmp = tempfile::tempdir().unwrap();
    let st = state();
    let id = begin(&st, tmp.path());
    st.auto_stop_if_low(session::STOP_FREE_BYTES);
    assert!(lock(&st.session).is_some());
    st.auto_stop_if_low(session::STOP_FREE_BYTES - 1);
    assert!(lock(&st.session).is_none());
    assert!(lock(&st.stopping).is_none());
    assert_eq!(lock(&st.last_track_error).as_deref(), Some("Disk is full"));
    let m = store::read_meta(tmp.path(), &id).unwrap();
    assert_eq!((m.status, m.error.as_deref()), (Status::Recorded, Some("Disk is full")));
  }

  #[test]
  fn available_and_default_models_include_external_when_configured() {
    let tmp = tempfile::tempdir().unwrap();
    let mut settings = cloud::SttSettings::default();
    assert!(available_models(tmp.path(), &settings).is_empty());
    assert_eq!(job::resolve_default_model(tmp.path(), &settings), None);

    settings.cloud.base_url = "http://localhost:8000".into();
    settings.cloud.model = "whisper-large".into();
    let models = available_models(tmp.path(), &settings);
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].code, "external");
    assert_eq!(models[0].kind, "external");
    assert!(models[0].label.contains("whisper-large"));
    assert_eq!(
      job::resolve_default_model(tmp.path(), &settings).as_deref(),
      Some("external")
    );

    settings.engine = "cloud".into();
    assert_eq!(
      job::resolve_default_model(tmp.path(), &settings).as_deref(),
      Some("external")
    );
  }

  #[test]
  fn pick_live_model_prefers_selected_then_fast_installed_models() {
    assert_eq!(
      pick_live_model("gigaam", |m| m == ModelId::GigaAm || m == ModelId::Turbo),
      Some(ModelId::GigaAm)
    );
    assert_eq!(
      pick_live_model("turbo", |m| m == ModelId::GigaAm || m == ModelId::Base),
      Some(ModelId::GigaAm)
    );
    assert_eq!(pick_live_model("base", |m| m == ModelId::Turbo), Some(ModelId::Turbo));
    assert_eq!(pick_live_model("base", |_| false), None);
  }
}
