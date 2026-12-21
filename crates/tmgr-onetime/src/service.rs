use crate::protocol::{self, OneTimeError, OpenedSecret, SecretLink, MAX_CIPHERTEXT, MAX_FILE};
use reqwest::blocking::{Client, Response};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::redirect::Policy;
use serde_json::{json, Value};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;
use zeroize::Zeroizing;

pub const HOST: &str = "https://onetime.aow.space";
pub const DEFAULT_TTL_SECONDS: u32 = 3600;
pub const MIN_TTL_SECONDS: u32 = 60;
pub const MAX_TTL_SECONDS: u32 = 7 * 24 * 3600;
const MAX_JSON_RESPONSE: usize = 192 << 10;

fn validate_ttl(ttl_seconds: u32) -> Result<u32, OneTimeError> {
    if !(MIN_TTL_SECONDS..=MAX_TTL_SECONDS).contains(&ttl_seconds) {
        return Err(OneTimeError::InvalidInput);
    }
    Ok(ttl_seconds)
}

fn client() -> Result<Client, OneTimeError> {
    Client::builder()
        .user_agent("TMGR-SecretDrop/1 (+https://tmgr.dev)")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .redirect(Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| OneTimeError::ServiceRejected)
}

fn read_bounded(response: Response, max: usize) -> Result<Vec<u8>, OneTimeError> {
    if response
        .content_length()
        .is_some_and(|len| len > max as u64)
    {
        return Err(OneTimeError::TooLarge);
    }
    let mut body = Vec::new();
    response
        .take((max + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| OneTimeError::ReadUncertain)?;
    if body.len() > max {
        return Err(OneTimeError::TooLarge);
    }
    Ok(body)
}

fn check_capability(client: &Client) -> Result<(), OneTimeError> {
    let response = client
        .post(format!("{HOST}/api/ss?src=tmgr"))
        .header(ACCEPT, "application/json")
        .send()
        .map_err(|_| OneTimeError::ServiceRejected)?;
    if !response.status().is_success() {
        return Err(OneTimeError::ServiceRejected);
    }
    let raw = read_bounded(response, 8192).map_err(|_| OneTimeError::ServiceRejected)?;
    let body: Value = serde_json::from_slice(&raw).map_err(|_| OneTimeError::ServiceRejected)?;
    if body["apiVersion"].as_u64() != Some(1)
        || !body["saveSchemes"]
            .as_array()
            .is_some_and(|v| v.iter().any(|x| x.as_u64() == Some(3)))
    {
        return Err(OneTimeError::ServiceRejected);
    }
    Ok(())
}

fn parse_save_response(
    response: Response,
    kind: &str,
    key: &str,
) -> Result<SecretLink, OneTimeError> {
    if !response.status().is_success() {
        return Err(OneTimeError::ServiceRejected);
    }
    let raw = read_bounded(response, 8192).map_err(|_| OneTimeError::ServiceRejected)?;
    let body: Value = serde_json::from_slice(&raw).map_err(|_| OneTimeError::ServiceRejected)?;
    let id = body["newId"]
        .as_str()
        .ok_or(OneTimeError::ServiceRejected)?;
    if body["status"] != "ok"
        || id.len() != 22
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(OneTimeError::ServiceRejected);
    }
    Ok(SecretLink::new(format!("{HOST}/{kind}/#{key}{id}")))
}

pub fn save_text(text: &[u8]) -> Result<SecretLink, OneTimeError> {
    save_text_with_ttl(text, DEFAULT_TTL_SECONDS)
}

pub fn save_text_with_ttl(text: &[u8], ttl_seconds: u32) -> Result<SecretLink, OneTimeError> {
    let ttl = validate_ttl(ttl_seconds)?;
    if text.is_empty() || text.len() > protocol::MAX_TEXT || std::str::from_utf8(text).is_err() {
        return Err(OneTimeError::InvalidInput);
    }
    let client = client()?;
    check_capability(&client)?;
    let random_key = protocol::fresh_random_key()?;
    let key = protocol::derive(&random_key)?;
    let crypted = protocol::encrypt_text(&key.aes, text)?;
    let response = client
        .post(format!("{HOST}/api/saveSecret?src=tmgr"))
        .json(&json!({"v":3,"secretMessage":crypted,"readTokenHash":key.read_token_hash,"duration":ttl,"views":1}))
        .send()
        .map_err(|_| OneTimeError::ServiceRejected)?;
    parse_save_response(response, "v", &key.random_key)
}

pub fn save_file(path: &Path) -> Result<SecretLink, OneTimeError> {
    save_file_with_ttl(path, DEFAULT_TTL_SECONDS)
}

pub fn save_file_with_ttl(path: &Path, ttl_seconds: u32) -> Result<SecretLink, OneTimeError> {
    let ttl = validate_ttl(ttl_seconds)?;
    let file = File::open(path).map_err(|_| OneTimeError::InvalidInput)?;
    if file
        .metadata()
        .map_err(|_| OneTimeError::InvalidInput)?
        .len()
        > MAX_FILE as u64
    {
        return Err(OneTimeError::TooLarge);
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(OneTimeError::InvalidInput)?;
    let mut bytes = Zeroizing::new(Vec::new());
    file.take((MAX_FILE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| OneTimeError::InvalidInput)?;
    if bytes.is_empty() || bytes.len() > MAX_FILE {
        return Err(OneTimeError::TooLarge);
    }
    let client = client()?;
    check_capability(&client)?;
    let random_key = protocol::fresh_random_key()?;
    let key = protocol::derive(&random_key)?;
    let crypted = protocol::encrypt_file(&key.aes, name, "application/octet-stream", &bytes)?;
    let boundary = format!("tmgr{}", *protocol::fresh_random_key()?);
    let ttl_str = ttl.to_string();
    let mut body = Vec::with_capacity(crypted.len() + 1024);
    for (field, value) in [
        ("readTokenHash", key.read_token_hash.as_str()),
        ("v", "3"),
        ("duration", ttl_str.as_str()),
        ("views", "1"),
    ] {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"encrypted.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend_from_slice(&crypted);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = client
        .post(format!("{HOST}/api/saveFile?src=tmgr"))
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .map_err(|_| OneTimeError::ServiceRejected)?;
    parse_save_response(response, "f", &key.random_key)
}

struct LinkParts<'a> {
    kind: &'a str,
    id: &'a str,
    random_key: &'a str,
}

fn parse_link(link: &str) -> Result<LinkParts<'_>, OneTimeError> {
    let url = reqwest::Url::parse(link).map_err(|_| OneTimeError::InvalidLink)?;
    if url.scheme() != "https"
        || url.host_str() != Some("onetime.aow.space")
        || url.port().is_some_and(|p| p != 443)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(OneTimeError::UntrustedHost);
    }
    if url.query().is_some() || !matches!(url.path(), "/v/" | "/f/") {
        return Err(OneTimeError::InvalidLink);
    }
    let fragment = url.fragment().ok_or(OneTimeError::InvalidLink)?;
    if !protocol::valid_fragment(fragment) {
        return Err(OneTimeError::InvalidLink);
    }
    Ok(LinkParts {
        kind: if url.path() == "/v/" { "v" } else { "f" },
        random_key: &link[link.find('#').ok_or(OneTimeError::InvalidLink)? + 1..][..20],
        id: &link[link.find('#').ok_or(OneTimeError::InvalidLink)? + 1..][20..],
    })
}

pub fn read_once(link: &str) -> Result<OpenedSecret, OneTimeError> {
    let parts = parse_link(link)?;
    let key = protocol::derive(parts.random_key)?;
    let client = client()?;
    let endpoint = if parts.kind == "v" { "get" } else { "getFile" };
    let response = client
        .post(format!("{HOST}/api/{endpoint}?src=tmgr"))
        .json(&json!({"id":parts.id,"hashedKey":&*key.read_token}))
        .send()
        .map_err(|_| OneTimeError::ReadUncertain)?;
    if response.status().is_server_error() || response.status().as_u16() == 429 {
        return Err(OneTimeError::ReadUncertain);
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let raw = read_bounded(
        response,
        if parts.kind == "v" {
            MAX_JSON_RESPONSE
        } else {
            MAX_CIPHERTEXT
        },
    )
    .map_err(|_| OneTimeError::ReadUncertain)?;
    if parts.kind == "f" && content_type.starts_with("application/octet-stream") {
        return protocol::decrypt_file(&key.aes, &raw);
    }
    let body: Value = serde_json::from_slice(&raw).map_err(|_| OneTimeError::ReadUncertain)?;
    match body["status"].as_str() {
        Some("no message") => Err(OneTimeError::ConsumedOrExpired),
        Some("wrong key") => Err(OneTimeError::WrongKey),
        Some("ok") if parts.kind == "v" => {
            let encrypted = body["cryptedMessage"]
                .as_str()
                .ok_or(OneTimeError::CorruptPayload)?;
            protocol::decrypt_text(&key.aes, encrypted).map(OpenedSecret::Text)
        }
        _ => Err(OneTimeError::ReadUncertain),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ttl_bounds_are_enforced() {
        assert_eq!(validate_ttl(MIN_TTL_SECONDS), Ok(MIN_TTL_SECONDS));
        assert_eq!(validate_ttl(DEFAULT_TTL_SECONDS), Ok(DEFAULT_TTL_SECONDS));
        assert_eq!(validate_ttl(MAX_TTL_SECONDS), Ok(MAX_TTL_SECONDS));
        assert_eq!(
            validate_ttl(MIN_TTL_SECONDS - 1),
            Err(OneTimeError::InvalidInput)
        );
        assert_eq!(
            validate_ttl(MAX_TTL_SECONDS + 1),
            Err(OneTimeError::InvalidInput)
        );
    }

    #[test]
    fn only_exact_pinned_host_and_fragment_are_accepted() {
        let fragment = "K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV";
        assert!(parse_link(&format!("{HOST}/v/#{fragment}")).is_ok());
        assert!(parse_link(&format!("https://evil.example/v/#{fragment}")).is_err());
        assert!(parse_link(&format!("{HOST}.evil.example/v/#{fragment}")).is_err());
        assert!(parse_link(&format!("{HOST}/v/?x=1#{fragment}")).is_err());
        assert!(parse_link(&format!("{HOST}/v/#{fragment}x")).is_err());
    }

    #[test]
    #[ignore = "uses the owner's live onetime service with harmless test text"]
    fn benign_live_round_trip_consumes_one_view() {
        let link = save_text(b"TMGR Secret Drop harmless protocol test").unwrap();
        let opened = read_once(link.expose()).unwrap();
        let OpenedSecret::Text(text) = opened else {
            panic!("expected a text secret")
        };
        assert_eq!(text.as_str(), "TMGR Secret Drop harmless protocol test");
        assert!(matches!(
            read_once(link.expose()),
            Err(OneTimeError::ConsumedOrExpired)
        ));
    }

    #[test]
    #[ignore = "uses the owner's live onetime service with a harmless temporary file"]
    fn benign_live_file_round_trip_consumes_one_view() {
        let path = std::env::temp_dir().join(format!(
            "tmgr-secret-drop-benign-{}.txt",
            std::process::id()
        ));
        std::fs::write(&path, b"TMGR Secret Drop harmless file test").unwrap();
        let link = save_file(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let OpenedSecret::File { name, mime, bytes } = read_once(link.expose()).unwrap() else {
            panic!("expected a file")
        };
        assert_eq!(
            name,
            format!("tmgr-secret-drop-benign-{}.txt", std::process::id())
        );
        assert_eq!(mime, "application/octet-stream");
        assert_eq!(bytes.as_slice(), b"TMGR Secret Drop harmless file test");
        assert!(matches!(
            read_once(link.expose()),
            Err(OneTimeError::ConsumedOrExpired)
        ));
    }
}
