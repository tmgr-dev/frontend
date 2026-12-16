//! Real HTTP implementation of `Transport`. The wire sits behind `HttpClient` so tests never touch the network.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::Value;
use tmgr_chat_relay::api::{Auth, Request};

use super::ports::Transport;

const BODY_LIMIT: usize = 4 << 20;
const UNREACHABLE: &str = "relay unreachable";

pub struct HttpResponse {
  pub status: u16,
  pub retry_after: Option<String>,
  pub body: String,
}

pub trait HttpClient: Send + Sync {
  fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<String>) -> Result<HttpResponse, String>;

  fn send_within(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<String>, _timeout: Duration) -> Result<HttpResponse, String> {
    self.send(method, url, headers, body)
  }
}

pub trait LoginToken: Send + Sync {
  fn token(&self) -> Option<String>;
}

pub struct NoLogin;

impl LoginToken for NoLogin {
  fn token(&self) -> Option<String> {
    None
  }
}

#[derive(Default)]
pub struct ReqwestClient {
  client: OnceLock<reqwest::Client>,
  #[cfg(test)]
  builds: std::sync::atomic::AtomicUsize,
}

impl ReqwestClient {
  fn client(&self) -> Result<reqwest::Client, String> {
    if let Some(c) = self.client.get() {
      return Ok(c.clone());
    }
    crate::local_move::ensure_tls_provider();
    let built = reqwest::Client::builder()
      .connect_timeout(Duration::from_secs(5))
      .timeout(Duration::from_secs(20))
      .redirect(reqwest::redirect::Policy::none())
      .build()
      .map_err(|_| UNREACHABLE.to_owned())?;
    #[cfg(test)]
    self.builds.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Ok(self.client.get_or_init(|| built).clone())
  }

  fn run(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<String>, timeout: Option<Duration>) -> Result<HttpResponse, String> {
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| UNREACHABLE.to_owned())?;
    let client = self.client()?;
    let (url, headers) = (url.to_owned(), headers.to_vec());
    tauri::async_runtime::block_on(async move {
      let unreachable = |_| UNREACHABLE.to_owned();
      let mut req = client.request(method, url).header(reqwest::header::ACCEPT, "application/json");
      if let Some(t) = timeout {
        req = req.timeout(t);
      }
      for (name, value) in headers {
        req = req.header(name, value);
      }
      if let Some(b) = body {
        req = req.header(reqwest::header::CONTENT_TYPE, "application/json").body(b);
      }
      let mut resp = req.send().await.map_err(unreachable)?;
      let status = resp.status().as_u16();
      let retry_after = resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).map(str::to_owned);
      let mut out = Vec::new();
      while out.len() < BODY_LIMIT {
        match resp.chunk().await.map_err(unreachable)? {
          Some(chunk) => out.extend_from_slice(&chunk),
          None => break,
        }
      }
      Ok(HttpResponse { status, retry_after, body: String::from_utf8_lossy(&out).into_owned() })
    })
  }
}

impl HttpClient for ReqwestClient {
  fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<String>) -> Result<HttpResponse, String> {
    self.run(method, url, headers, body, None)
  }

  fn send_within(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<String>, timeout: Duration) -> Result<HttpResponse, String> {
    self.run(method, url, headers, body, Some(timeout))
  }
}

pub struct HttpTransport {
  base_url: String,
  login: Arc<dyn LoginToken>,
  client: Arc<dyn HttpClient>,
  ws: Option<Arc<tmgr_chat_relay::ws::WsClient>>,
}

fn is_loopback(host: &str) -> bool {
  matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// The origin only: request paths already carry `/api/chat-relay`.
pub(crate) fn checked_origin(base: &str) -> Result<String, String> {
  let url = url::Url::parse(base).map_err(|_| "the relay address is not valid".to_owned())?;
  let host = url.host_str().ok_or_else(|| "the relay address is not valid".to_owned())?;
  let secure = url.scheme() == "https" || (url.scheme() == "http" && is_loopback(host));
  if !secure || !url.username().is_empty() || url.password().is_some() {
    return Err("the relay address is not one this app trusts".to_owned());
  }
  Ok(match url.port() {
    Some(port) => format!("{}://{host}:{port}", url.scheme()),
    None => format!("{}://{host}", url.scheme()),
  })
}

impl HttpTransport {
  pub fn new(base_url: &str, login: Arc<dyn LoginToken>) -> Result<Self, String> {
    let origin = checked_origin(base_url)?;
    let ws = tmgr_chat_relay::ws::WsClient::new(&origin).ok().map(Arc::new);
    Ok(Self { base_url: origin, login, client: Arc::new(ReqwestClient::default()), ws })
  }

  pub fn with_client(base_url: &str, login: Arc<dyn LoginToken>, client: Arc<dyn HttpClient>) -> Result<Self, String> {
    Ok(Self { base_url: checked_origin(base_url)?, login, client, ws: None })
  }

  fn bearer(&self, auth: Auth, device_token: Option<&str>) -> Result<String, String> {
    let device = device_token.map(str::to_owned);
    let token = match auth {
      Auth::Login => self.login.token(),
      Auth::Device => device,
      Auth::DeviceOrLogin => device.or_else(|| self.login.token()),
      Auth::LoginOrOwnDevice => self.login.token().or(device),
    };
    token.filter(|t| !t.is_empty()).ok_or_else(|| "not signed in to the relay".to_owned())
  }
}

fn failure(resp: HttpResponse) -> String {
  if resp.status == 429 {
    if let Some(secs) = resp.retry_after.as_deref().and_then(|v| v.trim().parse::<u64>().ok()) {
      let mut body = match serde_json::from_str::<Value>(&resp.body) {
        Ok(Value::Object(map)) => map,
        _ => Default::default(),
      };
      body.insert("retry_after".into(), secs.into());
      return Value::Object(body).to_string();
    }
  }
  if resp.body.trim().is_empty() {
    format!("the relay answered HTTP {}", resp.status)
  } else {
    resp.body
  }
}

impl HttpTransport {
  fn exchange(&self, req: &Request, device_token: Option<&str>, timeout: Option<Duration>) -> Result<String, String> {
    if let Some(ws) = &self.ws {
      let ws_timeout = timeout.unwrap_or(tmgr_chat_relay::ws::WS_REQ_TIMEOUT);
      if let Some(res) = ws.intercept_request_within(req, device_token, ws_timeout) {
        return res;
      }
    }
    let bearer = self.bearer(req.auth, device_token)?;
    let url = format!("{}{}", self.base_url, req.path);
    let mut headers = vec![("Authorization", format!("Bearer {bearer}"))];
    headers.extend(req.headers.iter().map(|(k, v)| (*k, (*v).to_owned())));
    let body = req.body.as_ref().map(Value::to_string);
    let sent = match timeout {
      Some(t) => self.client.send_within(req.method.as_str(), &url, &headers, body, t),
      None => self.client.send(req.method.as_str(), &url, &headers, body),
    };
    let resp = sent.map_err(|_| UNREACHABLE.to_owned())?;
    if (200..300).contains(&resp.status) {
      Ok(resp.body)
    } else {
      Err(failure(resp))
    }
  }
}

impl Transport for HttpTransport {
  fn call(&self, req: &Request, device_token: Option<&str>) -> Result<String, String> {
    self.exchange(req, device_token, None)
  }

  fn call_within(&self, req: &Request, device_token: Option<&str>, timeout: Duration) -> Result<String, String> {
    self.exchange(req, device_token, Some(timeout))
  }

  fn ensure_push(&self, device_token: &str) {
    if let Some(ws) = &self.ws {
      ws.ensure_started(device_token);
    }
  }

  fn push_connected(&self) -> bool {
    self.ws.as_ref().is_some_and(|ws| ws.is_connected())
  }

  fn take_pushed_inbox(&self) -> Option<tmgr_chat_relay::api::Inbox> {
    self.ws.as_ref().and_then(|ws| ws.take_pushed_inbox())
  }

  fn take_needs_drain(&self) -> bool {
    self.ws.as_ref().is_some_and(|ws| ws.take_needs_drain())
  }

  fn wait_push(&self, timeout: Duration, stop: &dyn Fn() -> bool) -> Option<bool> {
    self.ws.as_ref().map(|ws| ws.wait_wake(timeout, stop))
  }

  fn supports_ephemeral(&self) -> bool {
    self.ws.as_ref().is_some_and(|ws| ws.supports_ephemeral())
  }

  fn try_send_ephemeral(&self, to: &str, body: &str) -> bool {
    self.ws.as_ref().is_some_and(|ws| ws.try_send_ephemeral(to, body))
  }

  fn take_ephemeral(&self) -> Option<tmgr_chat_relay::api::EphemeralFrame> {
    self.ws.as_ref().and_then(|ws| ws.take_ephemeral())
  }
}

#[cfg(test)]
mod tests {
  use std::sync::Mutex;

  use super::*;

  type Sent = (String, String, Vec<(String, String)>, Option<String>);

  struct Fake {
    reply: Mutex<Option<Result<HttpResponse, String>>>,
    sent: Mutex<Vec<Sent>>,
  }

  impl Fake {
    fn new(reply: Result<HttpResponse, String>) -> Arc<Self> {
      Arc::new(Self { reply: Mutex::new(Some(reply)), sent: Mutex::default() })
    }
  }

  impl HttpClient for Fake {
    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<String>) -> Result<HttpResponse, String> {
      let h = headers.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
      self.sent.lock().unwrap().push((method.into(), url.into(), h, body));
      self.reply.lock().unwrap().take().unwrap()
    }
  }

  struct Login(Option<&'static str>);

  impl LoginToken for Login {
    fn token(&self) -> Option<String> {
      self.0.map(str::to_owned)
    }
  }

  fn resp(status: u16, retry_after: Option<&str>, body: &str) -> Result<HttpResponse, String> {
    Ok(HttpResponse { status, retry_after: retry_after.map(str::to_owned), body: body.into() })
  }

  fn transport(login: Option<&'static str>, fake: &Arc<Fake>) -> HttpTransport {
    HttpTransport::with_client("https://api.example.com/api/", Arc::new(Login(login)), fake.clone()).unwrap()
  }

  fn auth_of(fake: &Fake) -> String {
    fake.sent.lock().unwrap()[0].2[0].1.clone()
  }

  #[test]
  fn call_within_passes_the_timeout_to_the_client() {
    struct Timed(Mutex<Option<Duration>>);
    impl HttpClient for Timed {
      fn send(&self, _: &str, _: &str, _: &[(&str, String)], _: Option<String>) -> Result<HttpResponse, String> {
        Err("no timeout".into())
      }
      fn send_within(&self, _: &str, _: &str, _: &[(&str, String)], _: Option<String>, timeout: Duration) -> Result<HttpResponse, String> {
        *self.0.lock().unwrap() = Some(timeout);
        Ok(HttpResponse { status: 200, retry_after: None, body: "{}".into() })
      }
    }
    let client = Arc::new(Timed(Mutex::new(None)));
    let t = HttpTransport::with_client("https://api.example.com", Arc::new(NoLogin), client.clone()).unwrap();
    let req = tmgr_chat_relay::api::list_devices();
    assert_eq!(t.call_within(&req, Some("d"), Duration::from_secs(9)).unwrap(), "{}");
    assert_eq!(*client.0.lock().unwrap(), Some(Duration::from_secs(9)));
  }

  #[test]
  fn the_reqwest_client_is_built_once_and_reused() {
    let c = ReqwestClient::default();
    let first = c.client().unwrap();
    let second = c.client().unwrap();
    drop((first, second));
    assert_eq!(c.builds.load(std::sync::atomic::Ordering::SeqCst), 1);
  }

  #[test]
  fn builds_url_and_returns_the_2xx_body() {
    let fake = Fake::new(resp(200, None, r#"{"data":[]}"#));
    let req = tmgr_chat_relay::api::list_devices();
    assert_eq!(transport(None, &fake).call(&req, Some("dev-tok")).unwrap(), r#"{"data":[]}"#);
    let sent = fake.sent.lock().unwrap();
    assert_eq!(sent[0].0, "GET");
    assert_eq!(sent[0].1, "https://api.example.com/api/chat-relay/devices");
    assert_eq!(sent[0].3, None);
  }

  #[test]
  fn sends_the_json_body() {
    let fake = Fake::new(resp(200, None, "{}"));
    let req = tmgr_chat_relay::api::put_push_token(Some("abc")).unwrap();
    transport(None, &fake).call(&req, Some("d")).unwrap();
    assert_eq!(fake.sent.lock().unwrap()[0].3.as_deref(), Some(r#"{"push_token":"abc"}"#));
  }

  #[test]
  fn the_devices_request_sends_the_kinds_header_after_authorization() {
    let fake = Fake::new(resp(200, None, "{}"));
    transport(None, &fake).call(&tmgr_chat_relay::api::list_devices(), Some("d")).unwrap();
    let h = fake.sent.lock().unwrap()[0].2.clone();
    assert_eq!(h[0].0, "Authorization");
    assert!(h.contains(&("X-Chat-Relay-Kinds".to_owned(), "terminal".to_owned())));
  }

  fn call_with(auth: Auth, login: Option<&'static str>, device: Option<&str>) -> (Result<String, String>, Arc<Fake>) {
    let fake = Fake::new(resp(200, None, "{}"));
    let req = Request { method: tmgr_chat_relay::api::Method::Get, path: "/api/chat-relay/x".into(), auth, body: None, headers: Vec::new() };
    (transport(login, &fake).call(&req, device), fake)
  }

  #[test]
  fn auth_header_follows_the_auth_variant() {
    let (r, f) = call_with(Auth::Login, Some("L"), Some("D"));
    assert!(r.is_ok());
    assert_eq!(auth_of(&f), "Bearer L");
    let (_, f) = call_with(Auth::Device, Some("L"), Some("D"));
    assert_eq!(auth_of(&f), "Bearer D");
    let (_, f) = call_with(Auth::DeviceOrLogin, Some("L"), Some("D"));
    assert_eq!(auth_of(&f), "Bearer D");
    let (_, f) = call_with(Auth::DeviceOrLogin, Some("L"), None);
    assert_eq!(auth_of(&f), "Bearer L");
    let (_, f) = call_with(Auth::LoginOrOwnDevice, Some("L"), Some("D"));
    assert_eq!(auth_of(&f), "Bearer L");
    let (_, f) = call_with(Auth::LoginOrOwnDevice, None, Some("D"));
    assert_eq!(auth_of(&f), "Bearer D");
  }

  #[test]
  fn missing_credentials_never_reach_the_wire() {
    for (auth, login, device) in [(Auth::Login, None, Some("D")), (Auth::Device, Some("L"), None), (Auth::DeviceOrLogin, None, None)] {
      let (r, f) = call_with(auth, login, device);
      assert_eq!(r.unwrap_err(), "not signed in to the relay");
      assert!(f.sent.lock().unwrap().is_empty());
    }
  }

  #[test]
  fn rate_limit_merges_retry_after_into_the_body() {
    let fake = Fake::new(resp(429, Some("7"), r#"{"error":"rate_limited"}"#));
    let req = tmgr_chat_relay::api::list_devices();
    let err = transport(None, &fake).call(&req, Some("d")).unwrap_err();
    let v: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(v["retry_after"], 7);
    assert_eq!(v["error"], "rate_limited");
  }

  #[test]
  fn rate_limit_with_an_unreadable_body_still_carries_retry_after() {
    let fake = Fake::new(resp(429, Some("3"), "slow down"));
    let req = tmgr_chat_relay::api::list_devices();
    assert_eq!(transport(None, &fake).call(&req, Some("d")).unwrap_err(), r#"{"retry_after":3}"#);
  }

  #[test]
  fn rate_limit_without_a_usable_header_passes_the_body() {
    let fake = Fake::new(resp(429, Some("Wed, 21 Oct"), r#"{"error":"x"}"#));
    let req = tmgr_chat_relay::api::list_devices();
    assert_eq!(transport(None, &fake).call(&req, Some("d")).unwrap_err(), r#"{"error":"x"}"#);
  }

  #[test]
  fn conflict_and_other_errors_pass_through() {
    let fake = Fake::new(resp(409, None, r#"{"error":"duplicate"}"#));
    let req = tmgr_chat_relay::api::list_devices();
    assert_eq!(transport(None, &fake).call(&req, Some("d")).unwrap_err(), r#"{"error":"duplicate"}"#);
    let fake = Fake::new(resp(503, None, ""));
    assert_eq!(transport(None, &fake).call(&req, Some("d")).unwrap_err(), "the relay answered HTTP 503");
  }

  #[test]
  fn network_error_is_mapped_without_the_cause() {
    let fake = Fake::new(Err("connect to https://api.example.com with Bearer SECRET failed".into()));
    let req = tmgr_chat_relay::api::list_devices();
    let err = transport(None, &fake).call(&req, Some("SECRET")).unwrap_err();
    assert_eq!(err, "relay unreachable");
  }

  #[test]
  fn tokens_do_not_leak_into_errors() {
    for reply in [resp(401, None, ""), resp(500, None, "boom"), Err("x".into())] {
      let fake = Fake::new(reply);
      let req = tmgr_chat_relay::api::list_devices();
      let err = transport(Some("LOGINSECRET"), &fake).call(&req, Some("DEVSECRET")).unwrap_err();
      assert!(!err.contains("SECRET"));
    }
  }

  #[test]
  fn refuses_untrusted_base_urls() {
    let login: Arc<dyn LoginToken> = Arc::new(NoLogin);
    let fake = Fake::new(resp(200, None, ""));
    let ok = |u: &str| HttpTransport::with_client(u, login.clone(), fake.clone()).is_ok();
    assert!(ok("https://api.tmgr.dev/api/"));
    assert!(ok("http://127.0.0.1:8080"));
    assert!(ok("http://localhost:8080/api/"));
    assert!(ok("http://[::1]:8080"));
    assert!(!ok("http://api.tmgr.dev"));
    assert!(!ok("http://127.0.0.1.evil.com"));
    assert!(!ok("ftp://localhost"));
    assert!(!ok("https://user:pw@api.tmgr.dev"));
    assert!(!ok("not a url"));
  }

  #[test]
  fn base_origin_keeps_the_port_and_drops_the_path() {
    assert_eq!(checked_origin("http://localhost:8080/api/").unwrap(), "http://localhost:8080");
    assert_eq!(checked_origin("https://api.tmgr.dev/api/").unwrap(), "https://api.tmgr.dev");
  }
}
