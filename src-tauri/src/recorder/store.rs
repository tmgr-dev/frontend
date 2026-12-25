use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use super::process::Insights;
use super::wav;

pub const MIC_FILE: &str = "mic.wav";
pub const SYSTEM_FILE: &str = "system.wav";
pub const MIX_FILE: &str = "mix.wav";
pub const MP3_FILE: &str = "meeting.mp3";
pub const EVENTS_FILE: &str = "events.jsonl";
const META_FILE: &str = "meta.json";
const TRANSCRIPT_FILE: &str = "transcript.json";
const PARTIAL_FILE: &str = "transcript.partial.json";
const NOTES_FILE: &str = "notes.jsonl";
const MUTED_FILE: &str = "muted.jsonl";
pub const PARTIAL_VERSION: u32 = 1;
pub const NOTE_MAX_CHARS: usize = 2000;
pub const NOTE_TAGS: [&str; 5] = ["clarify", "task", "dig", "decision", "copilot"];
const INSIGHTS_FILE: &str = "insights.json";

static APPEND_LOCK: Mutex<()> = Mutex::new(());

pub fn audio_lock(id: &str) -> Arc<Mutex<()>> {
  static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
  let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
  let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
  guard
    .entry(id.to_owned())
    .or_insert_with(|| Arc::new(Mutex::new(())))
    .clone()
}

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
  #[serde(default)]
  pub ended_at: Option<i64>,
  pub duration_ms: u64,
  pub status: Status,
  #[serde(default)]
  pub model: Option<String>,
  #[serde(default)]
  pub language: Option<String>,
  pub has_audio: bool,
  pub error: Option<String>,
  pub system_silent: bool,
  #[serde(default)]
  pub resumable: bool,
  #[serde(default)]
  pub muted_ranges: Vec<MutedRange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutedRange {
  pub start_ms: u64,
  pub end_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MuteToggle {
  pub t_ms: u64,
  pub muted: bool,
}

pub fn muted_ranges(toggles: &[MuteToggle], end_ms: u64) -> Vec<MutedRange> {
  let mut out = Vec::new();
  let mut open: Option<u64> = None;
  for t in toggles {
    match (t.muted, open) {
      (true, None) => open = Some(t.t_ms),
      (false, Some(start)) => {
        open = None;
        if t.t_ms > start {
          out.push(MutedRange {
            start_ms: start,
            end_ms: t.t_ms,
          });
        }
      }
      _ => {}
    }
  }
  if let Some(start) = open.filter(|&s| end_ms > s) {
    out.push(MutedRange {
      start_ms: start,
      end_ms,
    });
  }
  out
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
  pub t_ms: u64,
  pub text: String,
  pub tag: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoneUntil {
  pub you: u64,
  pub others: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialHeader {
  pub version: u32,
  pub model: String,
  pub language: String,
  pub done_until_ms: DoneUntil,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Partial {
  pub header: PartialHeader,
  pub segments: Vec<Segment>,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MeetingEvent {
  #[serde(rename_all = "camelCase")]
  MeetingStarted {
    ts_ms: i64,
    title: String,
  },
  #[serde(rename_all = "camelCase")]
  LiveCaption {
    ts_ms: i64,
    t_ms: u64,
    end_ms: u64,
    speaker: Speaker,
    text: String,
  },
  #[serde(rename_all = "camelCase")]
  Note {
    ts_ms: i64,
    t_ms: u64,
    tag: Option<String>,
    text: String,
  },
  #[serde(rename_all = "camelCase")]
  AskChatSent {
    ts_ms: i64,
    t_ms: u64,
    session_id: String,
    session_label: Option<String>,
    question: Option<String>,
    body_chars: usize,
  },
  #[serde(rename_all = "camelCase")]
  AgentReply {
    ts_ms: i64,
    t_ms: u64,
    session_id: String,
    author: String,
    text: String,
  },
  #[serde(rename_all = "camelCase")]
  MeetingEnded {
    ts_ms: i64,
    duration_ms: u64,
    error: Option<String>,
  },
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

pub fn save_partial(root: &Path, id: &str, partial: &Partial) -> Result<(), String> {
  let bytes = serde_json::to_vec(partial).map_err(|e| e.to_string())?;
  write_atomic(&dir(root, id)?.join(PARTIAL_FILE), &bytes)
}

pub fn commit_partial(root: &Path, id: &str) -> Result<(), String> {
  let d = dir(root, id)?;
  let partial = read_partial(root, id).ok_or("no partial transcript to commit")?;
  let bytes = serde_json::to_vec(&partial.segments).map_err(|e| e.to_string())?;
  write_atomic(&d.join(TRANSCRIPT_FILE), &bytes)?;
  fs::remove_file(d.join(PARTIAL_FILE)).map_err(|e| e.to_string())
}

pub fn discard_partial(root: &Path, id: &str) {
  if let Ok(d) = dir(root, id) {
    let _ = fs::remove_file(d.join(PARTIAL_FILE));
  }
}

pub fn read_partial(root: &Path, id: &str) -> Option<Partial> {
  let bytes = fs::read(dir(root, id).ok()?.join(PARTIAL_FILE)).ok()?;
  serde_json::from_slice(&bytes).ok()
}

pub fn append_note(root: &Path, id: &str, note: &Note) -> Result<(), String> {
  let d = dir(root, id)?;
  let mut line = serde_json::to_vec(note).map_err(|e| e.to_string())?;
  line.push(b'\n');
  append_line(&d.join(NOTES_FILE), &line)
}

pub fn read_notes(root: &Path, id: &str) -> Vec<Note> {
  read_lines(root, id, NOTES_FILE)
}

pub fn append_mute_toggle(root: &Path, id: &str, toggle: &MuteToggle) -> Result<(), String> {
  let d = dir(root, id)?;
  let mut line = serde_json::to_vec(toggle).map_err(|e| e.to_string())?;
  line.push(b'\n');
  append_line(&d.join(MUTED_FILE), &line)
}

pub fn append_event(root: &Path, id: &str, event: &MeetingEvent) -> Result<(), String> {
  let d = dir(root, id)?;
  let mut line = serde_json::to_vec(event).map_err(|e| e.to_string())?;
  line.push(b'\n');
  append_line(&d.join(EVENTS_FILE), &line)
}

pub fn read_events(root: &Path, id: &str) -> Vec<MeetingEvent> {
  read_lines(root, id, EVENTS_FILE)
}

pub fn live_caption_segments(root: &Path, id: &str) -> Vec<Segment> {
  read_events(root, id)
    .into_iter()
    .filter_map(|ev| match ev {
      MeetingEvent::LiveCaption {
        t_ms,
        end_ms,
        speaker,
        text,
        ..
      } => Some(Segment {
        start_ms: t_ms,
        end_ms,
        speaker,
        text,
      }),
      _ => None,
    })
    .collect()
}

fn append_line(path: &Path, line: &[u8]) -> Result<(), String> {
  use std::io::{Read, Seek, SeekFrom, Write};
  let _guard = APPEND_LOCK.lock().unwrap_or_else(|e| e.into_inner());
  let mut f = fs::OpenOptions::new()
    .read(true)
    .append(true)
    .create(true)
    .open(path)
    .map_err(|e| e.to_string())?;
  let len = f.metadata().map_err(|e| e.to_string())?.len();
  let mut buf = Vec::with_capacity(line.len() + 1);
  if len > 0 {
    let mut last = [0u8; 1];
    f.seek(SeekFrom::Start(len - 1)).map_err(|e| e.to_string())?;
    f.read_exact(&mut last).map_err(|e| e.to_string())?;
    if last[0] != b'\n' {
      buf.push(b'\n');
    }
  }
  buf.extend_from_slice(line);
  f.write_all(&buf).map_err(|e| e.to_string())?;
  f.flush().map_err(|e| e.to_string())
}

fn read_lines<T: serde::de::DeserializeOwned>(root: &Path, id: &str, file: &str) -> Vec<T> {
  let Some(bytes) = dir(root, id).ok().and_then(|d| fs::read(d.join(file)).ok()) else {
    return Vec::new();
  };
  String::from_utf8_lossy(&bytes)
    .lines()
    .filter_map(|l| serde_json::from_str(l).ok())
    .collect()
}

pub fn save_insights(root: &Path, id: &str, insights: &Insights) -> Result<(), String> {
  let bytes = serde_json::to_vec(insights).map_err(|e| e.to_string())?;
  write_atomic(&dir(root, id)?.join(INSIGHTS_FILE), &bytes)
}

pub fn read_insights(root: &Path, id: &str) -> Option<Insights> {
  let bytes = fs::read(dir(root, id).ok()?.join(INSIGHTS_FILE)).ok()?;
  serde_json::from_slice(&bytes).ok()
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
  let lock = audio_lock(id);
  let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
  let mut meta = read_meta(root, id)?;
  if audio_only {
    for f in [MIC_FILE, SYSTEM_FILE, MIX_FILE, MP3_FILE] {
      let p = d.join(f);
      if p.exists() {
        fs::remove_file(p).map_err(|e| e.to_string())?;
      }
    }
    meta.has_audio = false;
    meta.resumable = false;
    write_meta(root, &meta)
  } else {
    fs::remove_dir_all(d).map_err(|e| e.to_string())
  }
}

fn recovered_ended_at(dir: &Path, started_at: i64, duration_ms: u64) -> i64 {
  let fallback = started_at.saturating_add(i64::try_from(duration_ms).unwrap_or(i64::MAX));
  let mtime = [MIC_FILE, SYSTEM_FILE, EVENTS_FILE]
    .into_iter()
    .filter_map(|f| fs::metadata(dir.join(f)).and_then(|m| m.modified()).ok())
    .filter_map(|t| t.duration_since(UNIX_EPOCH).ok())
    .filter_map(|d| i64::try_from(d.as_millis()).ok())
    .max();
  match mtime {
    Some(ms) if ms >= started_at => ms,
    _ => fallback,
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
        if meta.ended_at.is_none() {
          meta.ended_at = Some(recovered_ended_at(&d, meta.started_at, meta.duration_ms));
        }
        meta.has_audio = longest > 0;
        meta.status = Status::Interrupted;
        let toggles: Vec<MuteToggle> = read_lines(&root, &id, MUTED_FILE);
        meta.muted_ranges = muted_ranges(&toggles, meta.duration_ms);
      }
      Status::Transcribing => {
        meta.status = if has_transcript(&root, &id) {
          Status::Done
        } else if meta.has_audio {
          Status::Recorded
        } else {
          Status::Failed
        };
        meta.resumable = meta.has_audio && read_partial(&root, &id).is_some();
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
      ended_at: None,
      duration_ms: 0,
      status,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
      resumable: false,
      muted_ranges: Vec::new(),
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
    for f in [MIC_FILE, SYSTEM_FILE, MIX_FILE] {
      WavWriter::create(&r.join(A).join(f)).unwrap().finalize().unwrap();
    }
    fs::write(r.join(A).join(MP3_FILE), b"fake-mp3").unwrap();
    save_transcript(&r, A, &[]).unwrap();
    delete(&r, A, true).unwrap();
    assert!(!r.join(A).join(MIC_FILE).exists());
    assert!(!r.join(A).join(SYSTEM_FILE).exists());
    assert!(!r.join(A).join(MIX_FILE).exists());
    assert!(!r.join(A).join(MP3_FILE).exists());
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
    assert!(m.ended_at.is_some_and(|e| e >= m.started_at));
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

  fn partial_of(segments: Vec<Segment>) -> Partial {
    Partial {
      header: PartialHeader {
        version: PARTIAL_VERSION,
        model: "turbo".into(),
        language: "auto".into(),
        done_until_ms: DoneUntil { you: 1, others: 0 },
      },
      segments,
    }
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
    save_partial(&r, A, &partial_of(vec![new.clone()])).unwrap();
    assert_eq!(read_transcript(&r, A), vec![old]);
    assert_eq!(read_partial(&r, A).unwrap().segments, vec![new.clone()]);
    commit_partial(&r, A).unwrap();
    assert_eq!(read_transcript(&r, A), vec![new]);
    assert!(read_partial(&r, A).is_none());
    save_partial(&r, A, &partial_of(Vec::new())).unwrap();
    discard_partial(&r, A);
    assert!(!r.join(A).join(PARTIAL_FILE).exists());
  }

  #[test]
  fn recover_marks_a_transcribing_recording_with_a_partial_and_audio_resumable() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    write_meta(&r, &meta(A, 1, Status::Transcribing)).unwrap();
    save_partial(&r, A, &partial_of(Vec::new())).unwrap();
    let mut no_audio = meta(B, 2, Status::Transcribing);
    no_audio.has_audio = false;
    write_meta(&r, &no_audio).unwrap();
    save_partial(&r, B, &partial_of(Vec::new())).unwrap();
    let c = "cccccccc-0000-4000-8000-000000000003";
    write_meta(&r, &meta(c, 3, Status::Transcribing)).unwrap();
    recover(tmp.path());
    assert!(read_meta(&r, A).unwrap().resumable);
    assert_eq!(read_meta(&r, A).unwrap().status, Status::Recorded);
    assert!(!read_meta(&r, B).unwrap().resumable);
    assert!(!read_meta(&r, c).unwrap().resumable);
  }

  #[test]
  fn deleting_the_audio_clears_resumable() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    let mut m = meta(A, 1, Status::Recorded);
    m.resumable = true;
    write_meta(&r, &m).unwrap();
    delete(&r, A, true).unwrap();
    assert!(!read_meta(&r, A).unwrap().resumable);
  }

  #[test]
  fn an_old_meta_without_the_new_fields_still_lists() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    fs::create_dir_all(r.join(A)).unwrap();
    fs::write(
      r.join(A).join(META_FILE),
      r#"{"id":"aaaaaaaa-0000-4000-8000-000000000001","title":"old","startedAt":5,"durationMs":9,"status":"done","hasAudio":true,"error":null,"systemSilent":false}"#,
    )
    .unwrap();
    let listed = list(&r);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].ended_at, None);
    assert_eq!(listed[0].model, None);
    assert_eq!(listed[0].language, None);
    assert!(!listed[0].resumable);
    assert!(listed[0].muted_ranges.is_empty());
  }

  #[test]
  fn events_jsonl_round_trips_all_six_event_kinds_and_tolerates_torn_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    fs::create_dir_all(r.join(A)).unwrap();
    let events = vec![
      MeetingEvent::MeetingStarted {
        ts_ms: 1_700_000_000_000,
        title: "Standup".into(),
      },
      MeetingEvent::LiveCaption {
        ts_ms: 1_700_000_002_000,
        t_ms: 1000,
        end_ms: 2500,
        speaker: Speaker::You,
        text: "Let's ship".into(),
      },
      MeetingEvent::Note {
        ts_ms: 1_700_000_005_000,
        t_ms: 5000,
        tag: Some("copilot".into()),
        text: "Check API".into(),
      },
      MeetingEvent::AskChatSent {
        ts_ms: 1_700_000_008_000,
        t_ms: 8000,
        session_id: "manager:local".into(),
        session_label: Some("Main".into()),
        question: Some("What did we decide?".into()),
        body_chars: 320,
      },
      MeetingEvent::AgentReply {
        ts_ms: 1_700_000_011_000,
        t_ms: 11_000,
        session_id: "manager:local".into(),
        author: "claude".into(),
        text: "You decided to ship.".into(),
      },
      MeetingEvent::MeetingEnded {
        ts_ms: 1_700_000_060_000,
        duration_ms: 60_000,
        error: None,
      },
    ];
    for ev in &events {
      append_event(&r, A, ev).unwrap();
    }
    let mut f = fs::OpenOptions::new()
      .append(true)
      .open(r.join(A).join(EVENTS_FILE))
      .unwrap();
    std::io::Write::write_all(&mut f, br#"{"kind":"note","tsMs":123"#).unwrap();

    let got = read_events(&r, A);
    assert_eq!(got, events);

    let segs = live_caption_segments(&r, A);
    assert_eq!(
      segs,
      vec![Segment {
        start_ms: 1000,
        end_ms: 2500,
        speaker: Speaker::You,
        text: "Let's ship".into(),
      }]
    );

    let raw = fs::read_to_string(r.join(A).join(EVENTS_FILE)).unwrap();
    let first_json: serde_json::Value = serde_json::from_str(raw.lines().next().unwrap()).unwrap();
    assert_eq!(first_json["kind"], "meeting_started");
    assert_eq!(first_json["tsMs"], 1_700_000_000_000i64);
    assert!(read_events(&r, B).is_empty());
  }

  #[test]
  fn notes_are_appended_one_per_line_and_a_torn_last_line_is_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    fs::create_dir_all(r.join(A)).unwrap();
    let n = |t_ms, text: &str, tag: Option<&str>| Note {
      t_ms,
      text: text.into(),
      tag: tag.map(str::to_owned),
    };
    append_note(&r, A, &n(1000, "first", Some("task"))).unwrap();
    append_note(&r, A, &n(2000, "second", None)).unwrap();
    let raw = fs::read_to_string(r.join(A).join(NOTES_FILE)).unwrap();
    assert_eq!(raw.lines().count(), 2);
    assert_eq!(
      raw.lines().next().unwrap(),
      r#"{"tMs":1000,"text":"first","tag":"task"}"#
    );
    assert!(raw.lines().nth(1).unwrap().ends_with(r#""tag":null}"#));
    let mut f = fs::OpenOptions::new()
      .append(true)
      .open(r.join(A).join(NOTES_FILE))
      .unwrap();
    std::io::Write::write_all(&mut f, br#"{"tMs":3000,"te"#).unwrap();
    assert_eq!(read_notes(&r, A).len(), 2);
    append_note(&r, A, &n(4000, "after", None)).unwrap();
    let got = read_notes(&r, A);
    assert_eq!(got.iter().map(|x| x.t_ms).collect::<Vec<_>>(), vec![1000, 2000, 4000]);
    assert!(read_notes(&r, B).is_empty());
  }

  #[test]
  fn muted_ranges_are_rebuilt_from_toggles_and_an_open_range_is_closed() {
    let t = |t_ms, muted| MuteToggle { t_ms, muted };
    let r = |start_ms, end_ms| MutedRange { start_ms, end_ms };
    assert_eq!(muted_ranges(&[], 5000), vec![]);
    assert_eq!(
      muted_ranges(&[t(1000, true), t(2000, false), t(3000, true)], 5000),
      vec![r(1000, 2000), r(3000, 5000)]
    );
    assert_eq!(muted_ranges(&[t(1000, true), t(1000, false)], 5000), vec![]);
    assert_eq!(muted_ranges(&[t(6000, true)], 5000), vec![]);
  }

  #[test]
  fn recover_rebuilds_muted_ranges_from_the_toggle_log() {
    let tmp = tempfile::tempdir().unwrap();
    let r = root(tmp.path());
    write_meta(&r, &meta(A, 1, Status::Recording)).unwrap();
    let mut mic = WavWriter::create(&r.join(A).join(MIC_FILE)).unwrap();
    mic.write(&vec![1i16; 80_000]).unwrap();
    mic.finalize().unwrap();
    for (t_ms, muted) in [(1000, true), (2000, false), (3000, true)] {
      append_mute_toggle(&r, A, &MuteToggle { t_ms, muted }).unwrap();
    }
    recover(tmp.path());
    let m = read_meta(&r, A).unwrap();
    assert_eq!(m.duration_ms, 5000);
    assert_eq!(
      m.muted_ranges,
      vec![
        MutedRange {
          start_ms: 1000,
          end_ms: 2000
        },
        MutedRange {
          start_ms: 3000,
          end_ms: 5000
        }
      ]
    );
  }
}
