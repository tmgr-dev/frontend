use crate::out::{self, Style};
use clap::Args;
use serde::Serialize;
use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::Builder as TempBuilder;
use tmgr_core::error::{Error, Result};

const SUPPORTED_EXTS: &[&str] = &["wav", "mp3", "m4a", "ogg", "flac", "mp4", "mov", "webm"];
const TARGET_SAMPLE_RATE: u32 = 16_000;
const HTTP_TIMEOUT: Duration = Duration::from_secs(180);
const IPC_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_HTTP_RESPONSE: usize = 8 * 1024 * 1024;

#[derive(Debug, Args)]
pub struct TranscribeArgs {
    /// Audio or video file to transcribe (.wav, .mp3, .m4a, .ogg, .flac, .mp4, .mov, .webm)
    pub file: PathBuf,
    /// Speech model: gigaam or whisper
    #[arg(long, value_parser = ["gigaam", "whisper"])]
    pub model: Option<String>,
    /// Language code (e.g. en, ru) or auto
    #[arg(long)]
    pub lang: Option<String>,
    /// Skip DPDFNet noise suppression
    #[arg(long)]
    pub no_denoise: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TranscribeOutput {
    pub text: String,
    pub model: String,
    pub duration_ms: u64,
    pub infer_ms: u64,
    pub denoised: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavInfo {
    pub audio_format: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub data_len: usize,
    pub duration_ms: u64,
}

impl WavInfo {
    pub fn is_16k_mono_pcm16(&self) -> bool {
        self.audio_format == 1
            && self.channels == 1
            && self.sample_rate == TARGET_SAMPLE_RATE
            && self.bits_per_sample == 16
    }
}

pub fn run(args: &TranscribeArgs, json: bool, no_color: bool, verbose: bool) -> i32 {
    match execute(args) {
        Ok(result) => match format_output(&result, json) {
            Ok(rendered) => {
                if !rendered.is_empty() {
                    println!("{rendered}");
                }
                0
            }
            Err(e) => {
                let style = if json {
                    Style::off()
                } else {
                    out::stderr_style(no_color)
                };
                out::print_error(json, verbose, style, &e)
            }
        },
        Err(e) => {
            let style = if json {
                Style::off()
            } else {
                out::stderr_style(no_color)
            };
            out::print_error(json, verbose, style, &e)
        }
    }
}

pub fn format_output(result: &TranscribeOutput, json: bool) -> Result<String> {
    if json {
        serde_json::to_string(result).map_err(|e| Error::internal(e.to_string()))
    } else {
        Ok(result.text.clone())
    }
}

pub fn detect_format(path: &Path) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .ok_or_else(|| {
            Error::usage(format!(
                "cannot detect audio format for '{}' (supported: {})",
                path.display(),
                SUPPORTED_EXTS.join(", ")
            ))
        })?;
    if !SUPPORTED_EXTS.contains(&ext.as_str()) {
        return Err(Error::usage(format!(
            "unsupported audio/video format '.{ext}' (supported: {})",
            SUPPORTED_EXTS.join(", ")
        )));
    }
    Ok(ext)
}

pub fn parse_wav_info(bytes: &[u8]) -> std::result::Result<WavInfo, String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid WAV file: missing RIFF/WAVE header".to_owned());
    }
    let mut pos = 12usize;
    let mut fmt_found = false;
    let mut audio_format = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut data_len: Option<usize> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        if id == b"fmt " {
            if body_end - body_start < 16 {
                return Err("invalid WAV file: truncated fmt chunk".to_owned());
            }
            audio_format =
                u16::from_le_bytes(bytes[body_start..body_start + 2].try_into().unwrap());
            channels =
                u16::from_le_bytes(bytes[body_start + 2..body_start + 4].try_into().unwrap());
            sample_rate =
                u32::from_le_bytes(bytes[body_start + 4..body_start + 8].try_into().unwrap());
            bits_per_sample =
                u16::from_le_bytes(bytes[body_start + 14..body_start + 16].try_into().unwrap());
            fmt_found = true;
        } else if id == b"data" {
            data_len = Some(body_end - body_start);
        }
        let advance = size + (size & 1);
        pos = body_start.saturating_add(advance);
    }

    if !fmt_found {
        return Err("invalid WAV file: missing fmt chunk".to_owned());
    }
    let data_len = data_len.ok_or_else(|| "invalid WAV file: missing data chunk".to_owned())?;
    if channels == 0 || sample_rate == 0 || bits_per_sample == 0 {
        return Err("invalid WAV file: zero channel count, sample rate, or bit depth".to_owned());
    }
    let bytes_per_frame = usize::from(channels) * usize::from(bits_per_sample / 8).max(1);
    let frames = (data_len / bytes_per_frame) as u64;
    let duration_ms = (frames * 1000) / u64::from(sample_rate);
    Ok(WavInfo {
        audio_format,
        channels,
        sample_rate,
        bits_per_sample,
        data_len,
        duration_ms,
    })
}

struct PreparedWav {
    path: PathBuf,
    _temp: Option<tempfile::NamedTempFile>,
    duration_ms: u64,
}

fn prepare_wav(input: &Path) -> Result<PreparedWav> {
    prepare_wav_with_ffmpeg(input, "ffmpeg")
}

fn prepare_wav_with_ffmpeg(input: &Path, ffmpeg_bin: &str) -> Result<PreparedWav> {
    let meta = fs::metadata(input).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            Error::usage(format!("file not found: {}", input.display()))
        } else {
            Error::usage(format!("cannot access '{}': {e}", input.display()))
        }
    })?;
    if !meta.is_file() {
        return Err(Error::usage(format!(
            "'{}' is not a regular file",
            input.display()
        )));
    }
    let ext = detect_format(input)?;
    if ext == "wav" {
        let bytes = fs::read(input)
            .map_err(|e| Error::usage(format!("failed to read '{}': {e}", input.display())))?;
        let info = parse_wav_info(&bytes).map_err(Error::usage)?;
        if info.is_16k_mono_pcm16() {
            let abs = fs::canonicalize(input).unwrap_or_else(|_| input.to_path_buf());
            return Ok(PreparedWav {
                path: abs,
                _temp: None,
                duration_ms: info.duration_ms,
            });
        }
    }
    convert_with_ffmpeg_bin(input, &ext, ffmpeg_bin)
}

fn convert_with_ffmpeg_bin(input: &Path, ext: &str, ffmpeg_bin: &str) -> Result<PreparedWav> {
    let temp = TempBuilder::new()
        .prefix("tmgr-transcribe-")
        .suffix(".wav")
        .tempfile()
        .map_err(|e| Error::internal(format!("failed to create temp WAV file: {e}")))?;
    let out_path = temp.path().to_path_buf();
    let status = Command::new(ffmpeg_bin)
        .args(["-v", "error", "-y", "-i"])
        .arg(input)
        .args(["-ac", "1", "-ar", "16000", "-f", "wav", "-acodec", "pcm_s16le"])
        .arg(&out_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                let mut err = Error::usage(format!(
                    "ffmpeg is required to transcribe .{ext} files, but was not found in PATH"
                ));
                err.hint = Some(
                    "Install ffmpeg (e.g. `brew install ffmpeg` on macOS or `apt install ffmpeg` on Linux), or pass a 16 kHz mono 16-bit PCM .wav file."
                        .to_owned(),
                );
                err
            } else {
                Error::internal(format!("failed to launch ffmpeg: {e}"))
            }
        })?;
    if !status.status.success() {
        let stderr = String::from_utf8_lossy(&status.stderr).trim().to_owned();
        return Err(Error::usage(if stderr.is_empty() {
            format!("ffmpeg failed to decode '{}'", input.display())
        } else {
            format!("ffmpeg failed to decode '{}': {stderr}", input.display())
        }));
    }
    let bytes = fs::read(&out_path)
        .map_err(|e| Error::internal(format!("failed to read converted WAV: {e}")))?;
    let info = parse_wav_info(&bytes).map_err(Error::internal)?;
    Ok(PreparedWav {
        path: out_path,
        _temp: Some(temp),
        duration_ms: info.duration_ms,
    })
}

fn execute(args: &TranscribeArgs) -> Result<TranscribeOutput> {
    let prepared = prepare_wav(&args.file)?;
    if let Some(url) = std::env::var("TMGR_STT_URL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        return transcribe_http(&url, &prepared, args);
    }
    transcribe_desktop_ipc(&prepared, args)
}

#[cfg(unix)]
fn transcribe_desktop_ipc(
    prepared: &PreparedWav,
    args: &TranscribeArgs,
) -> Result<TranscribeOutput> {
    let dir = tmgr_ipc::stt::stt_dir().map_err(|e| Error::internal(e.to_string()))?;
    let mut req = tmgr_ipc::stt::SttRequest {
        v: tmgr_ipc::stt::PROTO,
        token: String::new(),
        wav_path: prepared.path.to_string_lossy().into_owned(),
        model: args.model.clone(),
        lang: args.lang.clone(),
        no_denoise: args.no_denoise,
    };
    let resp = tmgr_ipc::stt::call(&dir, &mut req, IPC_TIMEOUT).map_err(|e| {
        let mut err = if matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
        ) {
            Error::internal("TMGR Desktop local STT service is not running")
        } else {
            Error::internal(format!("local STT IPC failed: {e}"))
        };
        err.hint = Some(
            "Start TMGR Desktop to use your installed GigaAM v4 + DPDFNet models, or set TMGR_STT_URL to an OpenAI-compatible STT endpoint (e.g. http://127.0.0.1:8000)."
                .to_owned(),
        );
        err
    })?;
    if !resp.ok {
        return Err(Error::internal(
            resp.error
                .unwrap_or_else(|| "local STT transcription failed".to_owned()),
        ));
    }
    Ok(TranscribeOutput {
        text: resp.text,
        model: resp.model,
        duration_ms: if resp.duration_ms > 0 {
            resp.duration_ms
        } else {
            prepared.duration_ms
        },
        infer_ms: resp.infer_ms,
        denoised: resp.denoised,
    })
}

#[cfg(not(unix))]
fn transcribe_desktop_ipc(
    _prepared: &PreparedWav,
    _args: &TranscribeArgs,
) -> Result<TranscribeOutput> {
    let mut err = Error::usage("TMGR_STT_URL is required on this platform");
    err.hint = Some(
        "Set TMGR_STT_URL to an OpenAI-compatible STT endpoint (e.g. http://127.0.0.1:8000)."
            .to_owned(),
    );
    Err(err)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HttpTarget {
    host_port: String,
    host_header: String,
    path: String,
}

fn parse_stt_http_url(raw: &str) -> Result<HttpTarget> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed.strip_prefix("http://").ok_or_else(|| {
        Error::usage(
            "TMGR_STT_URL must be an http:// URL (e.g. http://127.0.0.1:8000 or http://localhost:8000/v1)",
        )
    })?;
    let (authority, base_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err(Error::usage("invalid host in TMGR_STT_URL"));
    }
    let host_port = if authority.contains(':') {
        authority.to_owned()
    } else {
        format!("{authority}:80")
    };
    let clean_base = base_path.trim_end_matches('/');
    let path = if clean_base.ends_with("/audio/transcriptions") {
        clean_base.to_owned()
    } else if clean_base.ends_with("/v1") {
        format!("{clean_base}/audio/transcriptions")
    } else if clean_base.is_empty() {
        "/v1/audio/transcriptions".to_owned()
    } else {
        format!("{clean_base}/v1/audio/transcriptions")
    };
    Ok(HttpTarget {
        host_port,
        host_header: authority.to_owned(),
        path,
    })
}

fn build_multipart(boundary: &str, wav_bytes: &[u8], model: &str, lang: Option<&str>) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav_bytes.len() + 512);
    let push_field = |out: &mut Vec<u8>, name: &str, value: &str| {
        out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        out.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                .as_bytes(),
        );
    };
    push_field(&mut body, "model", model);
    if let Some(l) = lang
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "auto")
    {
        push_field(&mut body, "language", l);
    }
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n",
    );
    body.extend_from_slice(wav_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

fn transcribe_http(
    base_url: &str,
    prepared: &PreparedWav,
    args: &TranscribeArgs,
) -> Result<TranscribeOutput> {
    let target = parse_stt_http_url(base_url)?;
    let wav_bytes = fs::read(&prepared.path)
        .map_err(|e| Error::internal(format!("failed to read WAV file: {e}")))?;
    let model = args.model.as_deref().unwrap_or("whisper-1").to_owned();
    let boundary = "----tmgr-stt-boundary-9f3a7c1d";
    let body = build_multipart(boundary, &wav_bytes, &model, args.lang.as_deref());

    let started = Instant::now();
    let mut stream = TcpStream::connect(&target.host_port).map_err(|e| {
        Error::internal(format!(
            "could not connect to TMGR_STT_URL ({}): {e}",
            target.host_port
        ))
    })?;
    let _ = stream.set_write_timeout(Some(HTTP_TIMEOUT));
    let _ = stream.set_read_timeout(Some(HTTP_TIMEOUT));

    let mut req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: multipart/form-data; boundary={}\r\nContent-Length: {}\r\nConnection: close\r\n",
        target.path,
        target.host_header,
        boundary,
        body.len()
    );
    if let Ok(key) = std::env::var("TMGR_STT_API_KEY") {
        let key = key.trim();
        if !key.is_empty() {
            req.push_str(&format!("Authorization: Bearer {key}\r\n"));
        }
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .and_then(|()| stream.write_all(&body))
        .and_then(|()| stream.flush())
        .map_err(|e| Error::internal(format!("failed to send STT HTTP request: {e}")))?;

    let mut raw = Vec::new();
    stream
        .take(MAX_HTTP_RESPONSE as u64)
        .read_to_end(&mut raw)
        .map_err(|e| Error::internal(format!("failed to read STT HTTP response: {e}")))?;

    let infer_ms = started.elapsed().as_millis() as u64;
    let (status, resp_body) = parse_http_response(&raw)?;
    if !(200..300).contains(&status) {
        let snippet = String::from_utf8_lossy(&resp_body);
        return Err(Error::internal(format!(
            "STT endpoint returned HTTP {status}: {}",
            snippet.trim().chars().take(240).collect::<String>()
        )));
    }
    let text = extract_transcript_text(&resp_body);
    Ok(TranscribeOutput {
        text,
        model,
        duration_ms: prepared.duration_ms,
        infer_ms,
        denoised: false,
    })
}

fn parse_http_response(raw: &[u8]) -> Result<(u16, Vec<u8>)> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| Error::internal("malformed HTTP response from STT endpoint"))?;
    let head = std::str::from_utf8(&raw[..split])
        .map_err(|_| Error::internal("non-UTF-8 HTTP response header from STT endpoint"))?;
    let status_line = head
        .lines()
        .next()
        .ok_or_else(|| Error::internal("empty HTTP status line from STT endpoint"))?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::internal("invalid HTTP status code from STT endpoint"))?;
    let chunked = head.lines().any(|line| {
        line.split_once(':').is_some_and(|(k, v)| {
            k.eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        })
    });
    let body_bytes = &raw[split + 4..];
    let body = if chunked {
        decode_chunked(body_bytes)?
    } else {
        body_bytes.to_vec()
    };
    Ok((status, body))
}

fn decode_chunked(mut input: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(pos) = input.windows(2).position(|w| w == b"\r\n") {
        let size_str = std::str::from_utf8(&input[..pos])
            .map_err(|_| Error::internal("invalid chunked response from STT endpoint"))?
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let size = usize::from_str_radix(size_str, 16)
            .map_err(|_| Error::internal("invalid chunk size from STT endpoint"))?;
        input = &input[pos + 2..];
        if size == 0 {
            break;
        }
        if input.len() < size {
            return Err(Error::internal(
                "truncated chunked response from STT endpoint",
            ));
        }
        out.extend_from_slice(&input[..size]);
        input = &input[size..];
        if input.starts_with(b"\r\n") {
            input = &input[2..];
        }
    }
    Ok(out)
}

fn extract_transcript_text(body: &[u8]) -> String {
    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(body) {
        if let Some(t) = val.get("text").and_then(|v| v.as_str()) {
            return t.trim().to_owned();
        }
    }
    String::from_utf8_lossy(body).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn make_wav(sample_rate: u32, channels: u16, bits: u16, num_samples: usize) -> Vec<u8> {
        let data_len = (num_samples * usize::from(channels) * usize::from(bits / 8)) as u32;
        let byte_rate = sample_rate * u32::from(channels) * u32::from(bits / 8);
        let block_align = channels * (bits / 8);
        let riff_size = 36 + data_len;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        out.resize(44 + data_len as usize, 0);
        out
    }

    #[test]
    fn parses_16k_mono_pcm_wav_header() {
        let wav = make_wav(16_000, 1, 16, 24_000); // 1.5s
        let info = parse_wav_info(&wav).unwrap();
        assert!(info.is_16k_mono_pcm16());
        assert_eq!(info.sample_rate, 16_000);
        assert_eq!(info.channels, 1);
        assert_eq!(info.bits_per_sample, 16);
        assert_eq!(info.duration_ms, 1500);
    }

    #[test]
    fn parses_stereo_44k_wav_as_needing_conversion() {
        let wav = make_wav(44_100, 2, 16, 44_100); // 1.0s
        let info = parse_wav_info(&wav).unwrap();
        assert!(!info.is_16k_mono_pcm16());
        assert_eq!(info.duration_ms, 1000);
    }

    #[test]
    fn parses_wav_with_extra_junk_chunk() {
        let mut wav = Vec::new();
        let data_len = 32_000u32; // 1.0s at 16k mono 16-bit
        let junk_len = 5u32; // odd length tests word alignment padding
        let riff_size = 4 + (8 + 16) + (8 + junk_len + 1) + (8 + data_len);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&16_000u32.to_le_bytes());
        wav.extend_from_slice(&32_000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"JUNK");
        wav.extend_from_slice(&junk_len.to_le_bytes());
        wav.extend_from_slice(&[0u8; 6]); // 5 bytes + 1 pad byte
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.resize(wav.len() + data_len as usize, 0);

        let info = parse_wav_info(&wav).unwrap();
        assert!(info.is_16k_mono_pcm16());
        assert_eq!(info.duration_ms, 1000);
    }

    #[test]
    fn rejects_invalid_wav_headers() {
        assert!(parse_wav_info(b"not a wav").is_err());
        let mut no_data = make_wav(16_000, 1, 16, 0);
        no_data.truncate(36);
        assert!(parse_wav_info(&no_data).is_err());
    }

    #[test]
    fn detects_supported_formats_case_insensitively() {
        for ext in SUPPORTED_EXTS {
            let p = PathBuf::from(format!("clip.{}", ext.to_uppercase()));
            assert_eq!(detect_format(&p).unwrap(), *ext);
        }
        assert!(detect_format(Path::new("notes.txt")).is_err());
        assert!(detect_format(Path::new("no_extension")).is_err());
    }

    #[test]
    fn formats_plain_and_json_output() {
        let res = TranscribeOutput {
            text: "Deploy to Hetzner".to_owned(),
            model: "gigaam".to_owned(),
            duration_ms: 2100,
            infer_ms: 145,
            denoised: true,
        };
        assert_eq!(format_output(&res, false).unwrap(), "Deploy to Hetzner");
        let parsed: serde_json::Value =
            serde_json::from_str(&format_output(&res, true).unwrap()).unwrap();
        assert_eq!(
            parsed,
            serde_json::json!({
                "text": "Deploy to Hetzner",
                "model": "gigaam",
                "duration_ms": 2100,
                "infer_ms": 145,
                "denoised": true
            })
        );
    }

    #[test]
    fn missing_file_and_missing_ffmpeg_return_clear_errors() {
        let err = prepare_wav(Path::new("/nonexistent/tmgr-audio-missing.wav"))
            .err()
            .unwrap();
        assert!(err.message.contains("file not found"), "{}", err.message);

        let dir = tempfile::tempdir().unwrap();
        let mp3 = dir.path().join("sample.mp3");
        fs::write(&mp3, b"fake mp3").unwrap();
        let err = prepare_wav_with_ffmpeg(&mp3, "tmgr-nonexistent-ffmpeg-bin-xyz")
            .err()
            .unwrap();
        assert!(
            err.message.contains("ffmpeg is required"),
            "{}",
            err.message
        );
        assert!(err
            .hint
            .as_deref()
            .unwrap_or("")
            .contains("brew install ffmpeg"));
    }

    #[test]
    fn parses_stt_http_urls() {
        let t1 = parse_stt_http_url("http://127.0.0.1:8000").unwrap();
        assert_eq!(t1.host_port, "127.0.0.1:8000");
        assert_eq!(t1.path, "/v1/audio/transcriptions");

        let t2 = parse_stt_http_url("http://localhost:8000/v1/").unwrap();
        assert_eq!(t2.path, "/v1/audio/transcriptions");

        let t3 = parse_stt_http_url("http://127.0.0.1:9000/v1/audio/transcriptions").unwrap();
        assert_eq!(t3.path, "/v1/audio/transcriptions");

        assert!(parse_stt_http_url("ftp://127.0.0.1:8000").is_err());
    }

    #[test]
    fn transcribes_against_local_http_endpoint() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = stream.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(h_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..h_end]);
                    let content_len: usize = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            if k.eq_ignore_ascii_case("content-length") {
                                v.trim().parse().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if buf.len() >= h_end + 4 + content_len {
                        break;
                    }
                }
            }
            let req = String::from_utf8_lossy(&buf);
            assert!(req.starts_with("POST /v1/audio/transcriptions HTTP/1.1"));
            let body = r#"{"text":"hello from mock stt"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
            stream.flush().unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let wav_path = dir.path().join("clip.wav");
        fs::write(&wav_path, make_wav(16_000, 1, 16, 16_000)).unwrap();
        let prepared = prepare_wav(&wav_path).unwrap();
        let args = TranscribeArgs {
            file: wav_path,
            model: Some("whisper".to_owned()),
            lang: Some("en".to_owned()),
            no_denoise: false,
        };
        let out = transcribe_http(&format!("http://{addr}"), &prepared, &args).unwrap();
        assert_eq!(out.text, "hello from mock stt");
        assert_eq!(out.model, "whisper");
        assert_eq!(out.duration_ms, 1000);
        assert!(!out.denoised);
        srv.join().unwrap();
    }
}
