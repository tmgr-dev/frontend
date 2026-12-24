use std::fs;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, Runtime};
use tmgr_ipc::endpoint;
use tmgr_ipc::server::accept_check;
use tmgr_ipc::stt::{
  prepare_server_dir, read_line_limited, socket_endpoint, stt_dir, token_ok, write_line, SttRequest, SttResponse,
  PROTO, SOCK, UNAUTHORIZED,
};

use super::engine::LangMode;
use super::pack::{self, ModelId};
use super::{cloud, denoiser, denoiser_installed, dir_of, engine, engine_of, offline_denoiser_of, pcm16_to_f32};

const READ_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_WAV_BYTES: u64 = 100 * 1024 * 1024;
const CHUNK_SECONDS: usize = 55;

pub struct SttIpcServer {
  stop: Arc<AtomicBool>,
  sock: PathBuf,
}

impl Drop for SttIpcServer {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::SeqCst);
    let _ = UnixStream::connect(&self.sock);
    let _ = fs::remove_file(&self.sock);
  }
}

pub fn setup<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
  let dir = stt_dir().map_err(|e| e.to_string())?;
  let server = start(app.clone(), &dir).map_err(|e| e.to_string())?;
  app.manage(server);
  Ok(())
}

fn start<R: Runtime>(app: AppHandle<R>, dir: &Path) -> io::Result<SttIpcServer> {
  tmgr_ipc::dirs::ensure_private_dir(dir)?;
  let listener = endpoint::bind(&socket_endpoint(dir))?;
  let token = prepare_server_dir(dir)?;
  let stop = Arc::new(AtomicBool::new(false));
  let flag = stop.clone();
  std::thread::Builder::new().name("stt-ipc-accept".into()).spawn(move || {
    for conn in listener.incoming() {
      if flag.load(Ordering::SeqCst) {
        break;
      }
      let Ok(stream) = conn else {
        std::thread::sleep(Duration::from_millis(50));
        continue;
      };
      let (app, token) = (app.clone(), token.clone());
      let _ = std::thread::Builder::new().name("stt-ipc-conn".into()).spawn(move || {
        handle(stream, &app, &token);
      });
    }
  })?;
  Ok(SttIpcServer { stop, sock: dir.join(SOCK) })
}

fn handle<R: Runtime>(stream: UnixStream, app: &AppHandle<R>, token: &str) {
  if accept_check(&stream).is_err() {
    return;
  }
  let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
  let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
  let resp = match read_line_limited(&stream) {
    Ok(Some(line)) => match serde_json::from_slice::<SttRequest>(&line) {
      Ok(req) if !token_ok(token, &req.token) => SttResponse::err(UNAUTHORIZED),
      Ok(req) if req.v != PROTO => SttResponse::err("unsupported protocol version"),
      Ok(req) => transcribe_request(app, &req),
      Err(_) => SttResponse::err("bad request"),
    },
    Ok(None) => return,
    Err(e) => SttResponse::err(e.to_string()),
  };
  let _ = write_line(&mut &stream, &resp);
}

fn resolve_model<R: Runtime>(app: &AppHandle<R>, requested: Option<&str>, configured: &str) -> Result<ModelId, String> {
  match requested.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
    None | Some("") => ModelId::parse(Some(configured)),
    Some("gigaam") => Ok(ModelId::GigaAm),
    Some("whisper") => {
      let preferred = [ModelId::Turbo, ModelId::Medium, ModelId::Small, ModelId::Base, ModelId::Tiny];
      for candidate in preferred {
        if let Ok(dir) = dir_of(app, candidate) {
          if pack::is_installed(&dir, pack::spec(candidate).files) {
            return Ok(candidate);
          }
        }
      }
      Err("no Whisper model is installed in TMGR Desktop".to_owned())
    }
    Some(other) => ModelId::parse(Some(other)),
  }
}

fn read_pcm16_wav(path: &Path) -> Result<(u32, Vec<i16>), String> {
  let meta = fs::metadata(path).map_err(|e| format!("cannot read audio file: {e}"))?;
  if !meta.is_file() {
    return Err("audio path is not a regular file".to_owned());
  }
  if meta.len() > MAX_WAV_BYTES {
    return Err(format!("audio file exceeds {} MB limit", MAX_WAV_BYTES / (1024 * 1024)));
  }
  let bytes = fs::read(path).map_err(|e| format!("failed to read wav: {e}"))?;
  if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
    return Err("invalid WAV header".to_owned());
  }
  let mut pos = 12usize;
  let mut sample_rate = 0u32;
  let mut channels = 0u16;
  let mut bits_per_sample = 0u16;
  let mut audio_format = 0u16;
  let mut data_slice: Option<&[u8]> = None;
  while pos + 8 <= bytes.len() {
    let id = &bytes[pos..pos + 4];
    let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
    let body_start = pos + 8;
    let body_end = body_start.saturating_add(size).min(bytes.len());
    if id == b"fmt " && body_end - body_start >= 16 {
      audio_format = u16::from_le_bytes(bytes[body_start..body_start + 2].try_into().unwrap());
      channels = u16::from_le_bytes(bytes[body_start + 2..body_start + 4].try_into().unwrap());
      sample_rate = u32::from_le_bytes(bytes[body_start + 4..body_start + 8].try_into().unwrap());
      bits_per_sample = u16::from_le_bytes(bytes[body_start + 14..body_start + 16].try_into().unwrap());
    } else if id == b"data" {
      data_slice = Some(&bytes[body_start..body_end]);
    }
    let advance = size + (size & 1);
    pos = body_start.saturating_add(advance);
  }
  if audio_format != 1 || channels != 1 || bits_per_sample != 16 || sample_rate != 16_000 {
    return Err(format!(
      "expected 16 kHz mono 16-bit PCM WAV (got format={audio_format}, ch={channels}, rate={sample_rate}, bits={bits_per_sample})"
    ));
  }
  let data = data_slice.ok_or_else(|| "WAV file missing data chunk".to_owned())?;
  let samples: Vec<i16> = data
    .as_chunks::<2>()
    .0
    .iter()
    .map(|c| i16::from_le_bytes(*c))
    .collect();
  if samples.is_empty() {
    return Err("WAV file contains no audio samples".to_owned());
  }
  Ok((sample_rate, samples))
}

fn transcribe_request<R: Runtime>(app: &AppHandle<R>, req: &SttRequest) -> SttResponse {
  if !engine::SUPPORTED {
    return SttResponse::err("local speech recognition is not supported on this platform");
  }
  let (sample_rate, mut samples) = match read_pcm16_wav(Path::new(&req.wav_path)) {
    Ok(v) => v,
    Err(e) => return SttResponse::err(e),
  };
  let duration_ms = (samples.len() as u64 * 1000) / u64::from(sample_rate);
  let settings = match cloud::load_settings(app) {
    Ok(s) => s,
    Err(e) => return SttResponse::err(e),
  };
  let model = match resolve_model(app, req.model.as_deref(), &settings.local_model) {
    Ok(m) => m,
    Err(e) => return SttResponse::err(e),
  };
  let lang = match LangMode::parse(req.lang.as_deref().or(Some(&settings.language))) {
    Ok(l) => l,
    Err(e) => return SttResponse::err(e),
  };

  let started = Instant::now();
  let mut denoised = false;
  if !req.no_denoise && denoiser::SUPPORTED && denoiser_installed(app).unwrap_or(false) {
    if let Ok(d) = offline_denoiser_of(app) {
      if let Ok(clean) = d.denoise_pcm16(&samples, sample_rate) {
        if !clean.is_empty() {
          samples = clean;
          denoised = true;
        }
      }
    }
  }

  let eng = match engine_of(app, model, lang) {
    Ok(e) => e,
    Err(e) => return SttResponse::err(e),
  };

  let chunk_samples = (sample_rate as usize) * CHUNK_SECONDS;
  let mut parts: Vec<String> = Vec::new();
  for chunk in samples.chunks(chunk_samples) {
    let f32_samples = pcm16_to_f32(chunk);
    match eng.transcribe(sample_rate as i32, &f32_samples) {
      Ok(piece) => {
        let trimmed = piece.trim();
        if !trimmed.is_empty() {
          parts.push(trimmed.to_owned());
        }
      }
      Err(e) => return SttResponse::err(e),
    }
  }

  SttResponse {
    ok: true,
    text: parts.join(" "),
    model: model.code().to_owned(),
    duration_ms,
    infer_ms: started.elapsed().as_millis() as u64,
    denoised,
    error: None,
  }
}
