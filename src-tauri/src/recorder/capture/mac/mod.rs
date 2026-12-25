mod mic;
mod tap;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::clock::Clock;
use super::meter::Meter;
use super::pipeline::{lane, LaneTx, Stage};
use super::{CaptureError, CaptureSession, Channel, ChunkSink, Levels};

const LANE_CAPACITY: usize = 48_000 * 10;
const PUMP_INTERVAL: Duration = Duration::from_millis(10);
const HEALTH_INTERVAL: Duration = Duration::from_millis(500);
const MIC_RETRY: Duration = Duration::from_secs(1);
const TAP_BACKOFF_BASE: Duration = Duration::from_secs(3);
const TAP_BACKOFF_CAP: Duration = Duration::from_secs(60);
const TAP_MAX_FAILURES: u32 = 5;
const TAP_SILENT_GRACE: Duration = Duration::from_secs(10);
const UNAVAILABLE_MESSAGE: &str = "Microphone and system audio are unavailable. Allow TMGR in System Settings > Privacy & Security > Microphone / Audio Recording.";

fn tap_backoff(failures: u32) -> Option<Duration> {
  if failures >= TAP_MAX_FAILURES {
    return None;
  }
  let factor = 1u32 << failures.saturating_sub(1).min(16);
  Some((TAP_BACKOFF_BASE * factor).min(TAP_BACKOFF_CAP))
}

#[derive(Debug, PartialEq, Eq)]
enum StartPlan {
  Both,
  MicOnly,
  SystemOnly,
  Unavailable,
}

fn start_plan(mic_ok: bool, tap_ok: bool) -> StartPlan {
  match (mic_ok, tap_ok) {
    (true, true) => StartPlan::Both,
    (true, false) => StartPlan::MicOnly,
    (false, true) => StartPlan::SystemOnly,
    (false, false) => StartPlan::Unavailable,
  }
}

pub fn system_audio_supported() -> bool {
  tap::supported()
}

#[repr(C)]
struct MachTimebaseInfo {
  numer: u32,
  denom: u32,
}

extern "C" {
  fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
  fn mach_absolute_time() -> u64;
}

pub(super) fn timebase_pair() -> (u32, u32) {
  static BASE: OnceLock<(u32, u32)> = OnceLock::new();
  *BASE.get_or_init(|| {
    let mut info = MachTimebaseInfo { numer: 0, denom: 0 };
    unsafe { mach_timebase_info(&mut info) };
    (info.numer, info.denom)
  })
}

pub(super) fn host_now_ns() -> u64 {
  let (numer, denom) = timebase_pair();
  super::clock::ticks_to_ns(unsafe { mach_absolute_time() }, numer, denom)
}

struct MacSession {
  stop: Arc<AtomicBool>,
  worker: Option<JoinHandle<()>>,
  mic: Arc<Meter>,
  system: Arc<Meter>,
  started: Instant,
}

impl CaptureSession for MacSession {
  fn levels(&self) -> Levels {
    let now = self.started.elapsed().as_nanos() as u64;
    Levels {
      mic: self.mic.level(now),
      system: self.system.level(now),
    }
  }

  fn system_active(&self) -> bool {
    self.system.active(self.started.elapsed().as_nanos() as u64)
  }

  fn stop(mut self: Box<Self>) {
    self.stop.store(true, Ordering::Release);
    if let Some(worker) = self.worker.take() {
      let _ = worker.join();
    }
  }
}

pub fn start(sink: ChunkSink) -> Result<Box<dyn CaptureSession>, CaptureError> {
  let stop = Arc::new(AtomicBool::new(false));
  let mic = Arc::new(Meter::default());
  let system = Arc::new(Meter::default());
  let started = Instant::now();
  let clock = Clock::new(host_now_ns());
  let (ready_tx, ready_rx) = sync_channel(1);
  let worker = {
    let (stop, mic, system) = (stop.clone(), mic.clone(), system.clone());
    std::thread::Builder::new()
      .name("recorder-capture".to_owned())
      .spawn(move || run(sink, clock, started, stop, mic, system, ready_tx))
      .map_err(|e| CaptureError::Device(format!("cannot start capture thread: {e}")))?
  };
  match ready_rx.recv_timeout(Duration::from_secs(15)) {
    Ok(Ok(())) => Ok(Box::new(MacSession {
      stop,
      worker: Some(worker),
      mic,
      system,
      started,
    })),
    Ok(Err(e)) => {
      let _ = worker.join();
      Err(e)
    }
    Err(_) => {
      stop.store(true, Ordering::Release);
      let _ = worker.join();
      Err(CaptureError::Device("audio capture did not start in time".to_owned()))
    }
  }
}

fn fresh_lane(stage: &mut Stage, sink: &ChunkSink, started: Instant) -> LaneTx {
  stage.pump(&**sink, started.elapsed().as_nanos() as u64);
  let (tx, rx) = lane(LANE_CAPACITY);
  stage.replace_rx(rx);
  tx
}

fn run(
  sink: ChunkSink,
  clock: Clock,
  started: Instant,
  stop: Arc<AtomicBool>,
  mic_meter: Arc<Meter>,
  system_meter: Arc<Meter>,
  ready: SyncSender<Result<(), CaptureError>>,
) {
  let mut mic_stage = Stage::new(Channel::Mic, lane(1).1, mic_meter);
  let mut system_stage = Stage::new(Channel::System, lane(1).1, system_meter);

  let tx = fresh_lane(&mut mic_stage, &sink, started);
  let mut mic = match mic::MicCapture::start(clock, tx) {
    Ok(m) => Some(m),
    Err(e) => {
      log::warn!("[recorder] microphone unavailable: {e}");
      None
    }
  };

  let tap_supported = tap::supported();
  let mut tap: Option<tap::TapCapture> = None;
  let mut tap_failures: u32 = 0;
  let mut tap_gave_up = !tap_supported;
  let mut tap_confirmed = false;
  let mut tap_built_at = Instant::now();
  let mut tap_retry_at = Instant::now();
  if tap_supported {
    let tx = fresh_lane(&mut system_stage, &sink, started);
    match tap::TapCapture::start(clock, tx) {
      Ok(t) => {
        tap = Some(t);
        tap_built_at = Instant::now();
      }
      Err(e) => {
        log::warn!("[recorder] system audio unavailable: {e}");
        tap_failures = 1;
        match tap_backoff(tap_failures) {
          Some(d) => tap_retry_at = Instant::now() + d,
          None => tap_gave_up = true,
        }
      }
    }
  }
  if start_plan(mic.is_some(), tap.is_some()) == StartPlan::Unavailable {
    let _ = ready.send(Err(CaptureError::Permission(UNAVAILABLE_MESSAGE.to_owned())));
    return;
  }
  let _ = ready.send(Ok(()));

  let mut last_health = Instant::now();
  let mut mic_retry_at = Instant::now();
  while !stop.load(Ordering::Acquire) {
    let now_ns = started.elapsed().as_nanos() as u64;
    mic_stage.pump(&*sink, now_ns);
    system_stage.pump(&*sink, now_ns);
    std::thread::sleep(PUMP_INTERVAL);
    if last_health.elapsed() < HEALTH_INTERVAL {
      continue;
    }
    last_health = Instant::now();

    let mic_bad = mic.as_ref().is_none_or(|m| m.needs_restart());
    if mic_bad && Instant::now() >= mic_retry_at {
      mic = None;
      let tx = fresh_lane(&mut mic_stage, &sink, started);
      match mic::MicCapture::start(clock, tx) {
        Ok(m) => {
          log::info!("[recorder] microphone stream restarted");
          mic = Some(m);
        }
        Err(e) => log::warn!("[recorder] microphone restart failed: {e}"),
      }
      mic_retry_at = Instant::now() + MIC_RETRY;
    }

    if !tap_gave_up {
      if let Some(t) = tap.as_ref() {
        if !tap_confirmed && t.has_audio() {
          tap_confirmed = true;
          tap_failures = 0;
        }
      }
      let changed = tap.as_ref().is_some_and(|t| t.output_changed());
      let rate_changed = tap.as_ref().is_some_and(|t| t.rate_changed());
      let stale = tap.as_ref().is_some_and(|t| t.stale());
      let silent = tap.is_some() && !tap_confirmed && tap_built_at.elapsed() >= TAP_SILENT_GRACE;
      if silent {
        tap_failures += 1;
        tap = None;
        match tap_backoff(tap_failures) {
          Some(d) => tap_retry_at = Instant::now() + d,
          None => {
            tap_gave_up = true;
            log::warn!("[recorder] system audio tap stayed silent, giving up");
          }
        }
      } else if (tap.is_none() && Instant::now() >= tap_retry_at) || changed || rate_changed || stale {
        if rate_changed {
          log::info!("[recorder] system audio sample rate changed, rebuilding tap");
        }
        tap = None;
        let tx = fresh_lane(&mut system_stage, &sink, started);
        match tap::TapCapture::start(clock, tx) {
          Ok(t) => {
            log::info!("[recorder] system audio tap rebuilt");
            tap = Some(t);
            tap_built_at = Instant::now();
            tap_confirmed = false;
          }
          Err(e) => {
            log::warn!("[recorder] system audio rebuild failed: {e}");
            tap_failures += 1;
            match tap_backoff(tap_failures) {
              Some(d) => tap_retry_at = Instant::now() + d,
              None => {
                tap_gave_up = true;
                log::warn!("[recorder] system audio rebuild failed repeatedly, giving up");
              }
            }
          }
        }
      }
    }
  }

  drop(mic);
  drop(tap);
  let now_ns = started.elapsed().as_nanos() as u64;
  mic_stage.pump(&*sink, now_ns);
  system_stage.pump(&*sink, now_ns);
  let dropped = mic_stage.dropped() + system_stage.dropped();
  if dropped > 0 {
    log::warn!("[recorder] capture overflow, dropped {dropped} chunks");
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Mutex;

  type Seen = (usize, usize, u64, u64, i16);

  #[test]
  fn backoff_grows_caps_and_gives_up() {
    let secs: Vec<_> = (1..=4).map(|f| tap_backoff(f).unwrap().as_secs()).collect();
    assert_eq!(secs, [3, 6, 12, 24]);
    assert_eq!(tap_backoff(5), None);
    assert_eq!(tap_backoff(50), None);
    assert!(tap_backoff(0).unwrap() <= TAP_BACKOFF_CAP);
  }

  #[test]
  fn start_plan_covers_all_combinations() {
    assert_eq!(start_plan(true, true), StartPlan::Both);
    assert_eq!(start_plan(true, false), StartPlan::MicOnly);
    assert_eq!(start_plan(false, true), StartPlan::SystemOnly);
    assert_eq!(start_plan(false, false), StartPlan::Unavailable);
  }

  #[test]
  fn host_clock_is_monotonic() {
    let a = host_now_ns();
    std::thread::sleep(Duration::from_millis(5));
    let b = host_now_ns();
    assert!(b > a);
    assert!(b - a >= 4_000_000);
  }

  fn tap_only_probe() {
    let clock = Clock::new(host_now_ns());
    let (tx, rx) = lane(LANE_CAPACITY);
    let meter = Arc::new(Meter::default());
    let mut stage = Stage::new(Channel::System, rx, meter.clone());
    let tap = match tap::TapCapture::start(clock, tx) {
      Ok(t) => t,
      Err(e) => {
        println!("tap-only start failed: {e:?}");
        return;
      }
    };
    let started = Instant::now();
    let seen = Mutex::new((0usize, 0usize, 0i16));
    let sink = |_: Channel, _: u64, s: &[i16]| {
      let mut g = seen.lock().unwrap();
      g.0 += 1;
      g.1 += s.len();
      g.2 = g.2.max(s.iter().map(|v| v.saturating_abs()).max().unwrap_or(0));
    };
    while started.elapsed() < Duration::from_secs(3) {
      stage.pump(&sink, started.elapsed().as_nanos() as u64);
      std::thread::sleep(Duration::from_millis(10));
    }
    let (chunks, samples, max_abs) = *seen.lock().unwrap();
    println!(
      "tap-only: chunks={chunks} samples={samples} max_abs_i16={max_abs} needs_restart={}",
      tap.needs_restart()
    );
    drop(tap);
  }

  #[test]
  #[ignore]
  fn tap_smoke() {
    println!("system_audio_supported = {}", system_audio_supported());
    let chunks: Arc<Mutex<[Seen; 2]>> = Arc::default();
    let sink_chunks = chunks.clone();
    let sink: ChunkSink = Arc::new(move |ch, t, s| {
      let mut g = sink_chunks.lock().unwrap();
      let i = if ch == Channel::Mic { 0 } else { 1 };
      g[i].0 += 1;
      g[i].1 += s.len();
      if g[i].0 == 1 {
        g[i].2 = t;
      }
      g[i].3 = t;
      g[i].4 = g[i].4.max(s.iter().map(|v| v.saturating_abs()).max().unwrap_or(0));
    });
    tap_only_probe();
    let session = match super::start(sink) {
      Ok(s) => s,
      Err(e) => {
        println!("start failed: {e:?}");
        return;
      }
    };
    for _ in 0..6 {
      std::thread::sleep(Duration::from_millis(500));
      println!(
        "levels {:?} system_active {}",
        session.levels(),
        session.system_active()
      );
    }
    session.stop();
    let g = chunks.lock().unwrap();
    for (name, v) in [("mic", g[0]), ("system", g[1])] {
      println!(
        "{name}: chunks={} samples={} first_t_ns={} last_t_ns={} max_abs_i16={}",
        v.0, v.1, v.2, v.3, v.4
      );
    }
  }
}
