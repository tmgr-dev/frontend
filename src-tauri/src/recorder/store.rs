use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::wav;

pub const MIC_FILE: &str = "mic.wav";
pub const SYSTEM_FILE: &str = "system.wav";
const META_FILE: &str = "meta.json";
const TRANSCRIPT_FILE: &str = "transcript.json";
const PARTIAL_FILE: &str = "transcript.partial.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
  Recording,
  Recorded,
  Transcribing,
  Done,
  Failed,
  Interrupted,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingMeta {
  pub id: String,
  pub title: String,
  pub started_at: i64,
  pub duration_ms: u64,
  pub status: Status,
  pub model: Option<String>,
  pub language: Option<String>,
  pub has_audio: bool,
  pub error: Option<String>,
  pub system_silent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Speaker {
  You,
  Others,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
  pub start_ms: u64,
  pub end_ms: u64,
  pub speaker: Speaker,
  pub text: String,
}

pub fn root(app_dir: &Path) -> PathBuf {
  app_dir.join("recordings")
}

pub fn valid_id(id: &str) -> bool {
  (8..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

pub fn new_id() -> Result<String, String> {
  let mut b = [0u8; 16];
  getrandom::fill(&mut b).map_err(|e| e.to_string())?;
  b[6] = (b[6] & 0x0f) | 0x40;
  b[8] = (b[8] & 0x3f) | 0x80;
  let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
  Ok(format!(
    "{}-{}-{}-{}-{}",
    &h[0..8],
    &h[8..12],
    &h[12..16],
    &h[16..20],
    &h[20..32]
  ))
}

pub fn dir(root: &Path, id: &str) -> Result<PathBuf, String> {
  if !valid_id(id) {
    return Err("invalid recording id".to_owned());
  }
  Ok(root.join(id))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
  let tmp = path.with_extension("json.tmp");
  fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
  fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn write_meta(root: &Path, meta: &RecordingMeta) -> Result<(), String> {
  let d = dir(root, &meta.id)?;
  fs::create_dir_all(&d).map_err(|e| e.to_string())?;
  let bytes = serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
  write_atomic(&d.join(META_FILE), &bytes)
}

pub fn read_meta(root: &Path, id: &str) -> Result<RecordingMeta, String> {
  let bytes = fs::read(dir(root, id)?.join(META_FILE)).map_err(|_| "recording not found".to_owned())?;
  serde_json::from_slice(&bytes).map_err(|e| format!("recording metadata is damaged: {e}"))
}

#[cfg(test)]
pub fn save_transcript(root: &Path, id: &str, segments: &[Segment]) -> Result<(), String> {
  let bytes = serde_json::to_vec(segments).map_err(|e| e.to_string())?;
  write_atomic(&dir(root, id)?.join(TRANSCRIPT_FILE), &bytes)
}

pub fn save_partial(root: &Path, id: &str, segments: &[Segment]) -> Result<(), String> {
  let bytes = serde_json::to_vec(segments).map_err(|e| e.to_string())?;
  write_atomic(&dir(root, id)?.join(PARTIAL_FILE), &bytes)
}

pub fn commit_partial(root: &Path, id: &str) -> Result<(), String> {
  let d = dir(root, id)?;
  fs::rename(d.join(PARTIAL_FILE), d.join(TRANSCRIPT_FILE)).map_err(|e| e.to_string())
}

pub fn discard_partial(root: &Path, id: &str) {
  if let Ok(d) = dir(root, id) {
    let _ = fs::remove_file(d.join(PARTIAL_FILE));
  }
}

#[cfg(test)]
pub fn read_partial(root: &Path, id: &str) -> Vec<Segment> {
  dir(root, id)
    .ok()
    .and_then(|d| fs::read(d.join(PARTIAL_FILE)).ok())
    .and_then(|b| serde_json::from_slice(&b).ok())
    .unwrap_or_default()
}

pub fn has_transcript(root: &Path, id: &str) -> bool {
  dir(root, id).is_ok_and(|d| d.join(TRANSCRIPT_FILE).exists())
}

pub fn read_transcript(root: &Path, id: &str) -> Vec<Segment> {
  dir(root, id)
    .ok()
    .and_then(|d| fs::read(d.join(TRANSCRIPT_FILE)).ok())
    .and_then(|b| serde_json::from_slice(&b).ok())
    .unwrap_or_default()
}

pub fn list(root: &Path) -> Vec<RecordingMeta> {
  let Ok(entries) = fs::read_dir(root) else {
    return Vec::new();
  };
  let mut out: Vec<RecordingMeta> = entries
    .flatten()
    .filter_map(|e| e.file_name().to_str().and_then(|id| read_meta(root, id).ok()))
    .collect();
  out.sort_by_key(|m| std::cmp::Reverse(m.started_at));
  out
}

pub fn get(root: &Path, id: &str) -> Result<(RecordingMeta, Vec<Segment>), String> {
  Ok((read_meta(root, id)?, read_transcript(root, id)))
}

pub fn delete(root: &Path, id: &str, audio_only: bool) -> Result<(), String> {
  let d = dir(root, id)?;
  let mut meta = read_meta(root, id)?;
  if audio_only {
    for f in [MIC_FILE, SYSTEM_FILE] {
      let p = d.join(f);
      if p.exists() {
        fs::remove_file(p).map_err(|e| e.to_string())?;
      }
    }
    meta.has_audio = false;
    write_meta(root, &meta)
  } else {
    fs::remove_dir_all(d).map_err(|e| e.to_string())
  }
}

pub fn recover(app_dir: &Path) {
  let root = root(app_dir);
  let Ok(entries) = fs::read_dir(&root) else {
    return;
  };
  for e in entries.flatten() {
    let Some(id) = e.file_name().to_str().map(str::to_owned) else {
      continue;
    };
    let Ok(mut meta) = read_meta(&root, &id) else {
      continue;
    };
    match meta.status {
      Status::Recording => {
        let d = e.path();
        let mut longest = 0u64;
        for f in [MIC_FILE, SYSTEM_FILE] {
          if let Ok(n) = wav::recover(&d.join(f)) {
            longest = longest.max(n);
          }
        }
        meta.duration_ms = longest * 1000 / u64::from(wav::SAMPLE_RATE);
        meta.has_audio = longest > 0;
        meta.status = Status::Interrupted;
      }
      Status::Transcribing => {
        meta.status = if has_transcript(&root, &id) {
          Status::Done
        } else if meta.has_audio {
          Status::Recorded
        } else {
          Status::Failed
        };
      }
      _ => continue,
    }
    if let Err(error) = write_meta(&root, &meta) {
      log::warn!("[recorder] could not update a leftover recording: {error}");
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::recorder::wav::WavWriter;

  fn meta(id: &str, started_at: i64, status: Status) -> RecordingMeta {
    RecordingMeta {
      id: id.to_owned(),
      title: format!("t{started_at}"),
      started_at,
      duration_ms: 0,
      status,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
    }
  }

  const A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
  const B: &str = "bbbbbbbb-0000-4000-8000-000000000002";

  #[test]
  fn ids_are_validated_and_generated_ids_pass() {
    assert!(valid_id(A));
    assert!(valid_id(&new_id().unwrap()));
    for bad in [
      "",
      "short",
      "../etc/passwd",
      "aaaaaaaa/bbbb",
      "aaaaaaaa\\bbbb",
      "zzzzzzzzzz",
      &"a".repeat(41),
    ] {
      assert!(!valid_id(bad), "{bad}");
    }
    assert!(dir(Path::new("/r"), "../x").is_err());
  }

  #[test]
  fn meta_serializes_camel_case_with_lowercase_status() {
    let json = serde_json::to_value(meta(A, 5, Status::Interrupted)).unwrap();
    assert_eq!(json["startedAt"], 5);
    assert_eq!(json["durationMs"], 0);
    assert_eq!(json["hasAudio"], true);
    assert_eq!(json["systemSilent"], false);
    assert_eq!(json["status"], "interrupted");
    let seg = serde_json::to_value(Segment {
      start_ms: 1,
      end_ms: 2,
      speaker: Speaker::Others,
      text: "x".into(),
    })
    .unwrap();
    assert_eq!(seg["startMs"], 1);
    assert_eq!(seg["speaker"], "Others");
  }

  #[test]
  fn list_is_newest_first_and_get_returns_the_transcript() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    write_meta(&r, &meta(A, 100, Status::Done)).unwrap();
    write_meta(&r, &meta(B, 200, Status::Recorded)).unwrap();
    fs::create_dir_all(r.join("cccccccc-junk")).unwrap();
    let ids: Vec<String> = list(&r).into_iter().map(|m| m.id).collect();
    assert_eq!(ids, vec![B.to_owned(), A.to_owned()]);
    let seg = Segment {
      start_ms: 0,
      end_ms: 900,
      speaker: Speaker::You,
      text: "hi".into(),
    };
    save_transcript(&r, A, std::slice::from_ref(&seg)).unwrap();
    let (m, segs) = get(&r, A).unwrap();
    assert_eq!(m.id, A);
    assert_eq!(segs, vec![seg]);
    assert!(get(&r, B).unwrap().1.is_empty());
    assert!(get(&r, "cccccccc-0000-4000-8000-000000000003").is_err());
  }

  #[test]
  fn delete_audio_only_keeps_the_transcript_and_full_delete_removes_everything() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    write_meta(&r, &meta(A, 1, Status::Done)).unwrap();
    for f in [MIC_FILE, SYSTEM_FILE] {
      WavWriter::create(&r.join(A).join(f)).unwrap().finalize().unwrap();
    }
    save_transcript(&r, A, &[]).unwrap();
    delete(&r, A, true).unwrap();
    assert!(!r.join(A).join(MIC_FILE).exists());
    assert!(!r.join(A).join(SYSTEM_FILE).exists());
    assert!(!read_meta(&r, A).unwrap().has_audio);
    delete(&r, A, false).unwrap();
    assert!(!r.join(A).exists());
    assert!(delete(&r, "../x", false).is_err());
  }

  #[test]
  fn recover_marks_recording_interrupted_and_fixes_wav_headers() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    write_meta(&r, &meta(A, 1, Status::Recording)).unwrap();
    write_meta(&r, &meta(B, 2, Status::Done)).unwrap();
    let mut mic = WavWriter::create(&r.join(A).join(MIC_FILE)).unwrap();
    mic.write(&vec![1i16; 32_000]).unwrap();
    mic.finalize().unwrap();
    let sys = r.join(A).join(SYSTEM_FILE);
    let mut w = WavWriter::create(&sys).unwrap();
    w.write(&vec![2i16; 16_000]).unwrap();
    drop(w);
    let mut bytes = fs::read(&sys).unwrap();
    bytes[40..44].copy_from_slice(&[0, 0, 0, 0]);
    fs::write(&sys, bytes).unwrap();

    recover(tmp.path());
    let m = read_meta(&r, A).unwrap();
    assert_eq!(m.status, Status::Interrupted);
    assert_eq!(m.duration_ms, 2000);
    assert!(m.has_audio);
    assert_eq!(wav::WavReader::open(&sys).unwrap().samples(), 16_000);
    assert_eq!(read_meta(&r, B).unwrap().status, Status::Done);
  }

  #[test]
  fn recover_resets_a_stuck_transcribing_status() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    write_meta(&r, &meta(A, 1, Status::Transcribing)).unwrap();
    recover(tmp.path());
    assert_eq!(read_meta(&r, A).unwrap().status, Status::Recorded);
  }

  #[test]
  fn recover_keeps_done_for_an_interrupted_retranscription() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    write_meta(&r, &meta(A, 1, Status::Transcribing)).unwrap();
    save_transcript(&r, A, &[]).unwrap();
    recover(tmp.path());
    assert_eq!(read_meta(&r, A).unwrap().status, Status::Done);
  }

  #[test]
  fn a_partial_is_separate_until_committed() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    write_meta(&r, &meta(A, 1, Status::Done)).unwrap();
    let old = Segment {
      start_ms: 0,
      end_ms: 1,
      speaker: Speaker::You,
      text: "old".into(),
    };
    let new = Segment {
      start_ms: 0,
      end_ms: 1,
      speaker: Speaker::You,
      text: "new".into(),
    };
    save_transcript(&r, A, std::slice::from_ref(&old)).unwrap();
    save_partial(&r, A, std::slice::from_ref(&new)).unwrap();
    assert_eq!(read_transcript(&r, A), vec![old]);
    assert_eq!(read_partial(&r, A), vec![new.clone()]);
    commit_partial(&r, A).unwrap();
    assert_eq!(read_transcript(&r, A), vec![new]);
    assert!(read_partial(&r, A).is_empty());
    save_partial(&r, A, &[]).unwrap();
    discard_partial(&r, A);
    assert!(!r.join(A).join(PARTIAL_FILE).exists());
  }
}
