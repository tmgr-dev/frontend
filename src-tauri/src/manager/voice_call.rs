//! Authenticated WebSocket bridge for Manager Voice Call (`/api/voice-call/ws`).
//! Keeps the Bearer JWT in the HTTP upgrade header and out of URL query strings.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use super::relay::auth::validate_trusted_origin;
use super::stt;
use super::{emit_to_manager_windows, is_manager_label, ManagerState};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const AUTH_REFRESH_TIMEOUT: Duration = Duration::from_secs(4);
const TOKEN_LIMIT: usize = 8 << 10;
const OUTBOUND_QUEUE_CAPACITY: usize = 256;
const VOICE_CALL_SAMPLE_RATE: u32 = 24_000;
pub const VOICE_CALL_AUTH_REFRESH_EVENT: &str = "manager://voice-call-auth-refresh";

pub(crate) fn denoise_audio_append_payload<F>(payload: &str, denoise_fn: F) -> Option<String>
where
  F: FnOnce(&[i16], u32) -> Result<Vec<i16>, String>,
{
  if !payload.contains("\"audio.append\"") {
    return None;
  }
  let mut value: serde_json::Value = serde_json::from_str(payload).ok()?;
  let obj = value.as_object_mut()?;
  if obj.get("type").and_then(|v| v.as_str()) != Some("audio.append") {
    return None;
  }
  let b64 = obj.get("pcm16_b64").and_then(|v| v.as_str())?;
  let raw = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
  if raw.is_empty() || raw.len() % 2 != 0 {
    return None;
  }
  let pcm16: Vec<i16> = raw.as_chunks::<2>().0.iter().map(|&c| i16::from_le_bytes(c)).collect();
  let clean = denoise_fn(&pcm16, VOICE_CALL_SAMPLE_RATE).ok()?;
  if clean.is_empty() {
    return None;
  }
  let mut out_bytes = Vec::with_capacity(clean.len() * 2);
  for s in clean {
    out_bytes.extend_from_slice(&s.to_le_bytes());
  }
  let encoded = base64::engine::general_purpose::STANDARD.encode(out_bytes);
  obj.insert("pcm16_b64".to_owned(), serde_json::Value::String(encoded));
  serde_json::to_string(&value).ok()
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceCallMessageEvent {
  pub conn_id: String,
  pub payload: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceCallCloseEvent {
  pub conn_id: String,
  pub code: Option<u16>,
  pub reason: Option<String>,
  pub error: Option<String>,
}

enum Outbound {
  Text(String),
  Close,
}

struct ActiveCall {
  conn_id: String,
  tx: mpsc::Sender<Outbound>,
  task: JoinHandle<()>,
}

#[derive(Default)]
pub struct VoiceCallManager {
  seq: AtomicU64,
  latest_gen: AtomicU64,
  active: Mutex<Option<ActiveCall>>,
}

impl VoiceCallManager {
  pub fn new() -> Self {
    Self::default()
  }

  fn reserve_gen(&self) -> u64 {
    self.latest_gen.fetch_add(1, Ordering::SeqCst) + 1
  }

  fn is_current_gen(&self, gen: u64) -> bool {
    self.latest_gen.load(Ordering::SeqCst) == gen
  }

  fn next_id(&self) -> String {
    let n = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
    format!("vc_conn_{n}")
  }

  fn install_if_current(&self, gen: u64, next: ActiveCall) -> Result<(), ActiveCall> {
    let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
    if !self.is_current_gen(gen) {
      return Err(next);
    }
    let prev = guard.replace(next);
    drop(guard);
    if let Some(old) = prev {
      let _ = old.tx.try_send(Outbound::Close);
      old.task.abort();
    }
    Ok(())
  }

  fn clear_if(&self, conn_id: &str) {
    let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_some_and(|a| a.conn_id == conn_id) {
      *guard = None;
    }
  }

  pub fn send(&self, conn_id: &str, payload: String) -> Result<(), String> {
    let tx = {
      let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
      match guard.as_ref() {
        Some(active) if active.conn_id == conn_id => active.tx.clone(),
        _ => return Err("voice call connection is not active".to_owned()),
      }
    };
    tx.try_send(Outbound::Text(payload)).map_err(|_| "voice call send queue is full or closed".to_owned())
  }

  pub fn close(&self, conn_id: Option<&str>) {
    let prev = {
      let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
      let matches = match (guard.as_ref(), conn_id) {
        (Some(_), None) => true,
        (Some(active), Some(id)) => active.conn_id == id,
        (None, _) => false,
      };
      if matches { guard.take() } else { None }
    };
    if let Some(old) = prev {
      let _ = old.tx.try_send(Outbound::Close);
      old.task.abort();
    }
  }
}

pub(crate) fn build_ws_url(api_base: &str) -> Result<String, String> {
  let origin = validate_trusted_origin(api_base)?;
  let ws_origin = if let Some(rest) = origin.strip_prefix("https://") {
    format!("wss://{rest}")
  } else if let Some(rest) = origin.strip_prefix("http://") {
    format!("ws://{rest}")
  } else {
    return Err("unsupported API scheme for voice call".to_owned());
  };
  Ok(format!("{ws_origin}/api/voice-call/ws"))
}

pub(crate) fn build_ws_request(
  ws_url: &str,
  token: &str,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, String> {
  let trimmed = token.trim();
  if trimmed.is_empty() || trimmed.len() > TOKEN_LIMIT {
    return Err("missing or invalid login token".to_owned());
  }
  let auth_val = HeaderValue::from_str(&format!("Bearer {trimmed}"))
    .map_err(|_| "login token contains invalid header characters".to_owned())?;
  let mut req = ws_url.into_client_request().map_err(|_| "invalid voice call WebSocket URL".to_owned())?;
  req.headers_mut().insert("Authorization", auth_val);
  Ok(req)
}

fn voice_call_of<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<VoiceCallManager>, String> {
  app.try_state::<ManagerState>()
    .map(|m| m.voice_call.clone())
    .ok_or_else(|| "the manager chat is not running".to_owned())
}

fn pick_credentials(
  caller_base: Option<String>,
  caller_token: Option<String>,
  stored: Option<(String, String)>,
) -> Result<(String, String), String> {
  let caller_token = caller_token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
  let caller_base = caller_base.map(|b| b.trim().to_owned()).filter(|b| !b.is_empty());

  if let Some(tok) = caller_token {
    if let Some(base) = caller_base.or_else(|| stored.map(|(b, _)| b)) {
      return Ok((base, tok));
    }
    return Err("sign in to TMGR to start a voice call".to_owned());
  }

  if let Some((stored_base, stored_token)) = stored {
    return Ok((stored_base, stored_token));
  }

  Err("sign in to TMGR to start a voice call".to_owned())
}

fn resolve_credentials<R: Runtime>(
  app: &AppHandle<R>,
  api_base: Option<String>,
  token: Option<String>,
) -> Result<(String, String), String> {
  let stored = app
    .try_state::<ManagerState>()
    .and_then(|state| state.switch.auth_credentials());
  pick_credentials(api_base, token, stored)
}

#[tauri::command]
pub async fn manager_voice_call_auth_token<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  force_refresh: Option<bool>,
  sync_only: Option<bool>,
) -> Result<Option<String>, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let (switch, auth_notify) = app
    .try_state::<ManagerState>()
    .map(|m| (m.switch.clone(), m.auth_notify.clone()))
    .ok_or_else(|| "the manager chat is not running".to_owned())?;

  let is_sync_only = sync_only.unwrap_or(false);
  if force_refresh.unwrap_or(false) || is_sync_only {
    let notified = auth_notify.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();
    let _ = tauri::Emitter::emit_to(
      &app,
      "main",
      VOICE_CALL_AUTH_REFRESH_EVENT,
      serde_json::json!({ "syncOnly": is_sync_only }),
    );
    let _ = tokio::time::timeout(AUTH_REFRESH_TIMEOUT, notified).await;
  }

  Ok(switch.auth_credentials().map(|(_, token)| token))
}

#[tauri::command]
pub async fn manager_voice_call_connect<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  api_base: Option<String>,
  token: Option<String>,
) -> Result<String, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let manager = voice_call_of(&app)?;
  let gen = manager.reserve_gen();
  let (resolved_base, resolved_token) = resolve_credentials(&app, api_base, token)?;
  let ws_url = build_ws_url(&resolved_base)?;
  let request = build_ws_request(&ws_url, &resolved_token)?;

  let (ws_stream, _) = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request))
    .await
    .map_err(|_| "voice call connection timed out".to_owned())?
    .map_err(|e| match e {
      tokio_tungstenite::tungstenite::Error::Http(resp) => {
        format!("voice call handshake rejected (HTTP {})", resp.status().as_u16())
      }
      _ => "could not connect to voice call service".to_owned(),
    })?;

  if !manager.is_current_gen(gen) {
    let (mut write, _) = ws_stream.split();
    let _ = write.send(Message::Close(None)).await;
    return Err("voice call connection superseded".to_owned());
  }

  let conn_id = manager.next_id();
  let (tx, mut rx) = mpsc::channel::<Outbound>(OUTBOUND_QUEUE_CAPACITY);
  let (mut write, mut read) = ws_stream.split();

  let emit_app = app.clone();
  let emit_id = conn_id.clone();
  let cleanup_mgr = manager.clone();

  let sync_app = app.clone();
  let _ = tauri::async_runtime::spawn_blocking(move || stt::sync_denoise_enabled(&sync_app)).await;

  let task = tokio::spawn(async move {
    let mut close_code: Option<u16> = None;
    let mut close_reason: Option<String> = None;
    let mut close_error: Option<String> = None;
    let mut active_denoiser: Option<stt::denoiser::StreamingDenoiser> = None;
    let mut denoiser_load_attempted = false;

    loop {
      tokio::select! {
        outbound = rx.recv() => {
          match outbound {
            Some(Outbound::Text(text)) => {
              let out_text = if stt::is_denoise_enabled(&emit_app) {
                if active_denoiser.is_none() && !denoiser_load_attempted {
                  denoiser_load_attempted = true;
                  active_denoiser = stt::open_streaming_denoiser(&emit_app);
                }
                match active_denoiser.as_ref() {
                  Some(d) => denoise_audio_append_payload(&text, |pcm, sr| d.process_pcm16(pcm, sr))
                    .unwrap_or(text),
                  None => text,
                }
              } else {
                if active_denoiser.is_some() {
                  active_denoiser = None;
                }
                denoiser_load_attempted = false;
                text
              };
              if write.send(Message::Text(out_text.into())).await.is_err() {
                close_error = Some("voice call send failed".to_owned());
                break;
              }
            }
            Some(Outbound::Close) | None => {
              let _ = write.send(Message::Close(None)).await;
              break;
            }
          }
        }
        incoming = read.next() => {
          match incoming {
            Some(Ok(Message::Text(text))) => {
              emit_to_manager_windows(
                &emit_app,
                "manager://voice-call-message",
                VoiceCallMessageEvent { conn_id: emit_id.clone(), payload: text.to_string() },
              );
            }
            Some(Ok(Message::Ping(data))) => {
              let _ = write.send(Message::Pong(data)).await;
            }
            Some(Ok(Message::Close(frame))) => {
              if let Some(f) = frame {
                close_code = Some(u16::from(f.code));
                if !f.reason.is_empty() {
                  close_reason = Some(f.reason.to_string());
                }
              }
              break;
            }
            Some(Ok(_)) => {}
            Some(Err(_)) => {
              close_error = Some("voice call connection dropped".to_owned());
              break;
            }
            None => break,
          }
        }
      }
    }

    cleanup_mgr.clear_if(&emit_id);
    emit_to_manager_windows(
      &emit_app,
      "manager://voice-call-close",
      VoiceCallCloseEvent {
        conn_id: emit_id,
        code: close_code,
        reason: close_reason,
        error: close_error,
      },
    );
  });

  if let Err(stale) = manager.install_if_current(gen, ActiveCall { conn_id: conn_id.clone(), tx, task }) {
    let _ = stale.tx.try_send(Outbound::Close);
    stale.task.abort();
    return Err("voice call connection superseded".to_owned());
  }
  Ok(conn_id)
}

#[tauri::command]
pub async fn manager_voice_call_send<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  conn_id: String,
  payload: String,
) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  voice_call_of(&app)?.send(&conn_id, payload)
}

#[tauri::command]
pub async fn manager_voice_call_close<R: Runtime>(
  window: tauri::Webview<R>,
  app: AppHandle<R>,
  conn_id: Option<String>,
) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  voice_call_of(&app)?.close(conn_id.as_deref());
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use tokio::net::TcpListener;

  #[test]
  fn builds_wss_url_for_trusted_origin() {
    assert_eq!(
      build_ws_url("https://api.tmgr.dev/api/").unwrap(),
      "wss://api.tmgr.dev/api/voice-call/ws"
    );
    assert_eq!(
      build_ws_url("https://api.tmgr.dev").unwrap(),
      "wss://api.tmgr.dev/api/voice-call/ws"
    );
  }

  #[test]
  fn rejects_untrusted_origins() {
    for bad in [
      "https://evil.example.com",
      "http://api.tmgr.dev",
      "https://api.tmgr.dev/?token=secret",
      "not-a-url",
    ] {
      assert!(build_ws_url(bad).is_err(), "{bad}");
    }
  }

  #[test]
  fn request_sets_bearer_header_and_never_leaks_token_in_error() {
    let req = build_ws_request("wss://api.tmgr.dev/api/voice-call/ws", "tok_abc_123").unwrap();
    assert_eq!(req.headers().get("Authorization").unwrap(), "Bearer tok_abc_123");
    assert!(!req.uri().to_string().contains("tok_abc_123"));

    let bad_tok = "tok_secret\r\nEvil: 1";
    let err = build_ws_request("wss://api.tmgr.dev/api/voice-call/ws", bad_tok).unwrap_err();
    assert!(!err.contains("tok_secret"));
    assert!(build_ws_request("wss://api.tmgr.dev/api/voice-call/ws", "   ").is_err());
  }

  #[tokio::test]
  #[allow(clippy::result_large_err)]
  async fn connects_with_authorization_header_over_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let ws_url = build_ws_url(&format!("http://127.0.0.1:{}/api/", addr.port())).unwrap();
    assert_eq!(ws_url, format!("ws://127.0.0.1:{}/api/voice-call/ws", addr.port()));

    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let seen_auth = Arc::new(Mutex::new(None::<String>));
      let seen_clone = seen_auth.clone();
      let mut ws = tokio_tungstenite::accept_hdr_async(
        stream,
        move |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
              resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
          let auth = req
            .headers()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);
          *seen_clone.lock().unwrap() = auth;
          Ok(resp)
        },
      )
      .await
      .unwrap();
      let msg = ws.next().await.unwrap().unwrap();
      ws.send(msg).await.unwrap();
      let _ = ws.close(None).await;
      let captured = seen_auth.lock().unwrap().clone();
      captured
    });

    let req = build_ws_request(&ws_url, "jwt_test_token").unwrap();
    let (mut client, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    client.send(Message::Text(r#"{"type":"call.start"}"#.into())).await.unwrap();
    let echoed = client.next().await.unwrap().unwrap();
    assert_eq!(echoed.into_text().unwrap(), r#"{"type":"call.start"}"#);
    let _ = client.close(None).await;

    let auth_header = server.await.unwrap();
    assert_eq!(auth_header.as_deref(), Some("Bearer jwt_test_token"));
  }

  #[test]
  fn pick_credentials_prefers_fresh_caller_token_over_stale_stored() {
    let stored = Some(("https://stored.tmgr.dev".to_owned(), "stale_tok".to_owned()));

    assert_eq!(
      pick_credentials(
        Some("https://api.tmgr.dev".to_owned()),
        Some("  fresh_tok  ".to_owned()),
        stored.clone(),
      )
      .unwrap(),
      ("https://api.tmgr.dev".to_owned(), "fresh_tok".to_owned())
    );

    assert_eq!(
      pick_credentials(None, Some("fresh_tok".to_owned()), stored.clone()).unwrap(),
      ("https://stored.tmgr.dev".to_owned(), "fresh_tok".to_owned())
    );

    assert_eq!(
      pick_credentials(Some("https://api.tmgr.dev".to_owned()), None, stored.clone()).unwrap(),
      ("https://stored.tmgr.dev".to_owned(), "stale_tok".to_owned())
    );

    assert_eq!(
      pick_credentials(Some("https://api.tmgr.dev".to_owned()), Some("   ".to_owned()), stored)
        .unwrap(),
      ("https://stored.tmgr.dev".to_owned(), "stale_tok".to_owned())
    );

    assert!(pick_credentials(Some("https://api.tmgr.dev".to_owned()), None, None).is_err());
    assert!(pick_credentials(None, Some("fresh_tok".to_owned()), None).is_err());
  }

  #[test]
  fn denoise_audio_append_rewrites_pcm_and_ignores_other_frames() {
    assert!(denoise_audio_append_payload(r#"{"type":"call.start"}"#, |_, _| unreachable!()).is_none());

    let input_pcm: [i16; 4] = [100, -200, 300, -400];
    let mut raw = Vec::new();
    for s in input_pcm {
      raw.extend_from_slice(&s.to_le_bytes());
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&raw);
    let payload = serde_json::json!({ "type": "audio.append", "pcm16_b64": b64 }).to_string();

    let out = denoise_audio_append_payload(&payload, |samples, sr| {
      assert_eq!(sr, 24_000);
      assert_eq!(samples, &input_pcm);
      Ok(samples.iter().map(|s| s / 2).collect())
    })
    .unwrap();

    let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(parsed["type"], "audio.append");
    let decoded = base64::engine::general_purpose::STANDARD
      .decode(parsed["pcm16_b64"].as_str().unwrap())
      .unwrap();
    let out_pcm: Vec<i16> = decoded.as_chunks::<2>().0.iter().map(|&c| i16::from_le_bytes(c)).collect();
    assert_eq!(out_pcm, vec![50, -100, 150, -200]);

    assert!(denoise_audio_append_payload(&payload, |_, _| Err("boom".to_owned())).is_none());
  }
}
