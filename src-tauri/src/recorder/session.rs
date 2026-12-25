use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::capture::tap::TapTx;
use super::capture::{CaptureError, CaptureSession, Channel, ChunkSink, Levels};
use super::store::{self, MeetingEvent, MuteToggle, Note, RecordingMeta, Status};
use super::wav::{WavWriter, SAMPLE_RATE};

pub const MIN_FREE_BYTES: u64 = 1_000_000_000;
pub const STOP_FREE_BYTES: u64 = 200_000_000;
pub const DISK_FULL: &str = "Disk is full";
const GAP_TOLERANCE_SAMPLES: u64 = (SAMPLE_RATE / 10) as u64;
const SILENT_AFTER_MS: u64 = 8_000;
const SILENT_PEAK: f32 = 0.002;
const WAV_FLUSH_INTERVAL: Duration = Duration::from_secs(5);

pub type Starter = dyn Fn(ChunkSink) -> Result<Box<dyn CaptureSession>, CaptureError> + Send + Sync;

pub fn peak_of(samples: &[i16]) -> f32 {
  samples.iter().map(|s| f32::from(s.unsigned_abs())).fold(0.0, f32::max) / 32768.0
}

fn bump(slot: &AtomicU32, value: f32) {
  let mut cur = slot.load(Ordering::Relaxed);
  while f32::from_bits(cur) < value {
    match slot.compare_exchange_weak(cur, value.to_bits(), Ordering::Relaxed, Ordering::Relaxed) {
      Ok(_) => break,
      Err(actual) => cur = actual,
    }
  }
}

#[cfg(unix)]
pub fn free_bytes(path: &Path) -> u64 {
  use std::os::unix::ffi::OsStrExt;
  let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
    return u64::MAX;
  };
  let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
  if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
    return u64::MAX;
  }
  (s.f_bavail as u64).saturating_mul(s.f_frsize as u64)
}

#[cfg(not(unix))]
pub fn free_bytes(_path: &Path) -> u64 {
  u64::MAX
}

struct Track {
  writer: Option<WavWriter>,
  error: Option<String>,
  last_flush: Instant,
  flush_interval: Duration,
}

impl Track {
  fn new(writer: WavWriter) -> Self {
    Self {
      writer: Some(writer),
      error: None,
      last_flush: Instant::now(),
      flush_interval: WAV_FLUSH_INTERVAL,
    }
  }

  fn push(&mut self, t_ns: u64, samples: &[i16]) {
    let Some(w) = self.writer.as_mut() else {
      return;
    };
    let expected = (u128::from(t_ns) * u128::from(SAMPLE_RATE) / 1_000_000_000) as u64;
    let written = w.samples();
    let mut data = samples;
    let should_flush = self.last_flush.elapsed() >= self.flush_interval;
    let result = (|| {
      if expected > written + GAP_TOLERANCE_SAMPLES {
        w.write_silence(expected - written)?;
      } else if expected < written {
        let overlap = ((written - expected) as usize).min(data.len());
        data = &data[overlap..];
      }
      w.write(data)?;
      if should_flush {
        w.flush()?;
      }
      Ok::<(), std::io::Error>(())
    })();
    if should_flush && result.is_ok() {
      self.last_flush = Instant::now();
    }
    if let Err(e) = result {
      self.error = Some(e.to_string());
      self.writer = None;
    }
  }
}

struct Shared {
  mic: Mutex<Track>,
  system: Mutex<Track>,
  system_peak: AtomicU32,
  muted: AtomicBool,
  toggles: Mutex<Vec<(u64, bool)>>,
  tap: Option<TapTx>,
}

fn mute_mask(toggles: &[(u64, bool)], t_ns: u64, samples: &[i16]) -> Option<Vec<i16>> {
  let len_ns = samples.len() as u64 * 1_000_000_000 / u64::from(SAMPLE_RATE);
  let mut state = toggles
    .iter()
    .rev()
    .find(|(t, _)| *t <= t_ns)
    .is_some_and(|(_, muted)| *muted);
  let inside: Vec<&(u64, bool)> = toggles
    .iter()
    .filter(|(t, _)| *t > t_ns && *t < t_ns + len_ns)
    .collect();
  if !state && inside.is_empty() {
    return None;
  }
  let mut out = samples.to_vec();
  let mut from = 0usize;
  for (t, muted) in inside {
    let at = ((t - t_ns) * u64::from(SAMPLE_RATE) / 1_000_000_000) as usize;
    let at = at.min(out.len());
    if state {
      out[from..at].fill(0);
    }
    from = at;
    state = *muted;
  }
  if state {
    out[from..].fill(0);
  }
  Some(out)
}

impl Shared {
  fn quiet(&self) -> bool {
    f32::from_bits(self.system_peak.load(Ordering::Relaxed)) < SILENT_PEAK
  }

  fn sink(self: &Arc<Self>) -> ChunkSink {
    let shared = self.clone();
    Arc::new(move |channel, t_ns, samples| match channel {
      Channel::Mic => {
        let masked = {
          let mut track = shared.mic.lock().unwrap_or_else(|e| e.into_inner());
          let masked = mute_mask(&shared.toggles.lock().unwrap_or_else(|e| e.into_inner()), t_ns, samples);
          track.push(t_ns, masked.as_deref().unwrap_or(samples));
          masked
        };
        if let Some(tap) = &shared.tap {
          tap.try_push(Channel::Mic, t_ns, masked.as_deref().unwrap_or(samples));
        }
      }
      Channel::System => {
        bump(&shared.system_peak, peak_of(samples));
        {
          shared
            .system
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(t_ns, samples);
        }
        if let Some(tap) = &shared.tap {
          tap.try_push(Channel::System, t_ns, samples);
        }
      }
    })
  }
}

pub struct Session {
  root: PathBuf,
  meta: RecordingMeta,
  shared: Arc<Shared>,
  capture: Box<dyn CaptureSession>,
  started: Instant,
  toggles: Vec<MuteToggle>,
}

impl Session {
  #[cfg(test)]
  pub fn start(root: &Path, title: Option<String>, starter: &Starter, free: u64) -> Result<Self, String> {
    Self::start_with_tap(root, title, starter, free, None)
  }

  pub fn start_with_tap(
    root: &Path,
    title: Option<String>,
    starter: &Starter,
    free: u64,
    tap: Option<TapTx>,
  ) -> Result<Self, String> {
    if free < MIN_FREE_BYTES {
      return Err("not enough free disk space to record (at least 1 GB is needed)".to_owned());
    }
    let id = store::new_id()?;
    let now = chrono::Local::now();
    let title = title
      .map(|t| t.trim().to_owned())
      .filter(|t| !t.is_empty())
      .unwrap_or_else(|| format!("Meeting {}", now.format("%Y-%m-%d %H:%M")));
    let meta = RecordingMeta {
      id: id.clone(),
      title,
      started_at: now.timestamp_millis(),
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
    store::write_meta(root, &meta)?;
    let dir = store::dir(root, &id)?;
    let abort = |e: String| {
      let _ = std::fs::remove_dir_all(&dir);
      e
    };
    let open = |name: &str| WavWriter::create(&dir.join(name)).map_err(|e| e.to_string());
    let mic = open(store::MIC_FILE).map_err(abort)?;
    let system = open(store::SYSTEM_FILE).map_err(abort)?;
    let shared = Arc::new(Shared {
      mic: Mutex::new(Track::new(mic)),
      system: Mutex::new(Track::new(system)),
      system_peak: AtomicU32::new(0),
      muted: AtomicBool::new(false),
      toggles: Mutex::new(Vec::new()),
      tap,
    });
    let started = Instant::now();
    let capture = starter(shared.sink()).map_err(|e| abort(e.to_string()))?;
    if let Err(e) = store::append_event(
      root,
      &meta.id,
      &MeetingEvent::MeetingStarted {
        ts_ms: meta.started_at,
        title: meta.title.clone(),
      },
    ) {
      log::warn!("[recorder] cannot log meeting_started event: {e}");
    }
    Ok(Self {
      root: root.to_owned(),
      meta,
      shared,
      capture,
      started,
      toggles: Vec::new(),
    })
  }

  pub fn id(&self) -> &str {
    &self.meta.id
  }

  pub fn root(&self) -> &Path {
    &self.root
  }

  pub fn elapsed_ms(&self) -> u64 {
    self.started.elapsed().as_millis() as u64
  }

  pub fn muted(&self) -> bool {
    self.shared.muted.load(Ordering::SeqCst)
  }

  pub fn set_muted(&mut self, muted: bool) {
    if self.muted() == muted {
      return;
    }
    let t_ns = self.started.elapsed().as_nanos() as u64;
    let toggle = MuteToggle {
      t_ms: t_ns / 1_000_000,
      muted,
    };
    let record = |this: &Self| {
      if let Err(e) = store::append_mute_toggle(&this.root, &this.meta.id, &toggle) {
        log::warn!("[recorder] cannot log the mute change: {e}");
      }
    };
    if muted {
      self.apply_mute(t_ns, true);
      record(self);
    } else {
      record(self);
      self.apply_mute(t_ns, false);
    }
    self.toggles.push(toggle);
  }

  fn apply_mute(&self, t_ns: u64, muted: bool) {
    self
      .shared
      .toggles
      .lock()
      .unwrap_or_else(|e| e.into_inner())
      .push((t_ns, muted));
    self.shared.muted.store(muted, Ordering::SeqCst);
  }

  pub fn add_note(&self, text: &str, tag: Option<&str>) -> Result<Note, String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > store::NOTE_MAX_CHARS {
      return Err(format!("a note must be 1 to {} characters", store::NOTE_MAX_CHARS));
    }
    if tag.is_some_and(|t| !store::NOTE_TAGS.contains(&t)) {
      return Err("unknown note tag".to_owned());
    }
    let note = Note {
      t_ms: self.elapsed_ms(),
      text: text.to_owned(),
      tag: tag.map(str::to_owned),
    };
    store::append_note(&self.root, &self.meta.id, &note)?;
    if let Err(e) = store::append_event(
      &self.root,
      &self.meta.id,
      &MeetingEvent::Note {
        ts_ms: chrono::Local::now().timestamp_millis(),
        t_ms: note.t_ms,
        tag: note.tag.clone(),
        text: note.text.clone(),
      },
    ) {
      log::warn!("[recorder] cannot log note event: {e}");
    }
    Ok(note)
  }

  pub fn levels(&self) -> Levels {
    self.capture.levels()
  }

  pub fn system_silent(&self) -> bool {
    self.elapsed_ms() > SILENT_AFTER_MS && self.shared.quiet()
  }

  pub fn track_error(&self) -> Option<String> {
    let first = |m: &Mutex<Track>| m.lock().unwrap_or_else(|e| e.into_inner()).error.clone();
    first(&self.shared.mic).or_else(|| first(&self.shared.system))
  }

  #[cfg(test)]
  pub fn stop(self) -> Result<RecordingMeta, String> {
    self.stop_with(None)
  }

  pub fn stop_with(self, extra_error: Option<&str>) -> Result<RecordingMeta, String> {
    let silent = self.system_silent();
    let Self {
      root,
      mut meta,
      shared,
      capture,
      started: _,
      toggles,
    } = self;
    capture.stop();
    let mut mic = shared.mic.lock().unwrap_or_else(|e| e.into_inner());
    let mut system = shared.system.lock().unwrap_or_else(|e| e.into_inner());
    let longest = [&mic, &system]
      .iter()
      .filter_map(|t| t.writer.as_ref().map(WavWriter::samples))
      .max()
      .unwrap_or(0);
    let mut errors: Vec<String> = extra_error.map(str::to_owned).into_iter().collect();
    errors.extend([&mic.error, &system.error].into_iter().flatten().cloned());
    for track in [&mut *mic, &mut *system] {
      if let Some(mut w) = track.writer.take() {
        let pad = longest.saturating_sub(w.samples());
        if let Err(e) = w.write_silence(pad).and_then(|_| w.finalize().map(|_| ())) {
          errors.push(e.to_string());
        }
      }
    }
    let ended_at = chrono::Local::now().timestamp_millis();
    meta.ended_at = Some(ended_at);
    meta.duration_ms = longest * 1000 / u64::from(SAMPLE_RATE);
    meta.muted_ranges = store::muted_ranges(&toggles, meta.duration_ms);
    meta.status = Status::Recorded;
    meta.system_silent = silent;
    meta.error = errors.first().cloned();
    store::write_meta(&root, &meta)?;
    if let Err(e) = store::append_event(
      &root,
      &meta.id,
      &MeetingEvent::MeetingEnded {
        ts_ms: ended_at,
        duration_ms: meta.duration_ms,
        error: meta.error.clone(),
      },
    ) {
      log::warn!("[recorder] cannot log meeting_ended event: {e}");
    }
    Ok(meta)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::recorder::wav::WavReader;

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

  type Slot = Arc<Mutex<Option<ChunkSink>>>;

  fn fake_starter(slot: &Slot) -> impl Fn(ChunkSink) -> Result<Box<dyn CaptureSession>, CaptureError> + Send + Sync {
    let slot = slot.clone();
    move |sink| {
      *slot.lock().unwrap() = Some(sink);
      Ok(Box::new(Fake))
    }
  }

  const GB: u64 = 10_000_000_000;

  fn ns(samples: u64) -> u64 {
    samples * 1_000_000_000 / u64::from(SAMPLE_RATE)
  }

  fn start(tmp: &Path) -> (Session, ChunkSink) {
    let slot: Slot = Arc::default();
    let s = Session::start(tmp, Some(" Standup ".into()), &fake_starter(&slot), GB).unwrap();
    let sink = slot.lock().unwrap().clone().unwrap();
    (s, sink)
  }

  fn read(root: &Path, id: &str, file: &str) -> Vec<i16> {
    let mut r = WavReader::open(&root.join(id).join(file)).unwrap();
    r.read(0, r.samples()).unwrap()
  }

  #[test]
  fn start_refuses_low_disk_and_creates_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let slot: Slot = Arc::default();
    let err = Session::start(tmp.path(), None, &fake_starter(&slot), MIN_FREE_BYTES - 1)
      .err()
      .unwrap();
    assert!(err.contains("free disk"));
    assert!(slot.lock().unwrap().is_none());
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
  }

  #[test]
  fn a_failing_capture_leaves_no_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let starter = |_sink: ChunkSink| -> Result<Box<dyn CaptureSession>, CaptureError> {
      Err(CaptureError::Permission("denied".into()))
    };
    let err = Session::start(tmp.path(), None, &starter, GB).err().unwrap();
    assert_eq!(err, "denied");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
  }

  #[test]
  fn contiguous_chunks_are_written_as_is_and_meta_is_recording() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, sink) = start(tmp.path());
    sink(Channel::Mic, 0, &[1; 1600]);
    sink(Channel::Mic, ns(1600), &[2; 1600]);
    let id = s.id().to_owned();
    assert_eq!(store::read_meta(tmp.path(), &id).unwrap().status, Status::Recording);
    assert_eq!(store::read_meta(tmp.path(), &id).unwrap().title, "Standup");
    let meta = s.stop().unwrap();
    assert_eq!(meta.status, Status::Recorded);
    let mic = read(tmp.path(), &id, store::MIC_FILE);
    assert_eq!(mic.len(), 3200);
    assert_eq!(mic[1599], 1);
    assert_eq!(mic[1600], 2);
  }

  #[test]
  fn a_gap_over_100ms_is_padded_with_silence_and_a_small_one_is_not() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, sink) = start(tmp.path());
    sink(Channel::Mic, 0, &[1; 1000]);
    sink(Channel::Mic, ns(1000 + 1000), &[2; 500]);
    sink(Channel::Mic, ns(1500 + 8000), &[3; 500]);
    let id = s.id().to_owned();
    s.stop().unwrap();
    let mic = read(tmp.path(), &id, store::MIC_FILE);
    assert_eq!(mic.len(), 10_000);
    assert_eq!(mic[1000], 2);
    assert!(mic[1500..9500].iter().all(|&v| v == 0));
    assert_eq!(mic[9500], 3);
  }

  #[test]
  fn overlaps_are_trimmed_and_fully_covered_chunks_are_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, sink) = start(tmp.path());
    sink(Channel::System, 0, &[1; 1000]);
    sink(
      Channel::System,
      ns(900),
      &(0..300).map(|i| 10 + i as i16).collect::<Vec<_>>(),
    );
    sink(Channel::System, ns(1100), &[99; 100]);
    let id = s.id().to_owned();
    s.stop().unwrap();
    let sys = read(tmp.path(), &id, store::SYSTEM_FILE);
    assert_eq!(sys.len(), 1200);
    assert_eq!(sys[1000], 110);
    assert_eq!(sys[1199], 309);
  }

  #[test]
  fn both_channels_end_up_on_one_timeline_of_equal_length() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, sink) = start(tmp.path());
    sink(Channel::Mic, 0, &[1; 16_000]);
    sink(Channel::System, ns(8000), &[5; 8000]);
    let id = s.id().to_owned();
    let meta = s.stop().unwrap();
    assert_eq!(meta.duration_ms, 1000);
    let mic = read(tmp.path(), &id, store::MIC_FILE);
    let sys = read(tmp.path(), &id, store::SYSTEM_FILE);
    assert_eq!(mic.len(), 16_000);
    assert_eq!(sys.len(), 16_000);
    assert!(sys[..8000].iter().all(|&v| v == 0));
    assert!(sys[8000..].iter().all(|&v| v == 5));
  }

  #[test]
  fn the_shorter_channel_is_padded_at_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, sink) = start(tmp.path());
    sink(Channel::Mic, 0, &[1; 4000]);
    let id = s.id().to_owned();
    s.stop().unwrap();
    assert_eq!(read(tmp.path(), &id, store::SYSTEM_FILE).len(), 4000);
  }

  #[test]
  fn system_silent_needs_a_long_enough_quiet_recording() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, sink) = start(tmp.path());
    sink(Channel::System, 0, &[10; 100]);
    assert!(!s.system_silent());
    assert!(!s.stop().unwrap().system_silent);
  }

  #[test]
  fn system_silent_is_false_when_system_peak_reached_threshold_even_if_tap_is_inactive() {
    struct InactiveTap;
    impl CaptureSession for InactiveTap {
      fn levels(&self) -> Levels {
        Levels::default()
      }
      fn system_active(&self) -> bool {
        false
      }
      fn stop(self: Box<Self>) {}
    }

    let tmp = tempfile::tempdir().unwrap();
    let slot: Slot = Arc::default();
    let starter = {
      let slot = slot.clone();
      move |sink: ChunkSink| -> Result<Box<dyn CaptureSession>, CaptureError> {
        *slot.lock().unwrap() = Some(sink);
        Ok(Box::new(InactiveTap))
      }
    };
    let mut s = Session::start(tmp.path(), None, &starter, GB).unwrap();
    let sink = slot.lock().unwrap().clone().unwrap();
    s.started = Instant::now() - std::time::Duration::from_millis(SILENT_AFTER_MS + 1000);
    assert!(s.system_silent());

    sink(Channel::System, 0, &[2000; 160]);
    assert!(!s.system_silent());
    assert!(!s.stop().unwrap().system_silent);
  }

  #[test]
  fn the_first_write_error_is_exposed_while_recording() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, _sink) = start(tmp.path());
    assert_eq!(s.track_error(), None);
    s.shared.system.lock().unwrap().error = Some("disk write failed".into());
    assert_eq!(s.track_error().as_deref(), Some("disk write failed"));
    assert_eq!(s.stop().unwrap().error.as_deref(), Some("disk write failed"));
  }

  #[test]
  fn an_extra_stop_error_comes_first_in_meta() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, _sink) = start(tmp.path());
    let meta = s.stop_with(Some(DISK_FULL)).unwrap();
    assert_eq!(meta.error.as_deref(), Some(DISK_FULL));
    assert_eq!(meta.status, Status::Recorded);
  }

  #[test]
  fn a_muted_mic_is_zeroed_before_the_wav_and_others_are_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut s, sink) = start(tmp.path());
    sink(Channel::Mic, 0, &[7; 1600]);
    s.set_muted(true);
    assert!(s.muted());
    sink(Channel::Mic, ns(1600), &[8; 1600]);
    sink(Channel::System, 0, &[9; 3200]);
    std::thread::sleep(std::time::Duration::from_millis(10));
    s.set_muted(false);
    sink(Channel::Mic, ns(3200), &[6; 1600]);
    let id = s.id().to_owned();
    let meta = s.stop().unwrap();
    let mic = read(tmp.path(), &id, store::MIC_FILE);
    assert_eq!(mic.len(), 4800);
    assert!(mic[..1600].iter().all(|&v| v == 7));
    assert!(mic[1600..3200].iter().all(|&v| v == 0));
    assert!(mic[3200..].iter().all(|&v| v == 6));
    assert!(read(tmp.path(), &id, store::SYSTEM_FILE)[..3200]
      .iter()
      .all(|&v| v == 9));
    assert_eq!(meta.muted_ranges.len(), 1);
    assert!(meta.muted_ranges[0].end_ms >= meta.muted_ranges[0].start_ms);
    assert_eq!(
      store::read_meta(tmp.path(), &id).unwrap().muted_ranges,
      meta.muted_ranges
    );
    let log = std::fs::read_to_string(tmp.path().join(&id).join("muted.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 2);
  }

  #[test]
  fn chunks_captured_while_muted_are_zeroed_even_when_pumped_after_unmute() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, sink) = start(tmp.path());
    s.shared
      .toggles
      .lock()
      .unwrap()
      .extend([(ns(1600), true), (ns(3200), false)]);
    sink(Channel::Mic, 0, &[1; 1600]);
    sink(Channel::Mic, ns(1600), &[2; 1600]);
    sink(Channel::Mic, ns(3200), &[3; 1600]);
    assert!(!s.muted());
    let id = s.id().to_owned();
    s.stop().unwrap();
    let mic = read(tmp.path(), &id, store::MIC_FILE);
    assert!(mic[..1600].iter().all(|&v| v == 1));
    assert!(mic[1600..3200].iter().all(|&v| v == 0));
    assert!(mic[3200..].iter().all(|&v| v == 3));
  }

  #[test]
  fn a_chunk_straddling_a_toggle_is_zeroed_from_the_toggle_sample() {
    let toggles = [(ns(800), true), (ns(1200), false)];
    let out = mute_mask(&toggles, 0, &[5; 1600]).unwrap();
    assert!(out[..800].iter().all(|&v| v == 5));
    assert!(out[800..1200].iter().all(|&v| v == 0));
    assert!(out[1200..].iter().all(|&v| v == 5));
    assert!(mute_mask(&toggles, ns(1200), &[5; 100]).is_none());
    assert!(mute_mask(&[], 0, &[5; 100]).is_none());
  }

  #[test]
  fn muting_still_takes_effect_when_the_log_cannot_be_written() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut s, sink) = start(tmp.path());
    let id = s.id().to_owned();
    std::fs::remove_dir_all(tmp.path().join(&id)).unwrap();
    s.set_muted(true);
    assert!(s.muted());
    std::thread::sleep(std::time::Duration::from_millis(5));
    sink(Channel::Mic, ns(16_000), &[9; 1600]);
    assert!(s.shared.mic.lock().unwrap().writer.is_some());
    s.set_muted(false);
    assert!(!s.muted());
  }

  #[test]
  fn muting_twice_logs_once_and_an_open_range_closes_at_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut s, sink) = start(tmp.path());
    sink(Channel::Mic, 0, &[1; 16_000]);
    std::thread::sleep(std::time::Duration::from_millis(20));
    s.set_muted(true);
    s.set_muted(true);
    sink(Channel::Mic, ns(16_000), &[1; 16_000]);
    let id = s.id().to_owned();
    let meta = s.stop().unwrap();
    assert_eq!(
      std::fs::read_to_string(tmp.path().join(&id).join("muted.jsonl"))
        .unwrap()
        .lines()
        .count(),
      1
    );
    assert_eq!(meta.muted_ranges.len(), 1);
    assert_eq!(meta.muted_ranges[0].end_ms, meta.duration_ms);
  }

  #[test]
  fn notes_are_validated_trimmed_and_stored_with_the_session_clock() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, _sink) = start(tmp.path());
    let id = s.id().to_owned();
    let note = s.add_note("  ask about budget  ", Some("task")).unwrap();
    assert_eq!(
      (note.text.as_str(), note.tag.as_deref()),
      ("ask about budget", Some("task"))
    );
    assert!(s.add_note("   ", None).is_err());
    assert!(s.add_note(&"x".repeat(2001), None).is_err());
    assert!(s.add_note(&"x".repeat(2000), None).is_ok());
    assert!(s.add_note("a", Some("bogus")).is_err());
    std::thread::sleep(std::time::Duration::from_millis(15));
    let later = s.add_note("later", None).unwrap();
    assert!(later.t_ms >= note.t_ms + 10);
    let stored = store::read_notes(tmp.path(), &id);
    assert_eq!(stored.len(), 3);
    assert_eq!(stored[0], note);
  }

  #[test]
  fn peak_is_normalised() {
    assert_eq!(peak_of(&[]), 0.0);
    assert!((peak_of(&[0, -16384, 100]) - 0.5).abs() < 1e-6);
    assert_eq!(peak_of(&[i16::MIN]), 1.0);
  }

  #[test]
  fn stop_sets_ended_at_and_logs_lifecycle_and_note_events() {
    let tmp = tempfile::tempdir().unwrap();
    let (s, sink) = start(tmp.path());
    let id = s.id().to_owned();
    assert_eq!(store::read_meta(tmp.path(), &id).unwrap().ended_at, None);
    sink(Channel::Mic, 0, &[1; 16_000]);
    s.add_note("Decision reached", Some("decision")).unwrap();
    let meta = s.stop().unwrap();
    assert!(meta.ended_at.is_some_and(|end| end >= meta.started_at));
    assert_eq!(store::read_meta(tmp.path(), &id).unwrap().ended_at, meta.ended_at);

    let events = store::read_events(tmp.path(), &id);
    assert_eq!(events.len(), 3);
    assert!(matches!(
      &events[0],
      MeetingEvent::MeetingStarted { title, .. } if title == "Standup"
    ));
    assert!(matches!(
      &events[1],
      MeetingEvent::Note { tag, text, .. } if tag.as_deref() == Some("decision") && text == "Decision reached"
    ));
    assert!(matches!(
      &events[2],
      MeetingEvent::MeetingEnded { duration_ms: 1000, error: None, .. }
    ));
  }

  #[test]
  fn track_periodically_flushes_buffered_audio_to_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("periodic.wav");
    let mut track = Track::new(WavWriter::create(&path).unwrap());
    track.flush_interval = Duration::from_millis(10);
    track.push(0, &[42; 160]);
    std::thread::sleep(Duration::from_millis(15));
    track.push(ns(160), &[42; 160]);
    assert_eq!(
      std::fs::metadata(&path).unwrap().len(),
      crate::recorder::wav::HEADER_LEN + 320 * 2
    );
  }
}
