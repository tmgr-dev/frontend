use crate::dirs::{check_private_dir, ensure_private_dir};
use crate::endpoint::{self, Endpoint};
use crate::secret;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const PROTO: u32 = 1;
pub const SOCK: &str = "stt.sock";
pub const TOKEN: &str = "stt.token";
pub const MAX_LINE: usize = 64 * 1024;
pub const UNAUTHORIZED: &str = "unauthorized";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SttRequest {
    pub v: u32,
    pub token: String,
    pub wav_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(default)]
    pub no_denoise: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SttResponse {
    pub ok: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub infer_ms: u64,
    #[serde(default)]
    pub denoised: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl SttResponse {
    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            text: String::new(),
            model: String::new(),
            duration_ms: 0,
            infer_ms: 0,
            denoised: false,
            error: Some(msg.into()),
        }
    }
}

pub fn stt_dir() -> io::Result<PathBuf> {
    if let Some(p) = std::env::var_os("TMGR_STT_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    #[cfg(target_os = "macos")]
    {
        Ok(home.join("Library/Application Support/dev.tmgr.desktop/stt"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let data = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));
        Ok(data.join("dev.tmgr.desktop/stt"))
    }
}

pub fn socket_endpoint(dir: &Path) -> Endpoint {
    Endpoint::Path(dir.join(SOCK))
}

pub fn prepare_server_dir(dir: &Path) -> io::Result<String> {
    ensure_private_dir(dir)?;
    let path = dir.join(TOKEN);
    let staged = dir.join(format!("{TOKEN}.new"));
    match fs::remove_file(&staged) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let token = secret::write_new(&staged)?;
    fs::rename(&staged, &path)?;
    Ok(token)
}

pub fn read_token(dir: &Path) -> io::Result<String> {
    check_private_dir(dir)?;
    let raw = fs::read_to_string(dir.join(TOKEN))?;
    Ok(raw.trim().to_owned())
}

pub fn token_ok(expected: &str, given: &str) -> bool {
    secret::eq(expected, given)
}

pub fn read_line_limited<R: Read>(r: R) -> io::Result<Option<Vec<u8>>> {
    let mut reader = BufReader::new(r.take(MAX_LINE as u64 + 1));
    let mut buf = Vec::new();
    reader.read_until(b'\n', &mut buf)?;
    if buf.is_empty() {
        return Ok(None);
    }
    if buf.len() > MAX_LINE {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("request too large (limit {MAX_LINE} bytes)"),
        ));
    }
    Ok(Some(buf))
}

pub fn write_line<W: Write, T: Serialize>(w: &mut W, value: &T) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() >= MAX_LINE {
        return Err(io::Error::other(format!(
            "message too large (limit {MAX_LINE} bytes)"
        )));
    }
    bytes.push(b'\n');
    w.write_all(&bytes)?;
    w.flush()
}

pub fn call(dir: &Path, req: &mut SttRequest, timeout: Duration) -> io::Result<SttResponse> {
    let token = read_token(dir)?;
    req.v = PROTO;
    req.token = token;
    let ep = socket_endpoint(dir);
    let mut stream: UnixStream = endpoint::connect(&ep)?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    stream.set_read_timeout(Some(timeout))?;
    write_line(&mut stream, req)?;
    let Some(line) = read_line_limited(&stream)? else {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "desktop STT server closed connection without a response",
        ));
    };
    serde_json::from_slice::<SttResponse>(&line).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid STT response: {e}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::accept_check;
    use std::thread;

    #[test]
    fn stt_ipc_round_trip() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let stt_path = tmp.path().join("stt");
        let token = prepare_server_dir(&stt_path).unwrap();
        let listener = endpoint::bind(&socket_endpoint(&stt_path)).unwrap();
        let expected_token = token.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            accept_check(&stream).unwrap();
            let line = read_line_limited(&stream).unwrap().unwrap();
            let req: SttRequest = serde_json::from_slice(&line).unwrap();
            assert!(token_ok(&expected_token, &req.token));
            assert_eq!(req.wav_path, "/tmp/test.wav");
            assert_eq!(req.model.as_deref(), Some("gigaam"));
            let resp = SttResponse {
                ok: true,
                text: "hello world".to_owned(),
                model: "gigaam".to_owned(),
                duration_ms: 1500,
                infer_ms: 120,
                denoised: true,
                error: None,
            };
            write_line(&mut stream, &resp).unwrap();
        });

        let mut req = SttRequest {
            v: PROTO,
            token: String::new(),
            wav_path: "/tmp/test.wav".to_owned(),
            model: Some("gigaam".to_owned()),
            lang: Some("auto".to_owned()),
            no_denoise: false,
        };
        let resp = call(&stt_path, &mut req, Duration::from_secs(5)).unwrap();
        assert!(resp.ok);
        assert_eq!(resp.text, "hello world");
        assert_eq!(resp.model, "gigaam");
        assert_eq!(resp.duration_ms, 1500);
        assert_eq!(resp.infer_ms, 120);
        assert!(resp.denoised);
        server.join().unwrap();
    }
}
