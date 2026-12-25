use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::http::{Method, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_opener::OpenerExt;

use super::store::{self, Status};
use super::wav::{self, WavReader, WavWriter};

pub const MIX_FILE: &str = "mix.wav";
pub const PROTOCOL_PREFIX: &str = "_recordings";
const CHUNK_SAMPLES: u64 = 16_000 * 4;
const MAX_RANGE_CHUNK: u64 = 2 * 1024 * 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedAudio {
  pub path: String,
  pub protocol_path: String,
  pub duration_ms: u64,
  pub bytes: u64,
  pub version: u64,
}

#[inline]
pub fn mix_sample(a: i16, b: i16) -> i16 {
  a.saturating_add(b)
}

fn mtime_millis(path: &Path) -> u64 {
  fs::metadata(path)
    .and_then(|m| m.modified())
    .ok()
    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
    .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
    .unwrap_or(0)
}

fn latest_source_mtime(mic: &Path, sys: &Path) -> Option<SystemTime> {
  [mic, sys]
    .into_iter()
    .filter_map(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
    .max()
}

fn is_cache_fresh(mix_path: &Path, mic_path: &Path, sys_path: &Path) -> Option<(u64, u64)> {
  let mix_meta = fs::metadata(mix_path).ok()?;
  if !mix_meta.is_file() || mix_meta.len() < wav::HEADER_LEN {
    return None;
  }
  let mix_mtime = mix_meta.modified().ok()?;
  if let Some(src_mtime) = latest_source_mtime(mic_path, sys_path) {
    if mix_mtime < src_mtime {
      return None;
    }
  }
  let reader = WavReader::open(mix_path).ok()?;
  if reader.samples() == 0 {
    return None;
  }
  Some((reader.samples(), mix_meta.len()))
}

fn replace_file(tmp: &Path, dst: &Path) -> Result<(), String> {
  match fs::rename(tmp, dst) {
    Ok(()) => Ok(()),
    Err(first_err) => {
      #[cfg(target_os = "windows")]
      if first_err.kind() == std::io::ErrorKind::AlreadyExists && dst.exists() {
        let bak = dst.with_extension("wav.bak");
        let _ = fs::remove_file(&bak);
        if fs::rename(dst, &bak).is_ok() {
          match fs::rename(tmp, dst) {
            Ok(()) => {
              let _ = fs::remove_file(&bak);
              return Ok(());
            }
            Err(second_err) => {
              let _ = fs::rename(&bak, dst);
              let _ = fs::remove_file(tmp);
              return Err(second_err.to_string());
            }
          }
        }
      }
      let _ = fs::remove_file(tmp);
      Err(first_err.to_string())
    }
  }
}

pub fn prepare_mix(root: &Path, id: &str) -> Result<PreparedAudio, String> {
  let d = store::dir(root, id)?;
  let mic_path = d.join(store::MIC_FILE);
  let sys_path = d.join(store::SYSTEM_FILE);
  let mix_path = d.join(MIX_FILE);

  if !mic_path.is_file() && !sys_path.is_file() {
    return Err("no audio files available for this recording".to_owned());
  }

  if let Some((samples, bytes)) = is_cache_fresh(&mix_path, &mic_path, &sys_path) {
    return Ok(PreparedAudio {
      path: mix_path.to_string_lossy().into_owned(),
      protocol_path: format!("{PROTOCOL_PREFIX}/{id}/{MIX_FILE}"),
      duration_ms: samples * 1000 / u64::from(wav::SAMPLE_RATE),
      bytes,
      version: mtime_millis(&mix_path),
    });
  }

  let mut mic = if mic_path.is_file() {
    WavReader::open(&mic_path).ok()
  } else {
    None
  };
  let mut sys = if sys_path.is_file() {
    WavReader::open(&sys_path).ok()
  } else {
    None
  };

  let mic_samples = mic.as_ref().map_or(0, WavReader::samples);
  let sys_samples = sys.as_ref().map_or(0, WavReader::samples);
  let total_samples = mic_samples.max(sys_samples);
  if total_samples == 0 {
    return Err("recording audio is empty or unreadable".to_owned());
  }

  let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
  let tmp_path = d.join(format!("mix.{}.{seq}.wav.tmp", std::process::id()));

  let write_res = (|| -> Result<u64, String> {
    let mut writer = WavWriter::create(&tmp_path).map_err(|e| e.to_string())?;
    let mut mixed = Vec::with_capacity(CHUNK_SAMPLES as usize);
    let mut offset = 0u64;
    while offset < total_samples {
      let count = (total_samples - offset).min(CHUNK_SAMPLES);
      let mic_chunk = match mic.as_mut() {
        Some(r) if offset < mic_samples => r.read(offset, count).map_err(|e| e.to_string())?,
        _ => Vec::new(),
      };
      let sys_chunk = match sys.as_mut() {
        Some(r) if offset < sys_samples => r.read(offset, count).map_err(|e| e.to_string())?,
        _ => Vec::new(),
      };
      mixed.clear();
      for i in 0..(count as usize) {
        let a = mic_chunk.get(i).copied().unwrap_or(0);
        let b = sys_chunk.get(i).copied().unwrap_or(0);
        mixed.push(mix_sample(a, b));
      }
      writer.write(&mixed).map_err(|e| e.to_string())?;
      offset += count;
    }
    writer.finalize().map_err(|e| e.to_string())
  })();

  let samples = match write_res {
    Ok(n) => n,
    Err(err) => {
      let _ = fs::remove_file(&tmp_path);
      return Err(err);
    }
  };

  replace_file(&tmp_path, &mix_path)?;
  let bytes = fs::metadata(&mix_path).map(|m| m.len()).unwrap_or(0);

  Ok(PreparedAudio {
    path: mix_path.to_string_lossy().into_owned(),
    protocol_path: format!("{PROTOCOL_PREFIX}/{id}/{MIX_FILE}"),
    duration_ms: samples * 1000 / u64::from(wav::SAMPLE_RATE),
    bytes,
    version: mtime_millis(&mix_path),
  })
}

fn percent_decode(input: &str) -> Option<String> {
  let bytes = input.as_bytes();
  let mut out = Vec::with_capacity(bytes.len());
  let mut i = 0;
  while i < bytes.len() {
    if bytes[i] == b'%' {
      let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
      out.push(u8::from_str_radix(hex, 16).ok()?);
      i += 3;
    } else {
      out.push(bytes[i]);
      i += 1;
    }
  }
  String::from_utf8(out).ok()
}

pub fn parse_protocol_path(path: &str) -> Option<String> {
  let decoded = percent_decode(path.trim_start_matches('/'))?;
  let mut parts = decoded.split('/');
  let prefix = parts.next()?;
  let id = parts.next()?;
  let file = parts.next()?;
  if parts.next().is_some() {
    return None;
  }
  if prefix != PROTOCOL_PREFIX || file != MIX_FILE || !store::valid_id(id) {
    return None;
  }
  Some(id.to_owned())
}

fn parse_byte_range(header: &str, total: u64) -> Option<(u64, u64)> {
  if total == 0 {
    return None;
  }
  let spec = header.trim().strip_prefix("bytes=")?;
  if spec.contains(',') {
    return None;
  }
  let (start_s, end_s) = spec.split_once('-')?;
  if start_s.is_empty() {
    let suffix: u64 = end_s.parse().ok()?;
    if suffix == 0 {
      return None;
    }
    let len = suffix.min(total).min(MAX_RANGE_CHUNK);
    return Some((total - len, total - 1));
  }
  let start: u64 = start_s.parse().ok()?;
  if start >= total {
    return None;
  }
  let max_end = start.saturating_add(MAX_RANGE_CHUNK - 1).min(total - 1);
  let end = if end_s.is_empty() {
    max_end
  } else {
    let parsed: u64 = end_s.parse().ok()?;
    if parsed < start {
      return None;
    }
    parsed.min(max_end)
  };
  Some((start, end))
}

fn plain_response(status: StatusCode, body: &str) -> Response<Cow<'static, [u8]>> {
  Response::builder()
    .status(status)
    .header("Content-Type", "text/plain; charset=utf-8")
    .header("Access-Control-Allow-Origin", "*")
    .header("X-Content-Type-Options", "nosniff")
    .body(Cow::Owned(body.as_bytes().to_vec()))
    .unwrap()
}

pub fn serve_mix_file(path: &Path, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
  let method = request.method();
  if !matches!(*method, Method::GET | Method::HEAD) {
    return plain_response(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
  }
  let Ok(mut file) = File::open(path) else {
    return plain_response(StatusCode::NOT_FOUND, "audio file not found");
  };
  let Ok(total) = file.metadata().map(|m| m.len()) else {
    return plain_response(StatusCode::INTERNAL_SERVER_ERROR, "failed to read audio metadata");
  };

  if let Some(range_val) = request.headers().get("range").and_then(|v| v.to_str().ok()) {
    let Some((start, end)) = parse_byte_range(range_val, total) else {
      return Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header("Accept-Ranges", "bytes")
        .header("Content-Range", format!("bytes */{total}"))
        .header("Access-Control-Allow-Origin", "*")
        .body(Cow::Owned(Vec::new()))
        .unwrap();
    };
    let len = (end - start) + 1;
    let body = if *method == Method::HEAD {
      Vec::new()
    } else {
      let Ok(len_usize) = usize::try_from(len) else {
        return plain_response(StatusCode::INTERNAL_SERVER_ERROR, "range too large");
      };
      let mut buf = vec![0u8; len_usize];
      if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(&mut buf).is_err() {
        return plain_response(StatusCode::INTERNAL_SERVER_ERROR, "failed to read audio range");
      }
      buf
    };
    return Response::builder()
      .status(StatusCode::PARTIAL_CONTENT)
      .header("Content-Type", "audio/wav")
      .header("Accept-Ranges", "bytes")
      .header("Content-Range", format!("bytes {start}-{end}/{total}"))
      .header("Content-Length", len.to_string())
      .header("Cache-Control", "no-store")
      .header("Access-Control-Allow-Origin", "*")
      .header("X-Content-Type-Options", "nosniff")
      .body(Cow::Owned(body))
      .unwrap();
  }

  if *method == Method::GET && total > MAX_RANGE_CHUNK {
    let end = MAX_RANGE_CHUNK - 1;
    let len = MAX_RANGE_CHUNK;
    let Ok(len_usize) = usize::try_from(len) else {
      return plain_response(StatusCode::INTERNAL_SERVER_ERROR, "chunk too large");
    };
    let mut buf = vec![0u8; len_usize];
    if file.read_exact(&mut buf).is_err() {
      return plain_response(StatusCode::INTERNAL_SERVER_ERROR, "failed to read audio chunk");
    }
    return Response::builder()
      .status(StatusCode::PARTIAL_CONTENT)
      .header("Content-Type", "audio/wav")
      .header("Accept-Ranges", "bytes")
      .header("Content-Range", format!("bytes 0-{end}/{total}"))
      .header("Content-Length", len.to_string())
      .header("Cache-Control", "no-store")
      .header("Access-Control-Allow-Origin", "*")
      .header("X-Content-Type-Options", "nosniff")
      .body(Cow::Owned(buf))
      .unwrap();
  }

  let body = if *method == Method::HEAD {
    Vec::new()
  } else {
    let Ok(total_usize) = usize::try_from(total) else {
      return plain_response(StatusCode::INTERNAL_SERVER_ERROR, "audio file too large");
    };
    let mut buf = Vec::with_capacity(total_usize);
    if file.read_to_end(&mut buf).is_err() {
      return plain_response(StatusCode::INTERNAL_SERVER_ERROR, "failed to read audio file");
    }
    buf
  };

  Response::builder()
    .status(StatusCode::OK)
    .header("Content-Type", "audio/wav")
    .header("Accept-Ranges", "bytes")
    .header("Content-Length", total.to_string())
    .header("Cache-Control", "no-store")
    .header("Access-Control-Allow-Origin", "*")
    .header("X-Content-Type-Options", "nosniff")
    .body(Cow::Owned(body))
    .unwrap()
}

pub fn handle_protocol<R: Runtime>(
  app: &AppHandle<R>,
  id: &str,
  request: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
  let Ok(app_dir) = app.path().app_data_dir() else {
    return plain_response(StatusCode::INTERNAL_SERVER_ERROR, "app data dir unavailable");
  };
  let root = store::root(&app_dir);
  let Ok(dir) = store::dir(&root, id) else {
    return plain_response(StatusCode::BAD_REQUEST, "invalid recording id");
  };
  serve_mix_file(&dir.join(MIX_FILE), &request)
}

fn reveal_target(root: &Path, id: &str) -> Result<(PathBuf, bool), String> {
  let dir = store::dir(root, id)?;
  let meta = store::read_meta(root, id)?;
  if meta.has_audio && meta.status != Status::Recording {
    let _ = prepare_mix(root, id);
  }
  let mix = dir.join(MIX_FILE);
  if mix.is_file() {
    Ok((mix, true))
  } else if dir.is_dir() {
    Ok((dir, false))
  } else {
    Err("recording folder not found".to_owned())
  }
}

#[tauri::command]
pub async fn recorder_prepare_audio<R: Runtime>(
  app: AppHandle<R>,
  id: String,
) -> Result<PreparedAudio, String> {
  let root = store::root(&app.path().app_data_dir().map_err(|e| e.to_string())?);
  if !store::valid_id(&id) {
    return Err("invalid recording id".to_owned());
  }
  tauri::async_runtime::spawn_blocking(move || {
    let meta = store::read_meta(&root, &id)?;
    if meta.status == Status::Recording {
      return Err("cannot play a recording while it is still in progress".to_owned());
    }
    if !meta.has_audio {
      return Err("this recording has no audio".to_owned());
    }
    prepare_mix(&root, &id)
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recorder_reveal_folder<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
  let root = store::root(&app.path().app_data_dir().map_err(|e| e.to_string())?);
  if !store::valid_id(&id) {
    return Err("invalid recording id".to_owned());
  }
  let (target, is_file) = tauri::async_runtime::spawn_blocking(move || reveal_target(&root, &id))
    .await
    .map_err(|e| e.to_string())??;
  if is_file {
    app.opener().reveal_item_in_dir(&target).map_err(|e| e.to_string())
  } else {
    app
      .opener()
      .open_path(target.to_string_lossy().as_ref(), None::<&str>)
      .map_err(|e| e.to_string())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::recorder::store::RecordingMeta;

  const A: &str = "aaaaaaaa-0000-4000-8000-000000000001";

  fn write_wav(path: &Path, samples: &[i16]) {
    let mut w = WavWriter::create(path).unwrap();
    w.write(samples).unwrap();
    w.finalize().unwrap();
  }

  fn write_meta(root: &Path, id: &str, has_audio: bool, status: Status) {
    store::write_meta(
      root,
      &RecordingMeta {
        id: id.to_owned(),
        title: "Test".into(),
        started_at: 1_700_000_000_000,
        duration_ms: 1000,
        status,
        model: None,
        language: None,
        has_audio,
        error: None,
        system_silent: false,
        resumable: false,
        muted_ranges: Vec::new(),
      },
    )
    .unwrap();
  }

  #[test]
  fn mix_sample_saturates_without_overflow() {
    assert_eq!(mix_sample(1000, 2000), 3000);
    assert_eq!(mix_sample(1000, -4000), -3000);
    assert_eq!(mix_sample(25_000, 25_000), i16::MAX);
    assert_eq!(mix_sample(-25_000, -25_000), i16::MIN);
    assert_eq!(mix_sample(i16::MAX, 1), i16::MAX);
    assert_eq!(mix_sample(i16::MIN, -1), i16::MIN);
  }

  #[test]
  fn prepare_mix_combines_both_channels_with_unequal_lengths_and_clipping() {
    let tmp = tempfile::tempdir().unwrap();
    let root = store::root(tmp.path());
    write_meta(&root, A, true, Status::Done);
    let d = store::dir(&root, A).unwrap();
    write_wav(&d.join(store::MIC_FILE), &[10_000, 25_000, -25_000]);
    write_wav(&d.join(store::SYSTEM_FILE), &[5_000, 25_000, -25_000, 777, -888]);

    let prepared = prepare_mix(&root, A).unwrap();
    assert_eq!(prepared.protocol_path, format!("_recordings/{A}/mix.wav"));
    assert_eq!(prepared.bytes, wav::HEADER_LEN + 5 * 2);

    let mut r = WavReader::open(&d.join(MIX_FILE)).unwrap();
    assert_eq!(r.samples(), 5);
    assert_eq!(r.read(0, 5).unwrap(), vec![15_000, i16::MAX, i16::MIN, 777, -888]);
  }

  #[test]
  fn prepare_mix_handles_single_channel_only() {
    let tmp = tempfile::tempdir().unwrap();
    let root = store::root(tmp.path());
    write_meta(&root, A, true, Status::Done);
    let d = store::dir(&root, A).unwrap();
    write_wav(&d.join(store::MIC_FILE), &[123, -456, 789]);

    let prepared = prepare_mix(&root, A).unwrap();
    assert_eq!(prepared.bytes, wav::HEADER_LEN + 6);
    let mut r = WavReader::open(&d.join(MIX_FILE)).unwrap();
    assert_eq!(r.read(0, 3).unwrap(), vec![123, -456, 789]);
  }

  #[test]
  fn prepare_mix_handles_system_channel_only() {
    let tmp = tempfile::tempdir().unwrap();
    let root = store::root(tmp.path());
    write_meta(&root, A, true, Status::Done);
    let d = store::dir(&root, A).unwrap();
    write_wav(&d.join(store::SYSTEM_FILE), &[42, -99]);

    let prepared = prepare_mix(&root, A).unwrap();
    assert_eq!(prepared.bytes, wav::HEADER_LEN + 4);
    let mut r = WavReader::open(&d.join(MIX_FILE)).unwrap();
    assert_eq!(r.read(0, 2).unwrap(), vec![42, -99]);
  }

  #[test]
  fn prepare_mix_reuses_cached_mix_when_up_to_date() {
    let tmp = tempfile::tempdir().unwrap();
    let root = store::root(tmp.path());
    write_meta(&root, A, true, Status::Done);
    let d = store::dir(&root, A).unwrap();
    write_wav(&d.join(store::MIC_FILE), &[100, 200, 300]);

    let first = prepare_mix(&root, A).unwrap();
    let sentinel = [999i16, 888, 777];
    write_wav(&d.join(MIX_FILE), &sentinel);

    let second = prepare_mix(&root, A).unwrap();
    assert_eq!(second.bytes, first.bytes);
    let mut r = WavReader::open(&d.join(MIX_FILE)).unwrap();
    assert_eq!(r.read(0, 3).unwrap(), sentinel);
  }

  #[test]
  fn prepare_mix_rejects_path_traversal_and_missing_audio() {
    let tmp = tempfile::tempdir().unwrap();
    let root = store::root(tmp.path());
    assert!(prepare_mix(&root, "../etc/passwd").is_err());
    assert!(prepare_mix(&root, "aaaaaaaa/bbbb").is_err());
    assert!(reveal_target(&root, "../etc/passwd").is_err());

    write_meta(&root, A, false, Status::Done);
    assert!(prepare_mix(&root, A).is_err());
  }

  #[test]
  fn reveal_target_prepares_mix_when_audio_present_and_falls_back_to_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let root = store::root(tmp.path());
    write_meta(&root, A, true, Status::Done);
    let d = store::dir(&root, A).unwrap();
    write_wav(&d.join(store::MIC_FILE), &[10, 20]);

    let (target, is_file) = reveal_target(&root, A).unwrap();
    assert!(is_file);
    assert_eq!(target, d.join(MIX_FILE));
    assert!(target.is_file());

    store::delete(&root, A, true).unwrap();
    assert!(!d.join(MIX_FILE).exists());
    let (target_after, is_file_after) = reveal_target(&root, A).unwrap();
    assert!(!is_file_after);
    assert_eq!(target_after, d);
  }

  #[test]
  fn parse_protocol_path_strictly_validates_id_and_filename() {
    assert_eq!(
      parse_protocol_path(&format!("/_recordings/{A}/mix.wav")),
      Some(A.to_owned())
    );
    assert_eq!(
      parse_protocol_path(&format!("/_recordings%2F{A}%2Fmix.wav")),
      Some(A.to_owned())
    );
    assert_eq!(parse_protocol_path("/_recordings/../etc/mix.wav"), None);
    assert_eq!(parse_protocol_path(&format!("/_recordings/{A}/mic.wav")), None);
    assert_eq!(parse_protocol_path(&format!("/_recordings/{A}/mix.wav/extra")), None);
    assert_eq!(parse_protocol_path("/personal/abc/mix.wav"), None);
  }

  #[test]
  fn serve_mix_file_supports_full_get_head_and_range_requests() {
    let tmp = tempfile::tempdir().unwrap();
    let wav_path = tmp.path().join(MIX_FILE);
    write_wav(&wav_path, &[1, 2, 3, 4, 5]);
    let expected = fs::read(&wav_path).unwrap();
    let total = expected.len();

    let req = Request::builder().method(Method::GET).uri("/").body(Vec::new()).unwrap();
    let resp = serve_mix_file(&wav_path, &req);
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get("accept-ranges").unwrap(), "bytes");
    assert_eq!(resp.headers().get("content-type").unwrap(), "audio/wav");
    assert_eq!(resp.body().as_ref(), expected.as_slice());

    let range_req = Request::builder()
      .method(Method::GET)
      .uri("/")
      .header("Range", "bytes=0-15")
      .body(Vec::new())
      .unwrap();
    let range_resp = serve_mix_file(&wav_path, &range_req);
    assert_eq!(range_resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
      range_resp.headers().get("content-range").unwrap(),
      &format!("bytes 0-15/{total}")
    );
    assert_eq!(range_resp.body().as_ref(), &expected[0..=15]);

    let bad_range = Request::builder()
      .method(Method::GET)
      .uri("/")
      .header("Range", "bytes=99999-")
      .body(Vec::new())
      .unwrap();
    assert_eq!(serve_mix_file(&wav_path, &bad_range).status(), StatusCode::RANGE_NOT_SATISFIABLE);

    let head_req = Request::builder().method(Method::HEAD).uri("/").body(Vec::new()).unwrap();
    let head_resp = serve_mix_file(&wav_path, &head_req);
    assert_eq!(head_resp.status(), StatusCode::OK);
    assert!(head_resp.body().is_empty());
    assert_eq!(head_resp.headers().get("content-length").unwrap(), &total.to_string());

    let put_req = Request::builder().method(Method::PUT).uri("/").body(Vec::new()).unwrap();
    assert_eq!(serve_mix_file(&wav_path, &put_req).status(), StatusCode::METHOD_NOT_ALLOWED);

    let big_total = MAX_RANGE_CHUNK * 4;
    assert_eq!(
      parse_byte_range("bytes=0-999999999", big_total),
      Some((0, MAX_RANGE_CHUNK - 1))
    );
  }
}
