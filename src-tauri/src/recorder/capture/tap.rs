use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::Arc;

use super::Channel;
use crate::recorder::wav::SAMPLE_RATE;

const CHANNEL_CAPACITY: usize = 128;
const RATE: u64 = SAMPLE_RATE as u64;
const MIN_FLUSH_MS: u64 = 3_200;
const MAX_CHUNK_MS: u64 = 4_500;
const PAUSE_MIN_SPEECH_MS: u64 = 900;
const PAUSE_SILENCE_MS: u64 = 650;
const SPEECH_PEAK_THRESHOLD: f32 = 0.015;

#[derive(Clone, Debug)]
pub struct RawAudioChunk {
  pub channel: Channel,
  pub t_ns: u64,
  pub samples: Vec<i16>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewChunk {
  pub channel: Channel,
  pub start_ms: u64,
  pub end_ms: u64,
  pub samples: Vec<f32>,
}

#[derive(Clone)]
pub struct TapTx {
  tx: SyncSender<RawAudioChunk>,
  enabled: Arc<AtomicBool>,
  queued: Arc<AtomicUsize>,
  disconnected: Arc<AtomicBool>,
}

pub struct TapRx {
  rx: Receiver<RawAudioChunk>,
  queued: Arc<AtomicUsize>,
}

pub fn channel(enabled: Arc<AtomicBool>) -> (TapTx, TapRx) {
  let (tx, rx) = mpsc::sync_channel(CHANNEL_CAPACITY);
  let queued = Arc::new(AtomicUsize::new(0));
  let disconnected = Arc::new(AtomicBool::new(false));
  (
    TapTx {
      tx,
      enabled,
      queued: queued.clone(),
      disconnected,
    },
    TapRx { rx, queued },
  )
}

impl TapTx {
  pub fn try_push(&self, channel: Channel, t_ns: u64, samples: &[i16]) {
    if samples.is_empty()
      || !self.enabled.load(Ordering::Relaxed)
      || self.disconnected.load(Ordering::Relaxed)
      || self.queued.load(Ordering::Relaxed) >= CHANNEL_CAPACITY
    {
      return;
    }
    let chunk = RawAudioChunk {
      channel,
      t_ns,
      samples: samples.to_vec(),
    };
    match self.tx.try_send(chunk) {
      Ok(()) => {
        self.queued.fetch_add(1, Ordering::Relaxed);
      }
      Err(TrySendError::Full(_)) => {}
      Err(TrySendError::Disconnected(_)) => {
        self.disconnected.store(true, Ordering::Relaxed);
      }
    }
  }

  pub fn is_enabled(&self) -> bool {
    self.enabled.load(Ordering::Relaxed)
  }
}

impl TapRx {
  pub fn recv_timeout(&self, timeout: std::time::Duration) -> Result<RawAudioChunk, mpsc::RecvTimeoutError> {
    let chunk = self.rx.recv_timeout(timeout)?;
    self.queued.fetch_sub(1, Ordering::Relaxed);
    Ok(chunk)
  }

  #[cfg(test)]
  pub fn try_recv(&self) -> Result<RawAudioChunk, mpsc::TryRecvError> {
    let chunk = self.rx.try_recv()?;
    self.queued.fetch_sub(1, Ordering::Relaxed);
    Ok(chunk)
  }
}

fn peak_i16(samples: &[i16]) -> f32 {
  samples.iter().map(|s| f32::from(s.unsigned_abs())).fold(0.0, f32::max) / 32768.0
}

fn samples_to_ms(len: usize) -> u64 {
  (len as u64) * 1000 / RATE
}

pub struct ChunkAccumulator {
  channel: Channel,
  start_ms: Option<u64>,
  end_ms: u64,
  samples: Vec<i16>,
  has_speech: bool,
  speech_ms: u64,
  trailing_silence_ms: u64,
}

impl ChunkAccumulator {
  pub fn new(channel: Channel) -> Self {
    Self {
      channel,
      start_ms: None,
      end_ms: 0,
      samples: Vec::new(),
      has_speech: false,
      speech_ms: 0,
      trailing_silence_ms: 0,
    }
  }

  pub fn reset(&mut self) {
    self.start_ms = None;
    self.end_ms = 0;
    self.samples.clear();
    self.has_speech = false;
    self.speech_ms = 0;
    self.trailing_silence_ms = 0;
  }

  pub fn push(&mut self, t_ns: u64, pcm: &[i16]) -> Option<PreviewChunk> {
    if pcm.is_empty() {
      return None;
    }
    let chunk_start_ms = t_ns / 1_000_000;
    let chunk_dur_ms = samples_to_ms(pcm.len()).max(1);
    let voiced = peak_i16(pcm) >= SPEECH_PEAK_THRESHOLD;

    if self.start_ms.is_none() {
      if !voiced {
        return None;
      }
      self.start_ms = Some(chunk_start_ms);
    }

    self.samples.extend_from_slice(pcm);
    self.end_ms = chunk_start_ms.saturating_add(chunk_dur_ms);

    if voiced {
      self.has_speech = true;
      self.speech_ms = self.speech_ms.saturating_add(chunk_dur_ms);
      self.trailing_silence_ms = 0;
    } else {
      self.trailing_silence_ms = self.trailing_silence_ms.saturating_add(chunk_dur_ms);
    }

    let buffered_ms = samples_to_ms(self.samples.len());
    let pause_ready = self.speech_ms >= PAUSE_MIN_SPEECH_MS && self.trailing_silence_ms >= PAUSE_SILENCE_MS;
    if buffered_ms >= MIN_FLUSH_MS || pause_ready || buffered_ms >= MAX_CHUNK_MS {
      return self.take_chunk();
    }
    None
  }

  pub fn flush(&mut self) -> Option<PreviewChunk> {
    if self.has_speech && self.speech_ms >= PAUSE_MIN_SPEECH_MS {
      self.take_chunk()
    } else {
      self.reset();
      None
    }
  }

  fn take_chunk(&mut self) -> Option<PreviewChunk> {
    let start_ms = self.start_ms?;
    let end_ms = self.end_ms.max(start_ms);
    let keep = self.has_speech && !self.samples.is_empty();
    let floats: Vec<f32> = if keep {
      self.samples.iter().map(|&s| f32::from(s) / 32768.0).collect()
    } else {
      Vec::new()
    };
    self.reset();
    if keep {
      Some(PreviewChunk {
        channel: self.channel,
        start_ms,
        end_ms,
        samples: floats,
      })
    } else {
      None
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn ns(ms: u64) -> u64 {
    ms * 1_000_000
  }

  fn tone(ms: u64, amp: i16) -> Vec<i16> {
    vec![amp; (ms * RATE / 1000) as usize]
  }

  #[test]
  fn leading_silence_is_skipped_without_emitting() {
    let mut acc = ChunkAccumulator::new(Channel::Mic);
    assert!(acc.push(0, &tone(2000, 0)).is_none());
    assert!(acc.push(ns(2000), &tone(2000, 100)).is_none());
    assert!(acc.flush().is_none());
  }

  #[test]
  fn continuous_speech_emits_at_min_flush_window() {
    let mut acc = ChunkAccumulator::new(Channel::Mic);
    assert!(acc.push(ns(1000), &tone(1600, 4000)).is_none());
    let chunk = acc.push(ns(2600), &tone(1700, 4000)).expect("expected chunk");
    assert_eq!(chunk.channel, Channel::Mic);
    assert_eq!(chunk.start_ms, 1000);
    assert_eq!(chunk.end_ms, 4300);
    assert_eq!(chunk.samples.len(), (3300 * RATE / 1000) as usize);
  }

  #[test]
  fn natural_pause_after_speech_flushes_early() {
    let mut acc = ChunkAccumulator::new(Channel::System);
    assert!(acc.push(ns(500), &tone(1000, 3000)).is_none());
    let chunk = acc.push(ns(1500), &tone(700, 0)).expect("expected pause flush");
    assert_eq!(chunk.channel, Channel::System);
    assert_eq!(chunk.start_ms, 500);
    assert_eq!(chunk.end_ms, 2200);
  }

  #[test]
  fn disabled_tap_drops_without_queuing_and_full_channel_never_blocks() {
    let enabled = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel(enabled.clone());
    tx.try_push(Channel::Mic, 0, &[5000; 160]);
    assert!(rx.try_recv().is_err());

    enabled.store(true, Ordering::Relaxed);
    for i in 0..(CHANNEL_CAPACITY + 32) {
      tx.try_push(Channel::Mic, i as u64 * 10_000_000, &[5000; 160]);
    }
    let mut count = 0;
    while rx.try_recv().is_ok() {
      count += 1;
    }
    assert_eq!(count, CHANNEL_CAPACITY);
  }
}
