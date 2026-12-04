use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::capture::{CaptureError, CaptureSession, Channel, ChunkSink, Levels};
use super::store::{self, RecordingMeta, Status};
use super::wav::{WavWriter, SAMPLE_RATE};

pub const MIN_FREE_BYTES: u64 = 1_000_000_000;
pub const STOP_FREE_BYTES: u64 = 200_000_000;
pub const DISK_FULL: &str = "Disk is full";
const GAP_TOLERANCE_SAMPLES: u64 = (SAMPLE_RATE / 10) as u64;
const SILENT_AFTER_MS: u64 = 8_000;
const SILENT_PEAK: f32 = 0.002;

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
}

impl Track {
  fn push(&mut self, t_ns: u64, samples: &[i16]) {
    let Some(w) = self.writer.as_mut() else {
      return;
    };
    let expected = (u128::from(t_ns) * u128::from(SAMPLE_RATE) / 1_000_000_000) as u64;
    let written = w.samples();
    let mut data = samples;
    let result = (|| {
      if expected > written + GAP_TOLERANCE_SAMPLES {
        w.write_silence(expected - written)?;
      } else if expected < written {
        let overlap = ((written - expected) as usize).min(data.len());
        data = &data[overlap..];
      }
      w.write(data)
    })();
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
}

impl Shared {
  fn quiet(&self) -> bool {
    f32::from_bits(self.system_peak.load(Ordering::Relaxed)) < SILENT_PEAK
  }

  fn sink(self: &Arc<Self>) -> ChunkSink {
    let shared = self.clone();
    Arc::new(move |channel, t_ns, samples| match channel {
      Channel::Mic => shared.mic.lock().unwrap_or_else(|e| e.into_inner()).push(t_ns, samples),
      Channel::System => {
        bump(&shared.system_peak, peak_of(samples));
        shared
          .system
          .lock()
          .unwrap_or_else(|e| e.into_inner())
          .push(t_ns, samples);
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
}

impl Session {
  pub fn start(root: &Path, title: Option<String>, starter: &Starter, free: u64) -> Result<Self, String> {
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
      duration_ms: 0,
      status: Status::Recording,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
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
      mic: Mutex::new(Track {
        writer: Some(mic),
        error: None,
      }),
      system: Mutex::new(Track {
        writer: Some(system),
        error: None,
      }),
      system_peak: AtomicU32::new(0),
    });
    let started = Instant::now();
    let capture = starter(shared.sink()).map_err(|e| abort(e.to_string()))?;
    Ok(Self {
      root: root.to_owned(),
      meta,
      shared,
      capture,
      started,
    })
  }

  pub fn id(&self) -> &str {
    &self.meta.id
  }

  pub fn elapsed_ms(&self) -> u64 {
    self.started.elapsed().as_millis() as u64
  }

  pub fn levels(&self) -> Levels {
    self.capture.levels()
  }

  pub fn system_silent(&self) -> bool {
    self.elapsed_ms() > SILENT_AFTER_MS && (!self.capture.system_active() || self.shared.quiet())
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
    meta.duration_ms = longest * 1000 / u64::from(SAMPLE_RATE);
    meta.status = Status::Recorded;
    meta.system_silent = silent;
    meta.error = errors.first().cloned();
    store::write_meta(&root, &meta)?;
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
  fn peak_is_normalised() {
    assert_eq!(peak_of(&[]), 0.0);
    assert!((peak_of(&[0, -16384, 100]) - 0.5).abs() < 1e-6);
    assert_eq!(peak_of(&[i16::MIN]), 1.0);
  }
}
