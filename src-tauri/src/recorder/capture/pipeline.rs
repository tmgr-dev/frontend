use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use super::clock::frames_to_ns;
use super::meter::Meter;
use super::mix::peak;
use super::resample::{f32_to_i16, Resampler, TARGET_RATE};
use super::ring::{spsc, Consumer, Producer};
use super::Channel;

const BLOCK_FRAMES: usize = 8192;

#[derive(Clone, Copy, Default)]
struct Head {
  t_ns: u64,
  rate: u32,
  frames: u32,
}

pub struct LaneTx {
  samples: Producer<f32>,
  heads: Producer<Head>,
  dropped: Arc<AtomicU64>,
}

pub struct LaneRx {
  samples: Consumer<f32>,
  heads: Consumer<Head>,
  dropped: Arc<AtomicU64>,
}

pub fn lane(capacity_samples: usize) -> (LaneTx, LaneRx) {
  let (sp, sc) = spsc::<f32>(capacity_samples);
  let (hp, hc) = spsc::<Head>(capacity_samples / 64 + 16);
  let dropped = Arc::new(AtomicU64::new(0));
  (
    LaneTx {
      samples: sp,
      heads: hp,
      dropped: dropped.clone(),
    },
    LaneRx {
      samples: sc,
      heads: hc,
      dropped,
    },
  )
}

impl LaneTx {
  pub fn push(&mut self, t_ns: u64, rate: u32, mono: &[f32]) {
    for (i, block) in mono.chunks(BLOCK_FRAMES).enumerate() {
      let t = t_ns + frames_to_ns((i * BLOCK_FRAMES) as u64, rate);
      let head = Head {
        t_ns: t,
        rate,
        frames: block.len() as u32,
      };
      if self.heads.free() == 0 || block.len() > self.samples.free() {
        self.dropped.fetch_add(1, Ordering::Relaxed);
        continue;
      }
      self.samples.push_all(block);
      self.heads.push_all(&[head]);
    }
  }
}

impl LaneRx {
  pub fn dropped(&self) -> u64 {
    self.dropped.load(Ordering::Relaxed)
  }
}

pub struct Stage {
  channel: Channel,
  rx: LaneRx,
  resampler: Option<(u32, Resampler)>,
  mono: Vec<f32>,
  resampled: Vec<f32>,
  pcm: Vec<i16>,
  meter: Arc<Meter>,
}

impl Stage {
  pub fn new(channel: Channel, rx: LaneRx, meter: Arc<Meter>) -> Self {
    Self {
      channel,
      rx,
      resampler: None,
      mono: Vec::new(),
      resampled: Vec::new(),
      pcm: Vec::new(),
      meter,
    }
  }

  pub fn replace_rx(&mut self, rx: LaneRx) {
    self.rx = rx;
  }

  pub fn dropped(&self) -> u64 {
    self.rx.dropped()
  }

  pub fn pump(&mut self, sink: &dyn Fn(Channel, u64, &[i16]), now_ns: u64) -> usize {
    let mut chunks = 0;
    let mut head = [Head::default()];
    while self.rx.heads.pop_into(&mut head) == 1 {
      let head = head[0];
      self.mono.clear();
      self.mono.resize(head.frames as usize, 0.0);
      self.rx.samples.pop_into(&mut self.mono);
      self.meter.update(peak(&self.mono), now_ns);
      self.resampled.clear();
      if head.rate == TARGET_RATE {
        self.resampled.extend_from_slice(&self.mono);
      } else {
        if !matches!(&self.resampler, Some((rate, _)) if *rate == head.rate) {
          self.resampler = Some((head.rate, Resampler::new(head.rate, TARGET_RATE)));
        }
        if let Some((_, r)) = self.resampler.as_mut() {
          r.process(&self.mono, &mut self.resampled);
        }
      }
      if self.resampled.is_empty() {
        continue;
      }
      self.pcm.clear();
      f32_to_i16(&self.resampled, &mut self.pcm);
      sink(self.channel, head.t_ns, &self.pcm);
      chunks += 1;
    }
    chunks
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Mutex;

  type Log = Arc<Mutex<Vec<(Channel, u64, usize)>>>;

  fn run(stage: &mut Stage, log: &Log) {
    let log = log.clone();
    let sink = move |c: Channel, t: u64, s: &[i16]| log.lock().unwrap().push((c, t, s.len()));
    stage.pump(&sink, 0);
  }

  #[test]
  fn timestamps_follow_callbacks_not_sample_counts() {
    let (mut tx, rx) = lane(1 << 16);
    let mut stage = Stage::new(Channel::Mic, rx, Arc::new(Meter::default()));
    let log: Log = Arc::default();
    let chunk = vec![0.1f32; 480];
    tx.push(1_000_000, 48_000, &chunk);
    tx.push(11_000_000, 48_000, &chunk);
    tx.push(2_011_000_000, 48_000, &chunk);
    run(&mut stage, &log);
    let got = log.lock().unwrap().clone();
    assert_eq!(got.len(), 3);
    assert_eq!(
      got.iter().map(|g| g.1).collect::<Vec<_>>(),
      vec![1_000_000, 11_000_000, 2_011_000_000]
    );
    assert!(got.iter().all(|g| g.0 == Channel::Mic));
    let total: usize = got.iter().map(|g| g.2).sum();
    assert!((total as i64 - 480).abs() <= 8, "total {total}");
  }

  #[test]
  fn target_rate_passes_through_unchanged() {
    let (mut tx, rx) = lane(4096);
    let mut stage = Stage::new(Channel::System, rx, Arc::new(Meter::default()));
    let log: Log = Arc::default();
    tx.push(5, 16_000, &[0.5; 160]);
    run(&mut stage, &log);
    assert_eq!(log.lock().unwrap().clone(), vec![(Channel::System, 5, 160)]);
  }

  #[test]
  fn rate_change_resets_resampler_and_keeps_flowing() {
    let (mut tx, rx) = lane(1 << 16);
    let mut stage = Stage::new(Channel::System, rx, Arc::new(Meter::default()));
    let log: Log = Arc::default();
    tx.push(0, 48_000, &vec![0.2; 4800]);
    tx.push(100_000_000, 24_000, &vec![0.2; 2400]);
    run(&mut stage, &log);
    let got = log.lock().unwrap().clone();
    assert_eq!(got.len(), 2);
    assert!(got[1].2 > 1000);
  }

  #[test]
  fn overflow_drops_whole_chunks_and_counts_them() {
    let (mut tx, rx) = lane(1000);
    let mut stage = Stage::new(Channel::Mic, rx, Arc::new(Meter::default()));
    let log: Log = Arc::default();
    tx.push(0, 16_000, &[0.1; 800]);
    tx.push(1, 16_000, &[0.1; 800]);
    run(&mut stage, &log);
    assert_eq!(log.lock().unwrap().clone(), vec![(Channel::Mic, 0, 800)]);
    assert_eq!(stage.dropped(), 1);
  }

  #[test]
  fn long_callback_is_split_with_advancing_timestamps() {
    let (mut tx, rx) = lane(1 << 17);
    let mut stage = Stage::new(Channel::Mic, rx, Arc::new(Meter::default()));
    let log: Log = Arc::default();
    tx.push(1_000, 16_000, &vec![0.1; BLOCK_FRAMES + 160]);
    run(&mut stage, &log);
    let got = log.lock().unwrap().clone();
    assert_eq!(got.len(), 2);
    assert_eq!(got[1].1, 1_000 + frames_to_ns(BLOCK_FRAMES as u64, 16_000));
  }

  #[test]
  fn meter_sees_peak_of_input() {
    let (mut tx, rx) = lane(4096);
    let meter = Arc::new(Meter::default());
    let mut stage = Stage::new(Channel::System, rx, meter.clone());
    tx.push(0, 16_000, &[0.0, 0.4, -0.6, 0.1]);
    run(&mut stage, &Log::default());
    assert!((meter.level(0) - 0.6).abs() < 1e-6);
    assert!(meter.active(0));
  }
}
