use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::store::{self, DoneUntil, MutedRange, Partial, PartialHeader, RecordingMeta, Segment, Speaker, Status};
use super::wav::{WavReader, SAMPLE_RATE};
use crate::manager::stt::cloud;
use crate::manager::stt::engine::{Engine, LangMode};
use crate::manager::stt::pack::{self, ModelId};

pub const PROGRESS_EVENT: &str = "recorder://progress";
const RATE: u64 = SAMPLE_RATE as u64;
const GIGAAM_MAX_WINDOW: u64 = 12 * RATE;
const WHISPER_MAX_WINDOW: u64 = 24 * RATE;
const CUT_TAIL: u64 = 6 * RATE;
const ENERGY_WINDOW: u64 = RATE / 10;
const MIN_SEGMENT: u64 = RATE * 7 / 10;
const MERGE_GAP: u64 = RATE * 3 / 2;
const SAVE_EVERY: usize = 20;
const SAVE_INTERVAL: Duration = Duration::from_secs(60);
const VAD_WINDOW: usize = 512;
const VAD_BLOCK: u64 = (VAD_WINDOW as u64) * 312;
const FALLBACK_MIN_ACTIVE_SECS: u64 = 5;
const FALLBACK_GAP_SECS: u64 = 30;
const ENERGY_SCAN_BLOCK: u64 = 10 * RATE;
const ENERGY_RMS_THRESHOLD_SQ: u64 = 164 * 164;

const BLOCKLIST: &[&str] = &[
  "thanks for watching",
  "thank you for watching",
  "thanks for listening",
  "please subscribe",
  "subtitles by",
  "subtitles made by",
  "amara org",
  "продолжение следует",
  "спасибо за просмотр",
  "редактор субтитров",
  "субтитры сделал",
  "подписывайтесь на канал",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
  Preparing,
  Transcribing,
  Done,
  Failed,
  Cancelled,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
  pub id: String,
  pub phase: Phase,
  pub done_ms: u64,
  pub total_ms: u64,
  pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
  Done,
  Cancelled,
}

pub type Ranges = Vec<(u64, u64)>;
pub type VadFn<'a> = dyn Fn(&mut WavReader, &AtomicBool) -> Result<Ranges, String> + 'a;
pub type DecodeFn<'a> = dyn Fn(&[f32]) -> Result<String, String> + 'a;

pub fn max_window_for_model(model: &str) -> u64 {
  if model.eq_ignore_ascii_case(ModelId::GigaAm.code()) {
    GIGAAM_MAX_WINDOW
  } else {
    WHISPER_MAX_WINDOW
  }
}

pub fn merge_windows(ranges: &[(u64, u64)], max_window: u64) -> Ranges {
  let mut sorted = ranges.to_vec();
  sorted.sort_unstable();
  let mut out: Ranges = Vec::new();
  for (s, e) in sorted {
    match out.last_mut() {
      Some(last) if e <= last.1 => {}
      Some(last) if s.saturating_sub(last.1) <= MERGE_GAP && e - last.0 <= max_window => last.1 = e,
      _ => out.push((s, e)),
    }
  }
  out
}

pub fn split_long(samples: &[i16], max_window: u64) -> Vec<(usize, usize)> {
  let max = (max_window as usize).max(ENERGY_WINDOW as usize);
  let tail = (CUT_TAIL as usize).min(max / 2).max(ENERGY_WINDOW as usize);
  let win = ENERGY_WINDOW as usize;
  let step = (win / 10).max(1);
  let mut out = Vec::new();
  let mut pos = 0usize;
  while samples.len() - pos > max {
    let from = pos + max - tail;
    let region = &samples[from..pos + max];
    let mut prefix = Vec::with_capacity(region.len() + 1);
    prefix.push(0u64);
    for &s in region {
      prefix.push(prefix[prefix.len() - 1] + (i64::from(s) * i64::from(s)) as u64);
    }
    let best = (0..=region.len() - win)
      .step_by(step)
      .min_by_key(|&w| prefix[w + win] - prefix[w])
      .unwrap_or(0);
    let cut = from + best + win / 2;
    out.push((pos, cut));
    pos = cut;
  }
  out.push((pos, samples.len()));
  out
}

fn normalize(text: &str) -> Vec<String> {
  text
    .to_lowercase()
    .split(|c: char| !c.is_alphanumeric())
    .filter(|w| !w.is_empty())
    .map(str::to_owned)
    .collect()
}

pub fn is_hallucination(text: &str) -> bool {
  let words = normalize(text);
  if words.is_empty() {
    return true;
  }
  let flat = words.join(" ");
  if BLOCKLIST.iter().any(|b| flat.contains(b)) {
    return true;
  }
  let mut i = 0;
  while i < words.len() {
    let mut run = 1;
    while i + run < words.len() && words[i + run] == words[i] {
      run += 1;
    }
    if run >= 6 || (run >= 4 && run * 100 >= words.len() * 70) {
      return true;
    }
    i += run;
  }
  for n in 2..=6 {
    if words.len() < n * 4 {
      break;
    }
    for i in 0..=words.len() - n * 4 {
      let unit = &words[i..i + n];
      if (1..4).all(|k| &words[i + k * n..i + (k + 1) * n] == unit) {
        return true;
      }
    }
  }
  false
}

pub fn merge_channels(mut a: Vec<Segment>, b: Vec<Segment>) -> Vec<Segment> {
  a.extend(b);
  a.sort_by_key(|s| (s.start_ms, s.end_ms));
  a
}

fn ms(samples: u64) -> u64 {
  samples * 1000 / RATE
}

struct Unit {
  speaker: Speaker,
  start: u64,
  end: u64,
}

pub struct Io<'a> {
  pub root: &'a Path,
  pub id: &'a str,
  pub cancel: &'a AtomicBool,
  pub emit: &'a dyn Fn(&Progress),
  pub vad: &'a VadFn<'a>,
  pub decode: &'a DecodeFn<'a>,
}

fn uncovered_gaps(ranges: &[(u64, u64)], total: u64) -> Ranges {
  let mut gaps = Ranges::new();
  let mut cursor = 0u64;
  for &(s, e) in ranges {
    let s = s.min(total);
    let e = e.min(total);
    if s > cursor {
      gaps.push((cursor, s));
    }
    cursor = cursor.max(e);
  }
  if cursor < total {
    gaps.push((cursor, total));
  }
  gaps
}

fn scan_active_frames(reader: &mut WavReader, cancel: &AtomicBool) -> Result<Vec<bool>, String> {
  let total = reader.samples();
  let mut frames = Vec::with_capacity(total.div_ceil(RATE) as usize);
  let mut pos = 0u64;
  while pos < total {
    if cancel.load(Ordering::SeqCst) {
      return Ok(frames);
    }
    let block = reader.read(pos, ENERGY_SCAN_BLOCK).map_err(|e| e.to_string())?;
    if block.is_empty() {
      break;
    }
    for chunk in block.chunks(RATE as usize) {
      let sum_sq: u128 = chunk
        .iter()
        .map(|&s| {
          let v = i64::from(s);
          (v * v) as u128
        })
        .sum();
      let mean_sq = (sum_sq / chunk.len() as u128) as u64;
      frames.push(mean_sq >= ENERGY_RMS_THRESHOLD_SQ);
    }
    pos += block.len() as u64;
  }
  Ok(frames)
}

fn active_runs_in(active_frames: &[bool], gs: u64, ge: u64, total: u64) -> (u64, Ranges) {
  let first = if gs == 0 { 0 } else { gs.div_ceil(RATE) as usize };
  let last = if ge >= total {
    active_frames.len()
  } else {
    (ge / RATE) as usize
  }
  .min(active_frames.len());
  if first >= last {
    return (0, Ranges::new());
  }
  let mut active_secs = 0u64;
  let mut runs = Ranges::new();
  let mut run_start: Option<u64> = None;
  let mut quiet_streak = 0u64;
  for (idx, &active) in active_frames[first..last].iter().enumerate() {
    let frame = (first + idx) as u64;
    let f_start = (frame * RATE).max(gs);
    let f_end = ((frame + 1) * RATE).min(ge);
    if f_end <= f_start {
      continue;
    }
    if active {
      active_secs += 1;
      quiet_streak = 0;
      if run_start.is_none() {
        run_start = Some(f_start);
      }
    } else if let Some(rs) = run_start {
      quiet_streak += 1;
      if quiet_streak > 2 {
        let end = ((frame + 1).saturating_sub(quiet_streak) * RATE).min(ge);
        if end > rs {
          runs.push((rs, end));
        }
        run_start = None;
        quiet_streak = 0;
      }
    }
  }
  if let Some(rs) = run_start {
    let end = if quiet_streak > 0 {
      ((last as u64).saturating_sub(quiet_streak) * RATE).min(ge)
    } else {
      ge
    };
    if end > rs {
      runs.push((rs, end));
    }
  }
  (active_secs, runs)
}

fn rescue_missed_speech(
  reader: &mut WavReader,
  vad_ranges: &[(u64, u64)],
  cancel: &AtomicBool,
) -> Result<Ranges, String> {
  let total = reader.samples();
  if total < FALLBACK_MIN_ACTIVE_SECS * RATE {
    return Ok(Ranges::new());
  }
  let mut sorted = vad_ranges.to_vec();
  sorted.sort_unstable();
  let gaps = uncovered_gaps(&sorted, total);
  let covered: u64 = total.saturating_sub(gaps.iter().map(|(s, e)| e - s).sum::<u64>());
  let has_long_gap = gaps.iter().any(|(s, e)| e - s >= FALLBACK_GAP_SECS * RATE);
  if !has_long_gap && covered.saturating_mul(20) >= total {
    return Ok(Ranges::new());
  }
  let active_frames = scan_active_frames(reader, cancel)?;
  if cancel.load(Ordering::SeqCst) {
    return Ok(Ranges::new());
  }
  let active_secs = active_frames.iter().filter(|&&a| a).count() as u64;
  let low_coverage = active_secs >= FALLBACK_MIN_ACTIVE_SECS && covered.saturating_mul(20) < active_secs * RATE;
  let mut rescued = Ranges::new();
  for (gs, ge) in gaps {
    if !low_coverage && ge - gs < FALLBACK_GAP_SECS * RATE {
      continue;
    }
    let (gap_active, runs) = active_runs_in(&active_frames, gs, ge, total);
    if low_coverage || gap_active >= FALLBACK_MIN_ACTIVE_SECS {
      rescued.extend(runs);
    }
  }
  Ok(rescued)
}

fn plan(reader: &mut WavReader, speaker: Speaker, max_window: u64, io: &Io) -> Result<Vec<Unit>, String> {
  let mut raw = (io.vad)(reader, io.cancel)?;
  if io.cancel.load(Ordering::SeqCst) {
    return Ok(Vec::new());
  }
  let rescued = rescue_missed_speech(reader, &raw, io.cancel)?;
  if !rescued.is_empty() {
    log::info!(
      "[recorder] energy fallback rescued {} range(s) for id={} speaker={:?}",
      rescued.len(),
      io.id,
      speaker,
    );
    raw.extend(rescued);
  }
  let mut units = Vec::new();
  for (start, end) in merge_windows(&raw, max_window) {
    if end - start <= max_window {
      units.push(Unit { speaker, start, end });
      continue;
    }
    let samples = reader.read(start, end - start).map_err(|e| e.to_string())?;
    for (s, e) in split_long(&samples, max_window) {
      units.push(Unit {
        speaker,
        start: start + s as u64,
        end: start + e as u64,
      });
    }
  }
  units.retain(|u| u.end - u.start >= MIN_SEGMENT);
  Ok(units)
}

#[derive(Clone, Debug, Default)]
pub struct Options {
  pub model: String,
  pub language: String,
  pub resume: bool,
  pub muted: Vec<MutedRange>,
}

fn header_matches(h: &PartialHeader, opts: &Options) -> bool {
  h.version == store::PARTIAL_VERSION && h.model == opts.model && h.language == opts.language
}

fn should_save(kept_since_save: usize, since_last: Duration) -> bool {
  kept_since_save >= SAVE_EVERY || since_last >= SAVE_INTERVAL
}

const MUTED_SHARE_PERCENT: u64 = 80;

fn mostly_muted(muted: &[MutedRange], start_ms: u64, end_ms: u64) -> bool {
  let covered: u64 = muted
    .iter()
    .map(|r| r.end_ms.min(end_ms).saturating_sub(r.start_ms.max(start_ms)))
    .sum();
  covered * 100 >= (end_ms - start_ms) * MUTED_SHARE_PERCENT
}

pub fn execute(io: &Io, opts: &Options) -> Result<Outcome, String> {
  let result = execute_inner(io, opts);
  if matches!(result, Ok(Outcome::Cancelled)) {
    store::discard_partial(io.root, io.id);
  }
  result
}

fn execute_inner(io: &Io, opts: &Options) -> Result<Outcome, String> {
  let dir = store::dir(io.root, io.id)?;
  let progress = |phase, done_ms, total_ms| {
    (io.emit)(&Progress {
      id: io.id.to_owned(),
      phase,
      done_ms,
      total_ms,
      error: None,
    });
  };
  progress(Phase::Preparing, 0, 0);
  let mut readers = Vec::new();
  for (file, speaker) in [(store::MIC_FILE, Speaker::You), (store::SYSTEM_FILE, Speaker::Others)] {
    let path = dir.join(file);
    if path.exists() {
      readers.push((WavReader::open(&path).map_err(|e| format!("{file}: {e}"))?, speaker));
    }
  }
  if readers.is_empty() {
    return Err("the audio of this recording was deleted".to_owned());
  }
  let max_window = max_window_for_model(&opts.model);
  let mut units = Vec::new();
  for (reader, speaker) in &mut readers {
    if io.cancel.load(Ordering::SeqCst) {
      return Ok(Outcome::Cancelled);
    }
    units.extend(plan(reader, *speaker, max_window, io)?);
  }
  units.retain(|u| u.speaker != Speaker::You || !mostly_muted(&opts.muted, ms(u.start), ms(u.end)));
  let you_units = units.iter().filter(|u| u.speaker == Speaker::You).count();
  let others_units = units.iter().filter(|u| u.speaker == Speaker::Others).count();
  let total: u64 = units.iter().map(|u| ms(u.end - u.start)).sum();
  if !opts.resume {
    store::discard_partial(io.root, io.id);
  }
  let resumed = if opts.resume {
    store::read_partial(io.root, io.id).filter(|p| header_matches(&p.header, opts))
  } else {
    None
  };
  let (mut you, mut others): (Vec<Segment>, Vec<Segment>) = (Vec::new(), Vec::new());
  let mut until = DoneUntil::default();
  if let Some(p) = resumed {
    until = p.header.done_until_ms;
    for seg in p.segments {
      match seg.speaker {
        Speaker::You => you.push(seg),
        Speaker::Others => others.push(seg),
      }
    }
  }
  let until_of = |u: &DoneUntil, speaker: Speaker| match speaker {
    Speaker::You => u.you,
    Speaker::Others => u.others,
  };
  let mut done: u64 = units
    .iter()
    .filter(|u| ms(u.end) <= until_of(&until, u.speaker))
    .map(|u| ms(u.end - u.start))
    .sum();
  progress(Phase::Transcribing, done, total);
  let mut kept_since_save = 0usize;
  let mut dropped_hallucinations = 0usize;
  let mut last_save = Instant::now();
  let save = |you: &[Segment], others: &[Segment], until: DoneUntil| {
    store::save_partial(
      io.root,
      io.id,
      &Partial {
        header: PartialHeader {
          version: store::PARTIAL_VERSION,
          model: opts.model.clone(),
          language: opts.language.clone(),
          done_until_ms: until,
        },
        segments: merge_channels(you.to_vec(), others.to_vec()),
      },
    )
  };
  for unit in &units {
    if ms(unit.end) <= until_of(&until, unit.speaker) {
      continue;
    }
    if io.cancel.load(Ordering::SeqCst) {
      return Ok(Outcome::Cancelled);
    }
    let reader = &mut readers
      .iter_mut()
      .find(|(_, s)| *s == unit.speaker)
      .ok_or("missing channel")?
      .0;
    let pcm = reader
      .read(unit.start, unit.end - unit.start)
      .map_err(|e| e.to_string())?;
    let floats: Vec<f32> = pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
    let text = (io.decode)(&floats)?;
    if !is_hallucination(&text) {
      let seg = Segment {
        start_ms: ms(unit.start),
        end_ms: ms(unit.end),
        speaker: unit.speaker,
        text,
      };
      match unit.speaker {
        Speaker::You => you.push(seg),
        Speaker::Others => others.push(seg),
      }
      kept_since_save += 1;
    } else if !text.trim().is_empty() {
      dropped_hallucinations += 1;
    }
    match unit.speaker {
      Speaker::You => until.you = ms(unit.end),
      Speaker::Others => until.others = ms(unit.end),
    }
    if should_save(kept_since_save, last_save.elapsed()) {
      save(&you, &others, until)?;
      kept_since_save = 0;
      last_save = Instant::now();
    }
    done += ms(unit.end - unit.start);
    progress(Phase::Transcribing, done, total);
  }
  save(&you, &others, until)?;
  store::commit_partial(io.root, io.id)?;
  log::info!(
    "[recorder] transcribed id={} model={} you_units={} others_units={} you_segs={} others_segs={} dropped_hallucinations={}",
    io.id,
    opts.model,
    you_units,
    others_units,
    you.len(),
    others.len(),
    dropped_hallucinations,
  );
  progress(Phase::Done, total, total);
  Ok(Outcome::Done)
}

#[cfg(any(
  target_os = "macos",
  target_os = "linux",
  all(target_os = "windows", target_arch = "x86_64")
))]
fn silero(model: &Path, max_speech_duration: f32, reader: &mut WavReader, cancel: &AtomicBool) -> Result<Ranges, String> {
  use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
  let cfg = VadModelConfig {
    silero_vad: SileroVadModelConfig {
      model: Some(
        model
          .to_str()
          .ok_or("the VAD model path is not valid UTF-8")?
          .to_owned(),
      ),
      threshold: 0.35,
      min_silence_duration: 0.35,
      min_speech_duration: 0.25,
      window_size: VAD_WINDOW as i32,
      max_speech_duration,
    },
    sample_rate: SAMPLE_RATE as i32,
    num_threads: 1,
    provider: Some("cpu".to_owned()),
    ..Default::default()
  };
  let vad = VoiceActivityDetector::create(&cfg, 60.0).ok_or("the voice activity model failed to load")?;
  let total = reader.samples();
  let mut ranges = Ranges::new();
  let drain = |ranges: &mut Ranges| {
    while let Some(seg) = vad.front() {
      let start = (seg.start().max(0) as u64).min(total);
      let end = (start + seg.samples().len() as u64).min(total);
      if end > start {
        ranges.push((start, end));
      }
      vad.pop();
    }
  };
  let mut pos = 0u64;
  let mut pad = [0.0f32; VAD_WINDOW];
  while pos < total {
    if cancel.load(Ordering::SeqCst) {
      return Ok(ranges);
    }
    let block = reader.read(pos, VAD_BLOCK).map_err(|e| e.to_string())?;
    if block.is_empty() {
      break;
    }
    let floats: Vec<f32> = block.iter().map(|&s| f32::from(s) / 32768.0).collect();
    for w in floats.chunks(VAD_WINDOW) {
      if w.len() == VAD_WINDOW {
        vad.accept_waveform(w);
      } else {
        pad[..w.len()].copy_from_slice(w);
        pad[w.len()..].fill(0.0);
        vad.accept_waveform(&pad);
      }
      drain(&mut ranges);
    }
    pos += block.len() as u64;
  }
  vad.flush();
  drain(&mut ranges);
  Ok(ranges)
}

#[cfg(not(any(
  target_os = "macos",
  target_os = "linux",
  all(target_os = "windows", target_arch = "x86_64")
)))]
fn silero(
  _model: &Path,
  _max_speech_duration: f32,
  _reader: &mut WavReader,
  _cancel: &AtomicBool,
) -> Result<Ranges, String> {
  Err("local speech recognition is not available on this platform".to_owned())
}

pub const EXTERNAL_MODEL_CODE: &str = "external";

pub const FALLBACK_ORDER: [ModelId; 6] = [
  ModelId::GigaAm,
  ModelId::Turbo,
  ModelId::Medium,
  ModelId::Small,
  ModelId::Base,
  ModelId::Tiny,
];

pub fn pick_model(
  requested: Option<&str>,
  local_model: &str,
  installed: impl Fn(ModelId) -> bool,
) -> Option<ModelId> {
  if let Some(req) = requested.map(str::trim).filter(|s| !s.is_empty()) {
    return ModelId::parse(Some(req)).ok().filter(|m| installed(*m));
  }
  if let Some(configured) = ModelId::parse(Some(local_model)).ok().filter(|m| installed(*m)) {
    return Some(configured);
  }
  FALLBACK_ORDER.into_iter().find(|&m| installed(m))
}

pub fn is_external_configured(settings: &cloud::SttSettings) -> bool {
  !settings.cloud.base_url.trim().is_empty()
    && cloud::parse_cloud_base(&settings.cloud.base_url, settings.cloud.allow_remote).is_ok()
}

pub fn resolve_default_model(app_dir: &Path, settings: &cloud::SttSettings) -> Option<String> {
  if !crate::manager::stt::engine::SUPPORTED {
    return None;
  }
  if settings.engine == "cloud" && is_external_configured(settings) {
    return Some(EXTERNAL_MODEL_CODE.to_owned());
  }
  if let Some(local) = installed_model(app_dir, &settings.local_model) {
    return Some(local.code().to_owned());
  }
  if is_external_configured(settings) {
    return Some(EXTERNAL_MODEL_CODE.to_owned());
  }
  None
}

pub fn installed_model(app_dir: &Path, local_model: &str) -> Option<ModelId> {
  if !crate::manager::stt::engine::SUPPORTED {
    return None;
  }
  pick_model(None, local_model, |m| {
    pack::is_installed(&pack::pack_dir(app_dir, m), pack::spec(m).files)
  })
}

fn vad_model_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
  let bundled = app
    .path()
    .resolve("silero_vad.onnx", BaseDirectory::Resource)
    .map_err(|e| e.to_string())?;
  if bundled.exists() || !cfg!(debug_assertions) {
    return Ok(bundled);
  }
  Ok(PathBuf::from(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/resources/silero_vad.onnx"
  )))
}

fn batch_threads() -> i32 {
  std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) as i32
}

enum Decoder {
  Local(Engine),
  External {
    settings: cloud::CloudSettings,
    api_key: Option<zeroize::Zeroizing<String>>,
    lang: LangMode,
  },
}

impl Decoder {
  fn transcribe(&self, samples: &[f32]) -> Result<String, String> {
    match self {
      Self::Local(engine) => engine.transcribe(SAMPLE_RATE as i32, samples),
      Self::External { settings, api_key, lang } => {
        let pcm16: Vec<i16> = samples
          .iter()
          .map(|&s| (s * 32768.0).clamp(-32768.0, 32767.0).round() as i16)
          .collect();
        tauri::async_runtime::block_on(cloud::transcribe_cloud_with_prompt(
          settings,
          api_key.clone(),
          SAMPLE_RATE,
          &pcm16,
          *lang,
          None,
        ))
      }
    }
  }
}

struct Prepared {
  model_code: String,
  partial_model: String,
  decoder: Decoder,
  vad_model: PathBuf,
  language: String,
}

fn prepare<R: Runtime>(app: &AppHandle<R>, app_dir: &Path, requested_model: Option<&str>) -> Result<Prepared, String> {
  let settings = cloud::load_settings(app)?;
  let lang = LangMode::parse(Some(&settings.language))?;
  let requested = requested_model.map(str::trim).filter(|s| !s.is_empty());
  let resolved = match requested {
    Some(code) => code.to_owned(),
    None => resolve_default_model(app_dir, &settings)
      .ok_or("speech model not installed: install a speech model in Voice settings first")?,
  };
  let (model_code, partial_model, decoder) = if resolved == EXTERNAL_MODEL_CODE {
    if !crate::manager::stt::engine::SUPPORTED {
      return Err("local speech recognition is not available on this platform".to_owned());
    }
    if !is_external_configured(&settings) {
      return Err("external STT is not configured in Voice settings".to_owned());
    }
    let api_key = cloud::get_api_key_for_base(&settings.cloud.base_url)?;
    let partial_key = format!(
      "{EXTERNAL_MODEL_CODE}:{}:{}",
      settings.cloud.base_url.trim(),
      settings.cloud.model.trim()
    );
    (
      EXTERNAL_MODEL_CODE.to_owned(),
      partial_key,
      Decoder::External {
        settings: settings.cloud.clone(),
        api_key,
        lang,
      },
    )
  } else {
    let parsed = ModelId::parse(Some(&resolved))?;
    if !crate::manager::stt::engine::SUPPORTED
      || !pack::is_installed(&pack::pack_dir(app_dir, parsed), pack::spec(parsed).files)
    {
      return Err(format!("{} is not installed", parsed.label()));
    }
    let engine = Engine::load_with_threads(&pack::pack_dir(app_dir, parsed), parsed, lang, batch_threads())?;
    let code = parsed.code().to_owned();
    (code.clone(), code, Decoder::Local(engine))
  };
  Ok(Prepared {
    model_code,
    partial_model,
    decoder,
    vad_model: vad_model_path(app)?,
    language: settings.language,
  })
}

pub fn run<R: Runtime>(
  app: &AppHandle<R>,
  id: &str,
  cancel: &AtomicBool,
  resume: bool,
  model: Option<&str>,
) {
  let emit = |p: &Progress| {
    let _ = app.emit_to("main", PROGRESS_EVENT, p.clone());
    let _ = app.emit_to(crate::recorder_overlay::LABEL, PROGRESS_EVENT, p.clone());
  };
  let result = run_inner(app, id, cancel, resume, model, &emit);
  let app_dir = app.path().app_data_dir().ok();
  let Some(root) = app_dir.as_deref().map(store::root) else {
    return;
  };
  let Ok(mut meta) = store::read_meta(&root, id) else {
    return;
  };
  let (phase, error) = match &result {
    Ok((Outcome::Done, _)) => (Phase::Done, None),
    Ok((Outcome::Cancelled, _)) => (Phase::Cancelled, None),
    Err(e) => (Phase::Failed, Some(e.clone())),
  };
  let has_partial = store::read_partial(&root, id).is_some();
  apply_outcome(&mut meta, &result, store::has_transcript(&root, id), has_partial);
  let _ = store::write_meta(&root, &meta);
  if phase != Phase::Done {
    emit(&Progress {
      id: id.to_owned(),
      phase,
      done_ms: 0,
      total_ms: 0,
      error,
    });
  }
}

pub fn mark_crashed(root: &Path, id: &str) {
  let Ok(mut meta) = store::read_meta(root, id) else {
    return;
  };
  if meta.status == Status::Transcribing {
    apply_outcome(
      &mut meta,
      &Err("transcription stopped unexpectedly".to_owned()),
      store::has_transcript(root, id),
      store::read_partial(root, id).is_some(),
    );
    let _ = store::write_meta(root, &meta);
  }
}

fn apply_outcome(
  meta: &mut RecordingMeta,
  result: &Result<(Outcome, (String, String)), String>,
  had_transcript: bool,
  has_partial: bool,
) {
  meta.resumable = result.is_err() && has_partial && meta.has_audio;
  let kept = if had_transcript { Status::Done } else { Status::Recorded };
  match result {
    Ok((Outcome::Done, (model, language))) => {
      meta.status = Status::Done;
      meta.model = Some(model.clone());
      meta.language = Some(language.clone());
      meta.error = None;
    }
    Ok((Outcome::Cancelled, _)) => meta.status = kept,
    Err(e) if had_transcript => {
      meta.status = kept;
      meta.error = Some(e.clone());
    }
    Err(e) => {
      meta.status = Status::Failed;
      meta.error = Some(e.clone());
    }
  }
}

fn run_inner<R: Runtime>(
  app: &AppHandle<R>,
  id: &str,
  cancel: &AtomicBool,
  resume: bool,
  model: Option<&str>,
  emit: &dyn Fn(&Progress),
) -> Result<(Outcome, (String, String)), String> {
  let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
  let root = store::root(&app_dir);
  emit(&Progress {
    id: id.to_owned(),
    phase: Phase::Preparing,
    done_ms: 0,
    total_ms: 0,
    error: None,
  });
  let p = prepare(app, &app_dir, model)?;
  let max_speech_secs = (max_window_for_model(&p.model_code) / RATE) as f32;
  let vad = |r: &mut WavReader, c: &AtomicBool| silero(&p.vad_model, max_speech_secs, r, c);
  let decode = |s: &[f32]| p.decoder.transcribe(s);
  let io = Io {
    root: &root,
    id,
    cancel,
    emit,
    vad: &vad,
    decode: &decode,
  };
  let opts = Options {
    model: p.partial_model,
    language: p.language.clone(),
    resume,
    muted: store::read_meta(&root, id).map(|m| m.muted_ranges).unwrap_or_default(),
  };
  let outcome = execute(&io, &opts)?;
  Ok((outcome, (p.model_code, opts.language)))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::recorder::wav::WavWriter;
  use std::sync::Mutex;

  fn s(sec: f64) -> u64 {
    (sec * RATE as f64) as u64
  }

  #[test]
  fn vad_block_is_a_multiple_of_silero_window_size() {
    const {
      assert!(VAD_WINDOW == 512);
      assert!(VAD_BLOCK > 0);
      assert!(VAD_BLOCK.is_multiple_of(VAD_WINDOW as u64));
    }
  }

  #[test]
  fn max_window_is_model_aware() {
    assert_eq!(max_window_for_model("gigaam"), 12 * RATE);
    assert_eq!(max_window_for_model("GigaAm"), 12 * RATE);
    assert_eq!(max_window_for_model("turbo"), 24 * RATE);
    assert_eq!(max_window_for_model("small"), 24 * RATE);
    assert_eq!(max_window_for_model("external:http://localhost:8080:whisper"), 24 * RATE);
    assert_eq!(max_window_for_model(""), 24 * RATE);
  }

  #[test]
  fn nearby_segments_are_bridged_and_far_ones_are_not() {
    let merged = merge_windows(
      &[(s(0.0), s(2.0)), (s(3.0), s(5.0)), (s(6.6), s(8.0)), (s(8.1), s(9.0))],
      WHISPER_MAX_WINDOW,
    );
    assert_eq!(merged, vec![(s(0.0), s(5.0)), (s(6.6), s(9.0))]);
  }

  #[test]
  fn a_window_never_grows_past_max_window() {
    let ranges: Vec<(u64, u64)> = (0..10).map(|i| (s(i as f64 * 5.0), s(i as f64 * 5.0 + 4.0))).collect();
    for cap in [GIGAAM_MAX_WINDOW, WHISPER_MAX_WINDOW] {
      let merged = merge_windows(&ranges, cap);
      assert!(merged.len() > 1);
      assert!(merged.iter().all(|(a, b)| b - a <= cap));
      assert_eq!(merged[0].0, 0);
      assert_eq!(merged.last().unwrap().1, s(49.0));
    }
  }

  #[test]
  fn a_range_inside_an_overlong_window_is_absorbed() {
    assert_eq!(
      merge_windows(&[(0, s(50.0)), (s(10.0), s(20.0))], WHISPER_MAX_WINDOW),
      vec![(0, s(50.0))]
    );
    assert_eq!(
      merge_windows(&[(0, s(50.0)), (s(10.0), s(50.0))], WHISPER_MAX_WINDOW),
      vec![(0, s(50.0))]
    );
  }

  #[test]
  fn a_single_long_segment_stays_one_window_before_splitting() {
    assert_eq!(merge_windows(&[(0, s(50.0))], WHISPER_MAX_WINDOW), vec![(0, s(50.0))]);
    assert!(merge_windows(&[], WHISPER_MAX_WINDOW).is_empty());
  }

  #[test]
  fn long_audio_is_cut_at_the_quietest_spot_in_the_last_six_seconds() {
    let total = s(60.0) as usize;
    let mut buf = vec![5000i16; total];
    let quiet_at = s(21.0) as usize;
    buf[quiet_at..quiet_at + 2000].fill(0);
    let cuts = split_long(&buf, WHISPER_MAX_WINDOW);
    assert_eq!(cuts[0].0, 0);
    assert!(cuts[0].1 >= quiet_at && cuts[0].1 <= quiet_at + 2000, "{:?}", cuts[0]);
    assert!(cuts.iter().all(|(a, b)| b - a <= WHISPER_MAX_WINDOW as usize));
    assert_eq!(cuts.windows(2).filter(|w| w[0].1 != w[1].0).count(), 0);
    assert_eq!(cuts.last().unwrap().1, total);

    let mut giga_buf = vec![5000i16; s(30.0) as usize];
    let giga_quiet = s(9.0) as usize;
    giga_buf[giga_quiet..giga_quiet + 2000].fill(0);
    let giga_cuts = split_long(&giga_buf, GIGAAM_MAX_WINDOW);
    assert_eq!(giga_cuts[0].0, 0);
    assert!(
      giga_cuts[0].1 >= giga_quiet && giga_cuts[0].1 <= giga_quiet + 2000,
      "{:?}",
      giga_cuts[0]
    );
    assert!(giga_cuts.iter().all(|(a, b)| b - a <= GIGAAM_MAX_WINDOW as usize));
    assert_eq!(giga_cuts.last().unwrap().1, giga_buf.len());
  }

  #[test]
  fn audio_within_the_cap_is_not_split() {
    assert_eq!(
      split_long(&vec![1i16; s(24.0) as usize], WHISPER_MAX_WINDOW),
      vec![(0, s(24.0) as usize)]
    );
    assert_eq!(
      split_long(&vec![1i16; s(12.0) as usize], GIGAAM_MAX_WINDOW),
      vec![(0, s(12.0) as usize)]
    );
  }

  #[test]
  fn silence_hallucinations_are_recognised() {
    for t in [
      "Thanks for watching!",
      "Subtitles by the Amara.org community",
      "Продолжение следует...",
      "Спасибо за просмотр",
      "Редактор субтитров А.Семкин",
      "  ... ",
      "",
    ] {
      assert!(is_hallucination(t), "{t}");
    }
    assert!(!is_hallucination("Let us review the release plan for Monday."));
  }

  #[test]
  fn repetition_loops_are_dropped_but_natural_russian_speech_is_kept() {
    assert!(is_hallucination("no no no no"));
    assert!(is_hallucination("okay okay okay okay okay okay"));
    assert!(is_hallucination("да да да да да да и ещё раз"));
    assert!(is_hallucination("I think so, I think so, I think so, I think so, okay"));
    assert!(is_hallucination("ну да ну да ну да ну да"));
    assert!(!is_hallucination("no no no"));
    assert!(!is_hallucination("one two three one two three one two"));
    assert!(!is_hallucination("да, да, да, да, я полностью согласен с этим планом"));
    assert!(!is_hallucination("ага, ага, ага, ага, понятно, давайте дальше"));
    assert!(!is_hallucination("так, так, так, так, сейчас открою файл и посмотрим"));
  }

  #[test]
  fn energy_fallback_rescues_non_silent_gaps_and_low_vad_coverage() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(ID);
    std::fs::create_dir_all(&dir).unwrap();
    let mut w = WavWriter::create(&dir.join(store::SYSTEM_FILE)).unwrap();
    w.write(&vec![4000i16; (90 * RATE) as usize]).unwrap();
    w.finalize().unwrap();

    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let vad_missed_gap = |_r: &mut WavReader, _c: &AtomicBool| -> Result<Ranges, String> {
      Ok(vec![(s(0.0), s(10.0))])
    };
    let max_chunk_seen = Mutex::new(0usize);
    let decode = |samples: &[f32]| {
      let mut m = max_chunk_seen.lock().unwrap();
      *m = (*m).max(samples.len());
      Ok("spoken text".to_owned())
    };
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &vad_missed_gap,
      decode: &decode,
    };
    assert_eq!(execute(&io, &opts("gigaam", false)).unwrap(), Outcome::Done);
    let segs = store::read_transcript(tmp.path(), ID);
    assert!(segs.len() >= 7, "expected rescued segments across 90s, got {}", segs.len());
    assert!(segs.last().unwrap().end_ms >= 85_000);
    assert!(*max_chunk_seen.lock().unwrap() as u64 <= GIGAAM_MAX_WINDOW);

    let tmp_zero = tempfile::tempdir().unwrap();
    let dir_zero = tmp_zero.path().join(ID);
    std::fs::create_dir_all(&dir_zero).unwrap();
    let mut w = WavWriter::create(&dir_zero.join(store::SYSTEM_FILE)).unwrap();
    w.write(&vec![4000i16; (20 * RATE) as usize]).unwrap();
    w.finalize().unwrap();
    let empty_vad = |_r: &mut WavReader, _c: &AtomicBool| -> Result<Ranges, String> { Ok(Vec::new()) };
    let io_zero = Io {
      root: tmp_zero.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &empty_vad,
      decode: &decode,
    };
    assert_eq!(execute(&io_zero, &opts("gigaam", false)).unwrap(), Outcome::Done);
    let rescued_segs = store::read_transcript(tmp_zero.path(), ID);
    assert!(rescued_segs.len() >= 2, "expected low-coverage fallback, got {}", rescued_segs.len());

    let tmp_partial_gap = tempfile::tempdir().unwrap();
    let dir_partial = tmp_partial_gap.path().join(ID);
    std::fs::create_dir_all(&dir_partial).unwrap();
    let mut pcm = vec![0i16; (90 * RATE) as usize];
    pcm[..(10 * RATE) as usize].fill(4000);
    pcm[(40 * RATE) as usize..(50 * RATE) as usize].fill(4000);
    let mut w = WavWriter::create(&dir_partial.join(store::SYSTEM_FILE)).unwrap();
    w.write(&pcm).unwrap();
    w.finalize().unwrap();
    let io_partial = Io {
      root: tmp_partial_gap.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &vad_missed_gap,
      decode: &decode,
    };
    assert_eq!(execute(&io_partial, &opts("gigaam", false)).unwrap(), Outcome::Done);
    let partial_segs = store::read_transcript(tmp_partial_gap.path(), ID);
    assert!(
      partial_segs.iter().any(|seg| seg.start_ms >= 39_000 && seg.end_ms <= 51_000),
      "expected 10s speech inside 80s gap to be rescued, got {partial_segs:?}"
    );

    let tmp_silent = tempfile::tempdir().unwrap();
    let dir_silent = tmp_silent.path().join(ID);
    std::fs::create_dir_all(&dir_silent).unwrap();
    let mut w = WavWriter::create(&dir_silent.join(store::SYSTEM_FILE)).unwrap();
    w.write(&vec![0i16; (60 * RATE) as usize]).unwrap();
    w.finalize().unwrap();
    let io_silent = Io {
      root: tmp_silent.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &empty_vad,
      decode: &decode,
    };
    assert_eq!(execute(&io_silent, &opts("gigaam", false)).unwrap(), Outcome::Done);
    assert!(store::read_transcript(tmp_silent.path(), ID).is_empty());
  }

  fn seg(start: u64, speaker: Speaker) -> Segment {
    Segment {
      start_ms: start,
      end_ms: start + 100,
      speaker,
      text: format!("{start}"),
    }
  }

  #[test]
  fn channels_are_merged_by_start_time_with_labels_kept() {
    let m = merge_channels(
      vec![seg(500, Speaker::You), seg(5000, Speaker::You)],
      vec![seg(100, Speaker::Others), seg(3000, Speaker::Others)],
    );
    let order: Vec<u64> = m.iter().map(|x| x.start_ms).collect();
    assert_eq!(order, vec![100, 500, 3000, 5000]);
    assert_eq!(m[0].speaker, Speaker::Others);
    assert_eq!(m[1].speaker, Speaker::You);
  }

  #[test]
  fn pick_model_prefers_requested_then_configured_then_fallback() {
    assert_eq!(pick_model(Some("small"), "gigaam", |_| true), Some(ModelId::Small));
    assert_eq!(
      pick_model(Some("small"), "gigaam", |m| m == ModelId::GigaAm),
      None
    );
    assert_eq!(pick_model(None, "gigaam", |_| true), Some(ModelId::GigaAm));
    assert_eq!(pick_model(None, "small", |_| true), Some(ModelId::Small));
    assert_eq!(
      pick_model(None, "small", |m| m == ModelId::GigaAm || m == ModelId::Turbo),
      Some(ModelId::GigaAm)
    );
    assert_eq!(
      pick_model(None, "small", |m| m == ModelId::Turbo || m == ModelId::Base),
      Some(ModelId::Turbo)
    );
    assert_eq!(
      pick_model(None, "small", |m| m == ModelId::Base),
      Some(ModelId::Base)
    );
    assert_eq!(pick_model(None, "bogus", |_| false), None);
  }

  #[test]
  fn retranscribe_without_resume_discards_stale_partial_and_preserves_notes() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path(), 30, 0);
    store::save_transcript(tmp.path(), ID, &[old_segment()]).unwrap();
    store::append_note(
      tmp.path(),
      ID,
      &store::Note {
        t_ms: 500,
        text: "keep me".into(),
        tag: Some("task".into()),
      },
    )
    .unwrap();
    store::save_partial(
      tmp.path(),
      ID,
      &Partial {
        header: PartialHeader {
          version: store::PARTIAL_VERSION,
          model: "turbo".into(),
          language: "auto".into(),
          done_until_ms: DoneUntil { you: 10_000, others: 0 },
        },
        segments: vec![old_segment()],
      },
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let decode = |_: &[f32]| Ok("retranscribed".to_owned());
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &fake_vad,
      decode: &decode,
    };
    assert_eq!(execute(&io, &opts("gigaam", false)).unwrap(), Outcome::Done);
    let segs = store::read_transcript(tmp.path(), ID);
    assert!(!segs.is_empty() && segs.iter().all(|x| x.text == "retranscribed"));
    assert!(store::read_partial(tmp.path(), ID).is_none());
    let notes = store::read_notes(tmp.path(), ID);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].text, "keep me");
  }

  const ID: &str = "aaaaaaaa-0000-4000-8000-000000000001";

  fn fixture(root: &Path, mic_secs: u64, sys_secs: u64) {
    let dir = root.join(ID);
    std::fs::create_dir_all(&dir).unwrap();
    for (f, secs) in [(store::MIC_FILE, mic_secs), (store::SYSTEM_FILE, sys_secs)] {
      let mut w = WavWriter::create(&dir.join(f)).unwrap();
      w.write(&vec![1000i16; (secs * RATE) as usize]).unwrap();
      w.finalize().unwrap();
    }
  }

  fn fake_vad(r: &mut WavReader, _c: &AtomicBool) -> Result<Ranges, String> {
    let secs = r.samples() / RATE;
    Ok(
      (0..secs / 10)
        .map(|i| (s(i as f64 * 10.0 + 1.0), s(i as f64 * 10.0 + 4.0)))
        .chain([(s(6.0), s(6.3))])
        .collect::<Ranges>(),
    )
  }

  #[test]
  fn the_job_transcribes_both_channels_filters_noise_and_reports_progress() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path(), 30, 30);
    let events = Mutex::new(Vec::new());
    let emit = |p: &Progress| events.lock().unwrap().push((p.phase, p.done_ms, p.total_ms));
    let calls = Mutex::new(0usize);
    let decode = |samples: &[f32]| {
      let mut n = calls.lock().unwrap();
      *n += 1;
      assert!(samples.len() as u64 <= WHISPER_MAX_WINDOW);
      Ok(if *n == 2 {
        "Thanks for watching".to_owned()
      } else {
        format!("text {n}")
      })
    };
    let cancel = AtomicBool::new(false);
    let vad = |r: &mut WavReader, c: &AtomicBool| {
      let mut v = fake_vad(r, c)?;
      v.sort();
      Ok(v)
    };
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &vad,
      decode: &decode,
    };
    assert_eq!(execute(&io, &Options::default()).unwrap(), Outcome::Done);
    let segs = store::read_transcript(tmp.path(), ID);
    assert_eq!(segs.len(), 5);
    assert!(segs.iter().all(|x| x.end_ms > x.start_ms));
    assert!(segs.windows(2).all(|w| w[0].start_ms <= w[1].start_ms));
    assert!(segs.iter().any(|x| x.speaker == Speaker::Others));
    assert!(segs.iter().all(|x| x.start_ms >= 1000));
    let ev = events.lock().unwrap();
    assert_eq!(ev.first().unwrap().0, Phase::Preparing);
    assert_eq!(ev.last().unwrap().0, Phase::Done);
    assert_eq!(ev[ev.len() - 1].1, ev[ev.len() - 1].2);
    assert!(ev.iter().filter(|e| e.0 == Phase::Transcribing).count() >= 5);
  }

  #[test]
  fn cancel_stops_the_job_and_keeps_the_previous_transcript() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path(), 40, 0);
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let decode = |_: &[f32]| {
      cancel.store(true, Ordering::SeqCst);
      Ok("one".to_owned())
    };
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &fake_vad,
      decode: &decode,
    };
    assert_eq!(execute(&io, &Options::default()).unwrap(), Outcome::Cancelled);
    assert!(store::read_transcript(tmp.path(), ID).is_empty());
    assert!(store::read_partial(tmp.path(), ID).is_none());
  }

  fn old_segment() -> Segment {
    Segment {
      start_ms: 0,
      end_ms: 500,
      speaker: Speaker::You,
      text: "old".into(),
    }
  }

  #[test]
  fn cancel_and_failure_keep_a_previous_transcript() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path(), 40, 0);
    store::save_transcript(tmp.path(), ID, &[old_segment()]).unwrap();
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let decode = |_: &[f32]| {
      cancel.store(true, Ordering::SeqCst);
      Ok("one".to_owned())
    };
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &fake_vad,
      decode: &decode,
    };
    assert_eq!(execute(&io, &Options::default()).unwrap(), Outcome::Cancelled);
    assert_eq!(store::read_transcript(tmp.path(), ID), vec![old_segment()]);
    let failing = |_: &[f32]| Err("engine crashed".to_owned());
    let cancel = AtomicBool::new(false);
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &fake_vad,
      decode: &failing,
    };
    assert!(execute(&io, &Options::default()).is_err());
    assert_eq!(store::read_transcript(tmp.path(), ID), vec![old_segment()]);
    assert!(store::read_partial(tmp.path(), ID).is_none());
  }

  #[test]
  fn a_finished_job_replaces_the_previous_transcript() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path(), 30, 0);
    store::save_transcript(tmp.path(), ID, &[old_segment()]).unwrap();
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let decode = |_: &[f32]| Ok("fresh".to_owned());
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &fake_vad,
      decode: &decode,
    };
    assert_eq!(execute(&io, &Options::default()).unwrap(), Outcome::Done);
    let segs = store::read_transcript(tmp.path(), ID);
    assert!(!segs.is_empty() && segs.iter().all(|x| x.text == "fresh"));
  }

  #[test]
  fn a_recording_without_audio_fails_clearly() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(ID)).unwrap();
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let decode = |_: &[f32]| Ok(String::new());
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &fake_vad,
      decode: &decode,
    };
    assert!(execute(&io, &Options::default()).unwrap_err().contains("deleted"));
  }

  #[test]
  fn partial_transcripts_are_saved_every_twenty_segments() {
    let tmp = tempfile::tempdir().unwrap();
    fixture(tmp.path(), 300, 0);
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let seen = Mutex::new(0usize);
    let decode = |_: &[f32]| {
      let mut n = seen.lock().unwrap();
      *n += 1;
      if *n == 22 {
        assert_eq!(store::read_partial(tmp.path(), ID).unwrap().segments.len(), 20);
      }
      Ok(format!("segment {n}"))
    };
    let vad = |r: &mut WavReader, _c: &AtomicBool| -> Result<Ranges, String> {
      Ok(
        (0..r.samples() / RATE / 10)
          .map(|i| (s(i as f64 * 10.0), s(i as f64 * 10.0 + 5.0)))
          .collect(),
      )
    };
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &vad,
      decode: &decode,
    };
    execute(&io, &Options::default()).unwrap();
    assert!(*seen.lock().unwrap() >= 30);
  }

  fn ramp_fixture(root: &Path, secs: u64) {
    let dir = root.join(ID);
    std::fs::create_dir_all(&dir).unwrap();
    for f in [store::MIC_FILE, store::SYSTEM_FILE] {
      let mut w = WavWriter::create(&dir.join(f)).unwrap();
      let pcm: Vec<i16> = (0..secs * RATE).map(|i| (i / RATE) as i16 + 100).collect();
      w.write(&pcm).unwrap();
      w.finalize().unwrap();
    }
  }

  fn five_second_vad(r: &mut WavReader, _c: &AtomicBool) -> Result<Ranges, String> {
    Ok(
      (0..r.samples() / RATE / 10)
        .map(|i| (s(i as f64 * 10.0), s(i as f64 * 10.0 + 5.0)))
        .collect(),
    )
  }

  fn by_content(x: &[f32]) -> Result<String, String> {
    Ok(format!("v{}", (x[0] * 32768.0).round() as i32))
  }

  fn opts(model: &str, resume: bool) -> Options {
    Options {
      model: model.into(),
      language: "auto".into(),
      resume,
      muted: Vec::new(),
    }
  }

  fn run_to_the_end(root: &Path, o: &Options, decode: &DecodeFn) -> Vec<Segment> {
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let io = Io {
      root,
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &five_second_vad,
      decode,
    };
    assert_eq!(execute(&io, o).unwrap(), Outcome::Done);
    store::read_transcript(root, ID)
  }

  fn crash_after(root: &Path, calls: usize, o: &Options) {
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let n = Mutex::new(0usize);
    let decode = |x: &[f32]| {
      let mut n = n.lock().unwrap();
      *n += 1;
      assert!(*n <= calls, "simulated crash");
      by_content(x)
    };
    let io = Io {
      root,
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &five_second_vad,
      decode: &decode,
    };
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| execute(&io, o)));
    assert!(crashed.is_err());
  }

  #[test]
  fn a_resumed_run_equals_an_uninterrupted_one_and_skips_done_units() {
    let full = tempfile::tempdir().unwrap();
    ramp_fixture(full.path(), 300);
    let expected = run_to_the_end(full.path(), &opts("turbo", false), &by_content);
    assert!(expected.len() >= 50);

    let tmp = tempfile::tempdir().unwrap();
    ramp_fixture(tmp.path(), 300);
    crash_after(tmp.path(), 30, &opts("turbo", false));
    let partial = store::read_partial(tmp.path(), ID).unwrap();
    assert_eq!(partial.segments.len(), 20);
    assert_eq!(partial.header.model, "turbo");
    assert!(partial.header.done_until_ms.you > 0 || partial.header.done_until_ms.others > 0);

    let calls = Mutex::new(0usize);
    let counting = |x: &[f32]| {
      *calls.lock().unwrap() += 1;
      by_content(x)
    };
    let resumed = run_to_the_end(tmp.path(), &opts("turbo", true), &counting);
    assert_eq!(resumed, expected);
    assert_eq!(*calls.lock().unwrap(), expected.len() - 20);
    assert!(store::read_partial(tmp.path(), ID).is_none());
  }

  #[test]
  fn a_header_mismatch_or_no_resume_flag_restarts_from_scratch() {
    let full = tempfile::tempdir().unwrap();
    ramp_fixture(full.path(), 300);
    let expected = run_to_the_end(full.path(), &opts("turbo", false), &by_content);
    for (model, resume) in [("small", true), ("turbo", false)] {
      let tmp = tempfile::tempdir().unwrap();
      ramp_fixture(tmp.path(), 300);
      crash_after(tmp.path(), 30, &opts("turbo", false));
      assert!(store::read_partial(tmp.path(), ID).is_some());
      let calls = Mutex::new(0usize);
      let counting = |x: &[f32]| {
        *calls.lock().unwrap() += 1;
        by_content(x)
      };
      let got = run_to_the_end(tmp.path(), &opts(model, resume), &counting);
      assert_eq!(got, expected, "{model} {resume}");
      assert_eq!(*calls.lock().unwrap(), expected.len(), "{model} {resume}");
    }
  }

  #[test]
  fn a_partial_is_saved_after_the_wall_clock_interval_too() {
    assert!(!should_save(0, Duration::from_secs(59)));
    assert!(should_save(0, SAVE_INTERVAL));
    assert!(should_save(SAVE_EVERY, Duration::ZERO));
    assert!(!should_save(SAVE_EVERY - 1, Duration::ZERO));
  }

  #[test]
  fn a_crashed_recording_is_recovered_and_transcribed() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path();
    let root = store::root(app_dir);
    let mut m = RecordingMeta {
      id: ID.into(),
      title: "t".into(),
      started_at: 0,
      ended_at: None,
      duration_ms: 0,
      status: Status::Recording,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
      resumable: false,
      muted_ranges: Vec::new(),
    };
    store::write_meta(&root, &m).unwrap();
    let dir = root.join(ID);
    for f in [store::MIC_FILE, store::SYSTEM_FILE] {
      let mut w = WavWriter::create(&dir.join(f)).unwrap();
      let pcm: Vec<i16> = (0..30 * RATE).map(|i| (i / RATE) as i16 + 100).collect();
      w.write(&pcm).unwrap();
      std::mem::forget(w);
    }
    use std::io::Write;
    std::fs::OpenOptions::new()
      .append(true)
      .open(dir.join(store::MIC_FILE))
      .unwrap()
      .write_all(&[7])
      .unwrap();
    store::recover(app_dir);
    m = store::read_meta(&root, ID).unwrap();
    assert_eq!(m.status, Status::Interrupted);
    assert!(m.has_audio);
    assert_eq!(m.duration_ms, 30_000);
    let segs = run_to_the_end(&root, &opts("turbo", false), &by_content);
    assert!(segs.iter().any(|x| x.speaker == Speaker::You));
    assert!(segs.iter().any(|x| x.speaker == Speaker::Others));
    assert_eq!(segs.len(), 6);
  }

  #[test]
  fn you_units_mostly_inside_a_muted_range_are_dropped_and_others_are_kept() {
    let tmp = tempfile::tempdir().unwrap();
    ramp_fixture(tmp.path(), 60);
    let mut o = opts("turbo", false);
    o.muted = vec![MutedRange {
      start_ms: 9_000,
      end_ms: 21_000,
    }];
    let segs = run_to_the_end(tmp.path(), &o, &by_content);
    let you: Vec<u64> = segs
      .iter()
      .filter(|x| x.speaker == Speaker::You)
      .map(|x| x.start_ms)
      .collect();
    let others: Vec<u64> = segs
      .iter()
      .filter(|x| x.speaker == Speaker::Others)
      .map(|x| x.start_ms)
      .collect();
    assert_eq!(you, vec![0, 20_000, 30_000, 40_000, 50_000]);
    assert_eq!(others, vec![0, 10_000, 20_000, 30_000, 40_000, 50_000]);
  }

  #[test]
  fn a_you_unit_is_dropped_from_eighty_percent_muted_and_kept_below() {
    let muted = |a, b| vec![MutedRange { start_ms: a, end_ms: b }];
    assert!(mostly_muted(&muted(10_000, 14_000), 10_000, 15_000));
    assert!(!mostly_muted(&muted(10_000, 13_999), 10_000, 15_000));
    assert!(!mostly_muted(&muted(14_990, 20_000), 10_000, 15_000));
    assert!(!mostly_muted(&[], 10_000, 15_000));
  }

  #[test]
  fn muted_samples_on_disk_are_silent_and_produce_no_you_segments() {
    use crate::recorder::capture::{CaptureError, CaptureSession, Channel, ChunkSink, Levels};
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
    let tmp = tempfile::tempdir().unwrap();
    let slot: std::sync::Arc<Mutex<Option<ChunkSink>>> = Default::default();
    let starter = {
      let slot = slot.clone();
      move |sink: ChunkSink| -> Result<Box<dyn CaptureSession>, CaptureError> {
        *slot.lock().unwrap() = Some(sink);
        Ok(Box::new(Fake))
      }
    };
    let mut session = crate::recorder::session::Session::start(tmp.path(), None, &starter, 10_000_000_000).unwrap();
    let sink = slot.lock().unwrap().clone().unwrap();
    let id = session.id().to_owned();
    let chunk = vec![3000i16; RATE as usize * 5];
    let ns = |sec: u64| sec * 1_000_000_000;
    sink(Channel::Mic, 0, &chunk);
    sink(Channel::System, 0, &chunk);
    session.set_muted(true);
    sink(Channel::Mic, ns(5), &chunk);
    sink(Channel::System, ns(5), &chunk);
    session.set_muted(false);
    sink(Channel::Mic, ns(10), &chunk);
    sink(Channel::System, ns(10), &chunk);
    session.stop().unwrap();
    let mut mic = WavReader::open(&tmp.path().join(&id).join(store::MIC_FILE)).unwrap();
    let mut sys = WavReader::open(&tmp.path().join(&id).join(store::SYSTEM_FILE)).unwrap();
    assert_eq!(mic.samples(), sys.samples());
    assert_eq!(mic.samples(), RATE * 15);
    assert!(mic.read(RATE * 5, RATE * 5).unwrap().iter().all(|&v| v == 0));
    assert!(sys.read(RATE * 5, RATE * 5).unwrap().iter().all(|&v| v == 3000));
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let energy = |r: &mut WavReader, _c: &AtomicBool| -> Result<Ranges, String> {
      let pcm = r.read(0, r.samples()).map_err(|e| e.to_string())?;
      let mut out = Ranges::new();
      let mut start = None;
      for (i, v) in pcm.iter().enumerate() {
        match (start, *v != 0) {
          (None, true) => start = Some(i as u64),
          (Some(a), false) => {
            out.push((a, i as u64));
            start = None;
          }
          _ => {}
        }
      }
      out.extend(start.map(|a| (a, pcm.len() as u64)));
      Ok(out)
    };
    let io = Io {
      root: tmp.path(),
      id: &id,
      cancel: &cancel,
      emit: &emit,
      vad: &energy,
      decode: &by_content,
    };
    assert_eq!(execute(&io, &Options::default()).unwrap(), Outcome::Done);
    let segs = store::read_transcript(tmp.path(), &id);
    let you: Vec<(u64, u64)> = segs
      .iter()
      .filter(|x| x.speaker == Speaker::You)
      .map(|x| (x.start_ms, x.end_ms))
      .collect();
    assert_eq!(you, vec![(0, 5000), (10_000, 15_000)]);
    assert_eq!(segs.iter().filter(|x| x.speaker == Speaker::Others).count(), 1);
  }

  #[test]
  fn outcomes_map_to_statuses() {
    let base = RecordingMeta {
      id: ID.into(),
      title: "t".into(),
      started_at: 0,
      ended_at: None,
      duration_ms: 0,
      status: Status::Transcribing,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
      resumable: true,
      muted_ranges: Vec::new(),
    };
    let mut m = base.clone();
    apply_outcome(
      &mut m,
      &Ok((Outcome::Done, ("turbo".into(), "auto".into()))),
      false,
      true,
    );
    assert_eq!(
      (m.status, m.model.as_deref(), m.language.as_deref()),
      (Status::Done, Some("turbo"), Some("auto"))
    );
    assert!(!m.resumable);
    let mut m = base.clone();
    apply_outcome(
      &mut m,
      &Ok((Outcome::Cancelled, (String::new(), String::new()))),
      false,
      true,
    );
    assert_eq!(m.status, Status::Recorded);
    let mut m = base.clone();
    apply_outcome(
      &mut m,
      &Ok((Outcome::Cancelled, (String::new(), String::new()))),
      true,
      true,
    );
    assert_eq!(m.status, Status::Done);
    let mut m = base.clone();
    apply_outcome(&mut m, &Err("boom".into()), true, false);
    assert_eq!((m.status, m.error.as_deref()), (Status::Done, Some("boom")));
    assert!(!m.resumable);
    let mut m = base.clone();
    apply_outcome(&mut m, &Err("boom".into()), false, true);
    assert_eq!((m.status, m.error.as_deref()), (Status::Failed, Some("boom")));
    assert!(m.resumable);
    let mut m = base;
    m.has_audio = false;
    apply_outcome(&mut m, &Err("boom".into()), false, true);
    assert!(!m.resumable);
  }

  #[test]
  fn a_failed_job_keeps_its_partial_and_a_crash_marks_it_resumable() {
    let tmp = tempfile::tempdir().unwrap();
    ramp_fixture(tmp.path(), 300);
    let cancel = AtomicBool::new(false);
    let emit = |_: &Progress| {};
    let calls = Mutex::new(0usize);
    let decode = |x: &[f32]| {
      let mut n = calls.lock().unwrap();
      *n += 1;
      if *n > 25 {
        return Err("engine crashed".to_owned());
      }
      by_content(x)
    };
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &five_second_vad,
      decode: &decode,
    };
    assert!(execute(&io, &opts("turbo", false)).is_err());
    assert!(store::read_partial(tmp.path(), ID).is_some());
    let meta = RecordingMeta {
      id: ID.into(),
      title: "t".into(),
      started_at: 0,
      ended_at: None,
      duration_ms: 300_000,
      status: Status::Transcribing,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
      resumable: false,
      muted_ranges: Vec::new(),
    };
    store::write_meta(tmp.path(), &meta).unwrap();
    mark_crashed(tmp.path(), ID);
    assert!(store::read_meta(tmp.path(), ID).unwrap().resumable);
    assert!(store::read_partial(tmp.path(), ID).is_some());
  }

  #[cfg(any(target_os = "macos", target_os = "linux"))]
  #[test]
  #[ignore]
  fn real_engine_decodes_a_real_wav() {
    let Ok(spike) = std::env::var("TMGR_SPIKE_DIR") else {
      return;
    };
    let model_dir = Path::new(&spike).join("model");
    if !model_dir.exists() {
      return;
    }
    let wave = sherpa_onnx::Wave::read(&format!("{spike}/audio/en.wav")).expect("wav");
    let pcm: Vec<i16> = wave
      .samples()
      .iter()
      .take(std::env::var("TMGR_SPIKE_SECS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(60) * 16_000)
      .map(|&x| (x * 32767.0) as i16)
      .collect();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(ID);
    std::fs::create_dir_all(&dir).unwrap();
    let mut w = WavWriter::create(&dir.join(store::MIC_FILE)).unwrap();
    w.write(&pcm).unwrap();
    w.finalize().unwrap();
    let engine = Engine::load_with_threads(&model_dir, ModelId::Turbo, LangMode::En, batch_threads()).expect("engine");
    let vad_model = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/silero_vad.onnx"));
    let vad = |r: &mut WavReader, c: &AtomicBool| silero(&vad_model, (WHISPER_MAX_WINDOW / RATE) as f32, r, c);
    let decode = |x: &[f32]| engine.transcribe(16_000, x);
    let cancel = AtomicBool::new(false);
    let emit = |p: &Progress| println!("progress {:?} {}/{}", p.phase, p.done_ms, p.total_ms);
    let io = Io {
      root: tmp.path(),
      id: ID,
      cancel: &cancel,
      emit: &emit,
      vad: &vad,
      decode: &decode,
    };
    assert_eq!(execute(&io, &Options::default()).unwrap(), Outcome::Done);
    let segs = store::read_transcript(tmp.path(), ID);
    for seg in segs.iter().take(4) {
      println!("[{} - {}] {:?}: {}", seg.start_ms, seg.end_ms, seg.speaker, seg.text);
    }
    if let Ok(out) = std::env::var("TMGR_SPIKE_OUT") {
      let text: String = segs
        .iter()
        .map(|s| format!("[{}:{:02}] {:?}: {}\n", s.start_ms / 60_000, s.start_ms / 1000 % 60, s.speaker, s.text))
        .collect();
      std::fs::write(out, text).unwrap();
    }
    assert!(!segs.is_empty());
  }
}
