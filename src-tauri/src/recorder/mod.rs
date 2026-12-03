pub mod capture;
pub mod job;
pub mod session;
pub mod store;
pub mod wav;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use crate::manager::stt::cloud;
use session::{Session, Starter};
use store::{RecordingMeta, Segment, Status};

const SELFTEST_MS: u64 = 3_000;

struct Job {
  id: String,
  cancel: Arc<AtomicBool>,
}

pub struct RecorderState {
  session: Mutex<Option<Session>>,
  job: Mutex<Option<Job>>,
  selftest: AtomicBool,
  starter: Box<Starter>,
}

impl Default for RecorderState {
  fn default() -> Self {
    Self { session: Mutex::new(None), job: Mutex::new(None), selftest: AtomicBool::new(false), starter: Box::new(capture::start) }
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
pub struct RecorderStatus {
  supported: bool,
  system_audio_supported: bool,
  state: &'static str,
  recording_id: Option<String>,
  elapsed_ms: u64,
  mic_level: f32,
  system_level: f32,
  system_silent: bool,
  free_bytes: u64,
  model_installed: bool,
  model: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingDetail {
  meta: RecordingMeta,
  segments: Vec<Segment>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelftestResult {
  mic_peak: f32,
  system_peak: f32,
  system_supported: bool,
}

fn status_of<R: Runtime>(app: &AppHandle<R>) -> Result<RecorderStatus, String> {
  let state = app.state::<RecorderState>();
  let dir = app_dir(app)?;
  let local_model = cloud::load_settings(app).map(|s| s.local_model).unwrap_or_default();
  let model = job::installed_model(&dir, &local_model);
  let free_bytes = {
    let _ = std::fs::create_dir_all(&dir);
    session::free_bytes(&dir)
  };
  let mut out = RecorderStatus {
    supported: crate::manager::stt::engine::SUPPORTED,
    system_audio_supported: capture::system_audio_supported(),
    state: "idle",
    recording_id: None,
    elapsed_ms: 0,
    mic_level: 0.0,
    system_level: 0.0,
    system_silent: false,
    free_bytes,
    model_installed: model.is_some(),
    model: model.map(|m| m.code()),
  };
  if let Some(s) = lock(&state.session).as_ref() {
    let levels = s.levels();
    out.state = "recording";
    out.recording_id = Some(s.id().to_owned());
    out.elapsed_ms = s.elapsed_ms();
    out.mic_level = levels.mic;
    out.system_level = levels.system;
    out.system_silent = s.system_silent();
  } else if let Some(j) = lock(&state.job).as_ref() {
    out.state = "transcribing";
    out.recording_id = Some(j.id.clone());
  }
  Ok(out)
}

#[tauri::command]
pub async fn recorder_status<R: Runtime>(app: AppHandle<R>) -> Result<RecorderStatus, String> {
  tauri::async_runtime::spawn_blocking(move || status_of(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_start<R: Runtime>(app: AppHandle<R>, title: Option<String>) -> Result<RecordingMeta, String> {
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<RecorderState>();
    if state.selftest.load(Ordering::SeqCst) {
      return Err("the audio self-test is running".to_owned());
    }
    let mut session = lock(&state.session);
    if session.is_some() {
      return Err("a recording is already in progress".to_owned());
    }
    if lock(&state.job).is_some() {
      return Err("a transcription is running".to_owned());
    }
    let dir = app_dir(&app)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let started = Session::start(&store::root(&dir), title, state.starter.as_ref(), session::free_bytes(&dir))?;
    let meta = store::read_meta(&store::root(&dir), started.id())?;
    *session = Some(started);
    Ok(meta)
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_stop<R: Runtime>(app: AppHandle<R>) -> Result<RecordingMeta, String> {
  tauri::async_runtime::spawn_blocking(move || {
    let state = app.state::<RecorderState>();
    let session = lock(&state.session).take().ok_or("no recording in progress")?;
    session.stop()
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_list<R: Runtime>(app: AppHandle<R>) -> Result<Vec<RecordingMeta>, String> {
  let root = root(&app)?;
  tauri::async_runtime::spawn_blocking(move || store::list(&root)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn recorder_get<R: Runtime>(app: AppHandle<R>, id: String) -> Result<RecordingDetail, String> {
  let root = root(&app)?;
  tauri::async_runtime::spawn_blocking(move || store::get(&root, &id).map(|(meta, segments)| RecordingDetail { meta, segments }))
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_transcribe<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
  let root = root(&app)?;
  let state = app.state::<RecorderState>();
  if !store::valid_id(&id) {
    return Err("invalid recording id".to_owned());
  }
  let cancel = Arc::new(AtomicBool::new(false));
  {
    let session = lock(&state.session);
    let mut job = lock(&state.job);
    if session.is_some() {
      return Err("a recording is in progress".to_owned());
    }
    if job.is_some() {
      return Err("a transcription is already running".to_owned());
    }
    let mut meta = store::read_meta(&root, &id)?;
    if meta.status == Status::Recording || !meta.has_audio {
      return Err("this recording has no audio to transcribe".to_owned());
    }
    meta.status = Status::Transcribing;
    meta.error = None;
    store::write_meta(&root, &meta)?;
    *job = Some(Job { id: id.clone(), cancel: cancel.clone() });
  }
  std::thread::spawn(move || {
    job::run(&app, &id, &cancel);
    *lock(&app.state::<RecorderState>().job) = None;
  });
  Ok(())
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
  let busy = lock(&state.session).as_ref().is_some_and(|s| s.id() == id) || lock(&state.job).as_ref().is_some_and(|j| j.id == id);
  if busy {
    return Err("this recording is in use".to_owned());
  }
  tauri::async_runtime::spawn_blocking(move || store::delete(&root, &id, audio_only)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_selftest<R: Runtime>(app: AppHandle<R>) -> Result<SelftestResult, String> {
  tauri::async_runtime::spawn_blocking(move || {
    use std::sync::atomic::AtomicU32;
    let state = app.state::<RecorderState>();
    if lock(&state.session).is_some() || lock(&state.job).is_some() {
      return Err("a recording or transcription is in progress".to_owned());
    }
    if state.selftest.swap(true, Ordering::SeqCst) {
      return Err("the audio self-test is already running".to_owned());
    }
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
    Ok(SelftestResult { mic_peak: peak(0), system_peak: peak(1), system_supported: capture::system_audio_supported() })
  })
  .await
  .map_err(|e| e.to_string())?
}
