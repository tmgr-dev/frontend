use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::path::BaseDirectory;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::store::{self, RecordingMeta, Segment, Speaker, Status};
use super::wav::{WavReader, SAMPLE_RATE};
use crate::manager::stt::cloud;
use crate::manager::stt::engine::{Engine, LangMode};
use crate::manager::stt::pack::{self, ModelId};

pub const PROGRESS_EVENT: &str = "recorder://progress";
const RATE: u64 = SAMPLE_RATE as u64;
const MAX_WINDOW: u64 = 28 * RATE;
const CUT_TAIL: u64 = 6 * RATE;
const ENERGY_WINDOW: u64 = RATE / 10;
const MIN_SEGMENT: u64 = RATE * 7 / 10;
const MERGE_GAP: u64 = RATE * 3 / 2;
const SAVE_EVERY: usize = 20;
const VAD_BLOCK: u64 = 10 * RATE;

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

pub fn merge_windows(ranges: &[(u64, u64)]) -> Ranges {
  let mut sorted = ranges.to_vec();
  sorted.sort_unstable();
  let mut out: Ranges = Vec::new();
  for (s, e) in sorted {
    match out.last_mut() {
      Some(last) if e <= last.1 => {}
      Some(last) if s.saturating_sub(last.1) <= MERGE_GAP && e - last.0 <= MAX_WINDOW => last.1 = e,
      _ => out.push((s, e)),
    }
  }
  out
}

pub fn split_long(samples: &[i16]) -> Vec<(usize, usize)> {
  let max = MAX_WINDOW as usize;
  let tail = CUT_TAIL as usize;
  let win = ENERGY_WINDOW as usize;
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
      .step_by(win / 10)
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
  for n in 1..=6 {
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

fn plan(reader: &mut WavReader, speaker: Speaker, io: &Io) -> Result<Vec<Unit>, String> {
  let raw = (io.vad)(reader, io.cancel)?;
  let mut units = Vec::new();
  for (start, end) in merge_windows(&raw) {
    if end - start <= MAX_WINDOW {
      units.push(Unit { speaker, start, end });
      continue;
    }
    let samples = reader.read(start, end - start).map_err(|e| e.to_string())?;
    for (s, e) in split_long(&samples) {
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

pub fn execute(io: &Io) -> Result<Outcome, String> {
  let result = execute_inner(io);
  if !matches!(result, Ok(Outcome::Done)) {
    store::discard_partial(io.root, io.id);
  }
  result
}

fn execute_inner(io: &Io) -> Result<Outcome, String> {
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
  let mut units = Vec::new();
  for (reader, speaker) in &mut readers {
    if io.cancel.load(Ordering::SeqCst) {
      return Ok(Outcome::Cancelled);
    }
    units.extend(plan(reader, *speaker, io)?);
  }
  let total: u64 = units.iter().map(|u| ms(u.end - u.start)).sum();
  progress(Phase::Transcribing, 0, total);
  let (mut you, mut others): (Vec<Segment>, Vec<Segment>) = (Vec::new(), Vec::new());
  let mut done = 0u64;
  let mut kept = 0usize;
  let save = |you: &[Segment], others: &[Segment]| {
    store::save_partial(io.root, io.id, &merge_channels(you.to_vec(), others.to_vec()))
  };
  for unit in &units {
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
      kept += 1;
      if kept.is_multiple_of(SAVE_EVERY) {
        save(&you, &others)?;
      }
    }
    done += ms(unit.end - unit.start);
    progress(Phase::Transcribing, done, total);
  }
  save(&you, &others)?;
  store::commit_partial(io.root, io.id)?;
  progress(Phase::Done, total, total);
  Ok(Outcome::Done)
}

#[cfg(any(
  target_os = "macos",
  target_os = "linux",
  all(target_os = "windows", target_arch = "x86_64")
))]
fn silero(model: &Path, reader: &mut WavReader, cancel: &AtomicBool) -> Result<Ranges, String> {
  use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
  let cfg = VadModelConfig {
    silero_vad: SileroVadModelConfig {
      model: Some(
        model
          .to_str()
          .ok_or("the VAD model path is not valid UTF-8")?
          .to_owned(),
      ),
      threshold: 0.5,
      min_silence_duration: 0.5,
      min_speech_duration: 0.25,
      window_size: 512,
      max_speech_duration: 28.0,
    },
    sample_rate: SAMPLE_RATE as i32,
    num_threads: 1,
    provider: Some("cpu".to_owned()),
    ..Default::default()
  };
  let vad = VoiceActivityDetector::create(&cfg, 60.0).ok_or("the voice activity model failed to load")?;
  let mut ranges = Ranges::new();
  let drain = |ranges: &mut Ranges| {
    while let Some(seg) = vad.front() {
      let start = seg.start().max(0) as u64;
      ranges.push((start, start + seg.samples().len() as u64));
      vad.pop();
    }
  };
  let total = reader.samples();
  let mut pos = 0u64;
  while pos < total {
    if cancel.load(Ordering::SeqCst) {
      return Ok(ranges);
    }
    let block = reader.read(pos, VAD_BLOCK).map_err(|e| e.to_string())?;
    let floats: Vec<f32> = block.iter().map(|&s| f32::from(s) / 32768.0).collect();
    for w in floats.chunks(512) {
      vad.accept_waveform(w);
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
fn silero(_model: &Path, _reader: &mut WavReader, _cancel: &AtomicBool) -> Result<Ranges, String> {
  Err("local speech recognition is not available on this platform".to_owned())
}

pub fn pick_model(local_model: &str, installed: impl Fn(ModelId) -> bool) -> Option<ModelId> {
  if installed(ModelId::Turbo) {
    return Some(ModelId::Turbo);
  }
  ModelId::parse(Some(local_model)).ok().filter(|m| installed(*m))
}

pub fn installed_model(app_dir: &Path, local_model: &str) -> Option<ModelId> {
  pick_model(local_model, |m| {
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

struct Prepared {
  model: ModelId,
  engine: Engine,
  vad_model: PathBuf,
  language: String,
}

fn prepare<R: Runtime>(app: &AppHandle<R>, app_dir: &Path) -> Result<Prepared, String> {
  let settings = cloud::load_settings(app)?;
  let model = installed_model(app_dir, &settings.local_model)
    .ok_or("speech model not installed: install a Whisper model in Voice settings first")?;
  let lang = LangMode::parse(Some(&settings.language))?;
  let engine = Engine::load_with_threads(&pack::pack_dir(app_dir, model), model, lang, batch_threads())?;
  Ok(Prepared {
    model,
    engine,
    vad_model: vad_model_path(app)?,
    language: settings.language,
  })
}

pub fn run<R: Runtime>(app: &AppHandle<R>, id: &str, cancel: &AtomicBool) {
  let emit = |p: &Progress| {
    let _ = app.emit_to("main", PROGRESS_EVENT, p.clone());
  };
  let result = run_inner(app, id, cancel, &emit);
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
  apply_outcome(&mut meta, &result, store::has_transcript(&root, id));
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
    );
    let _ = store::write_meta(root, &meta);
  }
}

fn apply_outcome(meta: &mut RecordingMeta, result: &Result<(Outcome, (String, String)), String>, had_transcript: bool) {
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
  let p = prepare(app, &app_dir)?;
  let vad = |r: &mut WavReader, c: &AtomicBool| silero(&p.vad_model, r, c);
  let decode = |s: &[f32]| p.engine.transcribe(SAMPLE_RATE as i32, s);
  let io = Io {
    root: &root,
    id,
    cancel,
    emit,
    vad: &vad,
    decode: &decode,
  };
  let outcome = execute(&io)?;
  Ok((outcome, (p.model.code().to_owned(), p.language.clone())))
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
  fn nearby_segments_are_bridged_and_far_ones_are_not() {
    let merged = merge_windows(&[(s(0.0), s(2.0)), (s(3.0), s(5.0)), (s(6.6), s(8.0)), (s(8.1), s(9.0))]);
    assert_eq!(merged, vec![(s(0.0), s(5.0)), (s(6.6), s(9.0))]);
  }

  #[test]
  fn a_window_never_grows_past_28_seconds() {
    let ranges: Vec<(u64, u64)> = (0..10).map(|i| (s(i as f64 * 5.0), s(i as f64 * 5.0 + 4.0))).collect();
    let merged = merge_windows(&ranges);
    assert!(merged.len() > 1);
    assert!(merged.iter().all(|(a, b)| b - a <= MAX_WINDOW));
    assert_eq!(merged[0].0, 0);
    assert_eq!(merged.last().unwrap().1, s(49.0));
  }

  #[test]
  fn a_range_inside_an_overlong_window_is_absorbed() {
    assert_eq!(merge_windows(&[(0, s(50.0)), (s(10.0), s(20.0))]), vec![(0, s(50.0))]);
    assert_eq!(merge_windows(&[(0, s(50.0)), (s(10.0), s(50.0))]), vec![(0, s(50.0))]);
  }

  #[test]
  fn a_single_long_segment_stays_one_window_before_splitting() {
    assert_eq!(merge_windows(&[(0, s(50.0))]), vec![(0, s(50.0))]);
    assert!(merge_windows(&[]).is_empty());
  }

  #[test]
  fn long_audio_is_cut_at_the_quietest_spot_in_the_last_six_seconds() {
    let total = s(60.0) as usize;
    let mut buf = vec![5000i16; total];
    let quiet_at = s(25.0) as usize;
    buf[quiet_at..quiet_at + 2000].fill(0);
    let cuts = split_long(&buf);
    assert_eq!(cuts[0].0, 0);
    assert!(cuts[0].1 >= quiet_at && cuts[0].1 <= quiet_at + 2000, "{:?}", cuts[0]);
    assert!(cuts.iter().all(|(a, b)| b - a <= MAX_WINDOW as usize));
    assert_eq!(cuts.windows(2).filter(|w| w[0].1 != w[1].0).count(), 0);
    assert_eq!(cuts.last().unwrap().1, total);
  }

  #[test]
  fn audio_within_the_cap_is_not_split() {
    assert_eq!(split_long(&vec![1i16; s(28.0) as usize]), vec![(0, s(28.0) as usize)]);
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
  fn repetition_loops_are_dropped_but_short_repeats_are_kept() {
    assert!(is_hallucination("no no no no"));
    assert!(is_hallucination("I think so, I think so, I think so, I think so, okay"));
    assert!(is_hallucination("ну да ну да ну да ну да"));
    assert!(!is_hallucination("no no no"));
    assert!(!is_hallucination("one two three one two three one two"));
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
  fn the_turbo_model_is_preferred_then_the_configured_one_then_none() {
    assert_eq!(pick_model("small", |_| true), Some(ModelId::Turbo));
    assert_eq!(pick_model("small", |m| m == ModelId::Small), Some(ModelId::Small));
    assert_eq!(pick_model("small", |m| m == ModelId::Base), None);
    assert_eq!(pick_model("bogus", |_| false), None);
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
      assert!(samples.len() as u64 <= MAX_WINDOW);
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
    assert_eq!(execute(&io).unwrap(), Outcome::Done);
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
    assert_eq!(execute(&io).unwrap(), Outcome::Cancelled);
    assert!(store::read_transcript(tmp.path(), ID).is_empty());
    assert!(store::read_partial(tmp.path(), ID).is_empty());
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
    assert_eq!(execute(&io).unwrap(), Outcome::Cancelled);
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
    assert!(execute(&io).is_err());
    assert_eq!(store::read_transcript(tmp.path(), ID), vec![old_segment()]);
    assert!(store::read_partial(tmp.path(), ID).is_empty());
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
    assert_eq!(execute(&io).unwrap(), Outcome::Done);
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
    assert!(execute(&io).unwrap_err().contains("deleted"));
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
        assert_eq!(store::read_partial(tmp.path(), ID).len(), 20);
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
    execute(&io).unwrap();
    assert!(*seen.lock().unwrap() >= 30);
  }

  #[test]
  fn outcomes_map_to_statuses() {
    let base = RecordingMeta {
      id: ID.into(),
      title: "t".into(),
      started_at: 0,
      duration_ms: 0,
      status: Status::Transcribing,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
    };
    let mut m = base.clone();
    apply_outcome(&mut m, &Ok((Outcome::Done, ("turbo".into(), "auto".into()))), false);
    assert_eq!(
      (m.status, m.model.as_deref(), m.language.as_deref()),
      (Status::Done, Some("turbo"), Some("auto"))
    );
    let mut m = base.clone();
    apply_outcome(&mut m, &Ok((Outcome::Cancelled, (String::new(), String::new()))), false);
    assert_eq!(m.status, Status::Recorded);
    let mut m = base.clone();
    apply_outcome(&mut m, &Ok((Outcome::Cancelled, (String::new(), String::new()))), true);
    assert_eq!(m.status, Status::Done);
    let mut m = base.clone();
    apply_outcome(&mut m, &Err("boom".into()), true);
    assert_eq!((m.status, m.error.as_deref()), (Status::Done, Some("boom")));
    let mut m = base;
    apply_outcome(&mut m, &Err("boom".into()), false);
    assert_eq!((m.status, m.error.as_deref()), (Status::Failed, Some("boom")));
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
      .take(60 * 16_000)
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
    let vad = |r: &mut WavReader, c: &AtomicBool| silero(&vad_model, r, c);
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
    assert_eq!(execute(&io).unwrap(), Outcome::Done);
    let segs = store::read_transcript(tmp.path(), ID);
    for seg in segs.iter().take(4) {
      println!("[{} - {}] {:?}: {}", seg.start_ms, seg.end_ms, seg.speaker, seg.text);
    }
    assert!(!segs.is_empty());
  }
}
