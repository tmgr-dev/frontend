use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub const SAMPLE_RATE: u32 = 16_000;
pub const HEADER_LEN: u64 = 44;

fn header(samples: u64) -> [u8; 44] {
  let data = (samples * 2).min(u64::from(u32::MAX) - 36) as u32;
  let mut h = [0u8; 44];
  h[0..4].copy_from_slice(b"RIFF");
  h[4..8].copy_from_slice(&(data + 36).to_le_bytes());
  h[8..12].copy_from_slice(b"WAVE");
  h[12..16].copy_from_slice(b"fmt ");
  h[16..20].copy_from_slice(&16u32.to_le_bytes());
  h[20..22].copy_from_slice(&1u16.to_le_bytes());
  h[22..24].copy_from_slice(&1u16.to_le_bytes());
  h[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
  h[28..32].copy_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
  h[32..34].copy_from_slice(&2u16.to_le_bytes());
  h[34..36].copy_from_slice(&16u16.to_le_bytes());
  h[36..40].copy_from_slice(b"data");
  h[40..44].copy_from_slice(&data.to_le_bytes());
  h
}

pub struct WavWriter {
  out: BufWriter<File>,
  samples: u64,
}

impl WavWriter {
  pub fn create(path: &Path) -> io::Result<Self> {
    let mut out = BufWriter::new(File::create(path)?);
    out.write_all(&header(0))?;
    out.flush()?;
    Ok(Self { out, samples: 0 })
  }

  pub fn samples(&self) -> u64 {
    self.samples
  }

  pub fn write(&mut self, samples: &[i16]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(samples.len() * 2);
    for s in samples {
      buf.extend_from_slice(&s.to_le_bytes());
    }
    self.out.write_all(&buf)?;
    self.samples += samples.len() as u64;
    Ok(())
  }

  pub fn write_silence(&mut self, count: u64) -> io::Result<()> {
    const BLOCK: usize = 16_000;
    let zeros = [0i16; BLOCK];
    let mut left = count;
    while left > 0 {
      let n = left.min(BLOCK as u64) as usize;
      self.write(&zeros[..n])?;
      left -= n as u64;
    }
    Ok(())
  }

  pub fn flush(&mut self) -> io::Result<()> {
    self.out.flush()
  }

  pub fn finalize(mut self) -> io::Result<u64> {
    self.out.flush()?;
    let file = self.out.get_mut();
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&header(self.samples))?;
    file.sync_all()?;
    Ok(self.samples)
  }
}

pub fn recover(path: &Path) -> io::Result<u64> {
  let mut file = OpenOptions::new().read(true).write(true).open(path)?;
  let len = file.metadata()?.len();
  let samples = len.saturating_sub(HEADER_LEN) / 2;
  if len < HEADER_LEN || !(len - HEADER_LEN).is_multiple_of(2) {
    file.set_len(HEADER_LEN + samples * 2)?;
  }
  file.seek(SeekFrom::Start(0))?;
  file.write_all(&header(samples))?;
  file.sync_all()?;
  Ok(samples)
}

pub struct WavReader {
  file: File,
  samples: u64,
}

impl WavReader {
  pub fn open(path: &Path) -> io::Result<Self> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut h = [0u8; 44];
    file.read_exact(&mut h).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a WAV file"))?;
    let rate = u32::from_le_bytes([h[24], h[25], h[26], h[27]]);
    let ok = &h[0..4] == b"RIFF"
      && &h[8..12] == b"WAVE"
      && &h[12..16] == b"fmt "
      && &h[36..40] == b"data"
      && u16::from_le_bytes([h[20], h[21]]) == 1
      && u16::from_le_bytes([h[22], h[23]]) == 1
      && u16::from_le_bytes([h[34], h[35]]) == 16
      && rate == SAMPLE_RATE;
    if !ok {
      return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported WAV format"));
    }
    let available = len - HEADER_LEN;
    let declared = u64::from(u32::from_le_bytes([h[40], h[41], h[42], h[43]]));
    let bytes = if declared > 0 && declared <= available { declared } else { available };
    Ok(Self { file, samples: bytes / 2 })
  }

  pub fn samples(&self) -> u64 {
    self.samples
  }

  pub fn read(&mut self, start: u64, count: u64) -> io::Result<Vec<i16>> {
    let start = start.min(self.samples);
    let count = count.min(self.samples - start);
    self.file.seek(SeekFrom::Start(HEADER_LEN + start * 2))?;
    let mut raw = vec![0u8; (count * 2) as usize];
    self.file.read_exact(&mut raw)?;
    Ok(raw.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn tone(n: usize) -> Vec<i16> {
    (0..n).map(|i| (i % 100) as i16 - 50).collect()
  }

  #[test]
  fn finalize_patches_the_header_and_the_data_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.wav");
    let mut w = WavWriter::create(&path).unwrap();
    w.write(&tone(1000)).unwrap();
    w.write_silence(500).unwrap();
    assert_eq!(w.samples(), 1500);
    assert_eq!(w.finalize().unwrap(), 1500);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 44 + 3000);
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 3036);
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 3000);
    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 16_000);
    let mut r = WavReader::open(&path).unwrap();
    assert_eq!(r.samples(), 1500);
    assert_eq!(r.read(0, 1000).unwrap(), tone(1000));
    assert_eq!(r.read(1000, 9999).unwrap(), vec![0; 500]);
  }

  #[test]
  fn an_unfinalized_file_keeps_a_zero_header_and_recover_fixes_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.wav");
    let mut w = WavWriter::create(&path).unwrap();
    w.write(&tone(800)).unwrap();
    w.out.flush().unwrap();
    std::mem::forget(w);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 0);
    assert_eq!(recover(&path).unwrap(), 800);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 1600);
    let mut r = WavReader::open(&path).unwrap();
    assert_eq!(r.samples(), 800);
    assert_eq!(r.read(0, 800).unwrap(), tone(800));
  }

  #[test]
  fn flush_persists_buffered_samples_for_crash_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flushed.wav");
    let mut w = WavWriter::create(&path).unwrap();
    w.write(&tone(320)).unwrap();
    w.flush().unwrap();
    std::mem::forget(w);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), HEADER_LEN + 640);
    assert_eq!(recover(&path).unwrap(), 320);
    let mut r = WavReader::open(&path).unwrap();
    assert_eq!(r.read(0, 320).unwrap(), tone(320));
  }

  #[test]
  fn recover_trims_a_torn_last_sample_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.wav");
    let mut w = WavWriter::create(&path).unwrap();
    w.write(&tone(10)).unwrap();
    w.finalize().unwrap();
    let mut f = OpenOptions::new().append(true).open(&path).unwrap();
    f.write_all(&[7]).unwrap();
    drop(f);
    assert_eq!(recover(&path).unwrap(), 10);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 44 + 20);
    assert_eq!(recover(&path).unwrap(), 10);
  }

  #[test]
  fn recover_rebuilds_a_file_shorter_than_a_header() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("d.wav");
    std::fs::write(&path, [1, 2, 3]).unwrap();
    assert_eq!(recover(&path).unwrap(), 0);
    assert_eq!(WavReader::open(&path).unwrap().samples(), 0);
  }

  #[test]
  fn the_reader_rejects_other_formats() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("e.wav");
    std::fs::write(&path, vec![0u8; 100]).unwrap();
    assert!(WavReader::open(&path).is_err());
  }
}
