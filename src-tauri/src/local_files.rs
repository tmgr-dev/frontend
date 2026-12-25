use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

use tauri::http::{Method, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, Runtime};

use crate::local_move::{Moving, Permit};
use crate::local_workspaces;

pub const SCHEME: &str = "tmgrfile";
pub const MAX_BYTES: usize = 25 * 1024 * 1024;

/// `<code>/<key>` from the request path, percent-decoded. Keys are what the local API hands out
/// (`<uuid>/<sanitised name>`), so anything else — `..`, empty or odd segments — is refused.
pub fn parse_target(path: &str) -> Option<(String, String)> {
  let decoded = percent_decode(path.trim_start_matches('/'))?;
  let (code, key) = decoded.split_once('/')?;
  let valid_segment = |s: &str| {
    !s.is_empty()
      && s != "."
      && s != ".."
      && s.len() <= 160
      && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
  };
  if !valid_segment(code) || key.split('/').count() > 4 || !key.split('/').all(valid_segment) {
    return None;
  }
  Some((code.to_string(), key.to_string()))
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

pub fn content_type(key: &str) -> &'static str {
  let ext = key.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
  match ext.as_str() {
    "png" => "image/png",
    "jpg" | "jpeg" => "image/jpeg",
    "gif" => "image/gif",
    "webp" => "image/webp",
    "svg" => "image/svg+xml",
    "pdf" => "application/pdf",
    "txt" | "log" => "text/plain; charset=utf-8",
    "md" => "text/markdown; charset=utf-8",
    "json" => "application/json",
    "csv" => "text/csv; charset=utf-8",
    "zip" => "application/zip",
    "mp4" => "video/mp4",
    "mov" => "video/quicktime",
    _ => "application/octet-stream",
  }
}

fn respond(status: StatusCode, body: Vec<u8>, kind: &str) -> Response<Cow<'static, [u8]>> {
  Response::builder()
    .status(status)
    .header("Content-Type", kind)
    .header("Access-Control-Allow-Origin", "*")
    .header("Access-Control-Allow-Methods", "GET, PUT, DELETE, OPTIONS")
    .header("Access-Control-Allow-Headers", "Content-Type")
    // svg and html must never run as a document in the app's context.
    .header("Content-Security-Policy", "default-src 'none'; img-src 'self'; style-src 'unsafe-inline'")
    .header("X-Content-Type-Options", "nosniff")
    .body(Cow::Owned(body))
    .unwrap()
}

fn error(status: StatusCode, message: &str) -> Response<Cow<'static, [u8]>> {
  respond(status, message.as_bytes().to_vec(), "text/plain; charset=utf-8")
}

pub fn file_path(workspace_dir: &Path, key: &str) -> PathBuf {
  key.split('/').fold(workspace_dir.join("files"), |path, segment| path.join(segment))
}

/// Writes a new attachment. An empty body is refused: a webview that drops the body must fail loudly.
pub fn store(path: &Path, body: &[u8]) -> Result<(), (StatusCode, String)> {
  if body.is_empty() {
    return Err((StatusCode::BAD_REQUEST, "empty file body".into()));
  }
  if body.len() > MAX_BYTES {
    return Err((StatusCode::PAYLOAD_TOO_LARGE, "file is larger than 25 MB".into()));
  }
  if path.exists() {
    return Err((StatusCode::CONFLICT, "file already exists".into()));
  }
  path
    .parent()
    .map(fs::create_dir_all)
    .unwrap_or(Ok(()))
    .and_then(|_| fs::write(path, body))
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

/// Upload over IPC: WKWebView does not hand a fetch() body to a custom scheme handler, the raw IPC body
/// arrives intact. The target `<code>/<key>` travels in the `x-tmgr-target` header.
#[tauri::command]
pub async fn local_file_write<R: Runtime>(app: AppHandle<R>, request: tauri::ipc::Request<'_>) -> Result<(), String> {
  let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
    return Err("file body must be raw bytes".into());
  };
  let target = request
    .headers()
    .get("x-tmgr-target")
    .and_then(|v| v.to_str().ok())
    .and_then(parse_target)
    .ok_or("bad file path")?;
  let (code, key) = target;
  let moving = app.state::<Moving>().inner().clone();
  moving.check(&code)?;
  let workspace = local_workspaces::find(&app, &code)?;
  let path = file_path(Path::new(&workspace.path), &key);
  let body = body.clone();
  tauri::async_runtime::spawn_blocking(move || store_guarded(&moving, &code, &path, &body))
    .await
    .map_err(|e| e.to_string())?
    .map_err(|(_, message)| message)
}

/// The permit lasts for the whole write, so a freeze that follows waits for it and a write that
/// starts after the freeze is refused.
pub fn store_guarded(moving: &Moving, code: &str, path: &Path, body: &[u8]) -> Result<(), (StatusCode, String)> {
  let _permit = moving.permit(code).map_err(|message| (StatusCode::LOCKED, message))?;
  store(path, body)
}

fn write_permit(moving: &Moving, method: &Method, code: &str) -> Result<Option<Permit>, String> {
  if matches!(*method, Method::PUT | Method::DELETE) {
    moving.permit(code).map(Some)
  } else {
    Ok(None)
  }
}

pub fn handle<R: Runtime>(app: &AppHandle<R>, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
  if request.method() == Method::OPTIONS {
    return respond(StatusCode::NO_CONTENT, Vec::new(), "text/plain");
  }
  if let Some(recording_id) = crate::recorder::playback::parse_protocol_path(request.uri().path()) {
    return crate::recorder::playback::handle_protocol(app, &recording_id, request);
  }
  let Some((code, key)) = parse_target(request.uri().path()) else {
    return error(StatusCode::BAD_REQUEST, "bad file path");
  };
  let Ok(workspace) = local_workspaces::find(app, &code) else {
    return error(StatusCode::NOT_FOUND, "unknown workspace");
  };
  let path = file_path(Path::new(&workspace.path), &key);
  let Ok(_permit) = write_permit(&app.state::<Moving>(), request.method(), &code) else {
    return error(StatusCode::LOCKED, crate::local_move::MOVING);
  };
  match *request.method() {
    Method::GET | Method::HEAD => match fs::read(&path) {
      Ok(bytes) => respond(StatusCode::OK, bytes, content_type(&key)),
      Err(_) => error(StatusCode::NOT_FOUND, "file not found"),
    },
    Method::PUT => match store(&path, request.body()) {
      Ok(()) => respond(StatusCode::OK, Vec::new(), "text/plain"),
      Err((status, message)) => error(status, &message),
    },
    Method::DELETE => {
      let _ = fs::remove_file(&path);
      if let Some(dir) = path.parent() {
        let _ = fs::remove_dir(dir);
      }
      respond(StatusCode::NO_CONTENT, Vec::new(), "text/plain")
    }
    _ => error(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_keys_the_api_hands_out_are_accepted() {
    assert_eq!(
      parse_target("/personal/1f2e-abc/screenshot-2026.png"),
      Some(("personal".into(), "1f2e-abc/screenshot-2026.png".into()))
    );
    assert_eq!(parse_target("/personal/a/my%20file.png"), None);
    assert_eq!(parse_target("/personal/../../etc/passwd"), None);
    assert_eq!(parse_target("/personal/%2e%2e/secret"), None);
    assert_eq!(parse_target("/personal//x.png"), None);
    assert_eq!(parse_target("/personal"), None);
    assert_eq!(parse_target("/../x/y"), None);
  }

  #[test]
  fn files_stay_inside_the_workspace_files_folder() {
    let path = file_path(Path::new("/ws/personal"), "abc/x.png");
    assert_eq!(path, PathBuf::from("/ws/personal/files/abc/x.png"));
  }

  #[test]
  fn store_refuses_empty_bodies_and_overwrites() {
    let dir = std::env::temp_dir().join(format!("tmgr-files-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let path = file_path(&dir, "abc/notes.png");
    assert_eq!(store(&path, b"").unwrap_err().0, StatusCode::BAD_REQUEST);
    assert!(!path.exists());
    store(&path, b"png").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"png");
    assert_eq!(store(&path, b"again").unwrap_err().0, StatusCode::CONFLICT);
    let _ = fs::remove_dir_all(&dir);
  }

  #[test]
  fn file_writes_and_deletes_are_refused_while_the_workspace_moves() {
    let moving = Moving::default();
    let operation = moving.begin("personal").unwrap();
    assert!(write_permit(&moving, &Method::PUT, "personal").is_err());
    assert!(write_permit(&moving, &Method::DELETE, "personal").is_err());
    assert!(write_permit(&moving, &Method::GET, "personal").unwrap().is_none());
    assert!(write_permit(&moving, &Method::PUT, "work").unwrap().is_some());
    assert_eq!(moving.check("personal").unwrap_err(), "workspace is moving");

    let dir = std::env::temp_dir().join(format!("tmgr-files-guard-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let path = file_path(&dir, "abc/notes.png");
    assert_eq!(store_guarded(&moving, "personal", &path, b"png").unwrap_err().0, StatusCode::LOCKED);
    assert!(!path.exists());
    drop(operation);
    store_guarded(&moving, "personal", &path, b"png").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"png");
    let _ = fs::remove_dir_all(&dir);
  }

  #[test]
  fn active_content_is_served_inert() {
    assert_eq!(content_type("a/b.svg"), "image/svg+xml");
    assert_eq!(content_type("a/b.html"), "application/octet-stream");
    assert_eq!(content_type("a/b.PNG"), "image/png");
  }
}
