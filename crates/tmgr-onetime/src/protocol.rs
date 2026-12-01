use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub const MAX_TEXT: usize = 64 << 10;
pub const MAX_FILE: usize = 10 << 20;
pub(super) const MAX_CIPHERTEXT: usize = MAX_FILE + (64 << 10);
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OneTimeError {
    InvalidInput,
    InvalidLink,
    UntrustedHost,
    TooLarge,
    Crypto,
    ReadUncertain,
    ConsumedOrExpired,
    WrongKey,
    ServiceRejected,
    CorruptPayload,
}

impl std::fmt::Display for OneTimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidInput => "invalid secret input",
            Self::InvalidLink => "invalid one-time link",
            Self::UntrustedHost => "one-time link is not on the trusted host",
            Self::TooLarge => "secret exceeds the supported size",
            Self::Crypto => "could not encrypt the secret",
            Self::ReadUncertain => "one-time read outcome is unknown; do not retry automatically",
            Self::ConsumedOrExpired => "secret was already opened or expired",
            Self::WrongKey => "one-time link key is wrong",
            Self::ServiceRejected => "one-time service refused the request",
            Self::CorruptPayload => {
                "one-time content could not be decrypted; its view may be consumed"
            }
        })
    }
}

impl std::error::Error for OneTimeError {}

pub struct SecretLink(Zeroizing<String>);

impl SecretLink {
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub(super) fn new(link: String) -> Self {
        Self(Zeroizing::new(link))
    }
}

pub enum OpenedSecret {
    Text(Zeroizing<String>),
    File {
        name: String,
        mime: String,
        bytes: Zeroizing<Vec<u8>>,
    },
}

#[derive(Serialize, Deserialize)]
struct FileMeta {
    name: String,
    #[serde(rename = "type")]
    mime: String,
    size: usize,
}

pub(super) struct KeyMaterial {
    pub random_key: Zeroizing<String>,
    pub aes: Zeroizing<[u8; 32]>,
    pub read_token: Zeroizing<String>,
    pub read_token_hash: String,
}

fn hex(bytes: impl AsRef<[u8]>) -> String {
    let mut out = String::with_capacity(bytes.as_ref().len() * 2);
    for b in bytes.as_ref() {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub(super) fn valid_fragment(fragment: &str) -> bool {
    fragment.len() == 42 && fragment.bytes().all(|b| ALPHABET.contains(&b))
}

pub(super) fn fresh_random_key() -> Result<Zeroizing<String>, OneTimeError> {
    let mut bytes = Zeroizing::new([0u8; 20]);
    getrandom::fill(&mut *bytes).map_err(|_| OneTimeError::Crypto)?;
    Ok(Zeroizing::new(
        bytes
            .iter()
            .map(|b| ALPHABET[(b % 64) as usize] as char)
            .collect(),
    ))
}

pub(super) fn derive(random_key: &str) -> Result<KeyMaterial, OneTimeError> {
    if random_key.len() != 20 || !random_key.bytes().all(|b| ALPHABET.contains(&b)) {
        return Err(OneTimeError::InvalidLink);
    }
    let hkdf = Hkdf::<Sha256>::new(Some(b"onetimelink:v2"), random_key.as_bytes());
    let mut aes = Zeroizing::new([0u8; 32]);
    let mut auth = Zeroizing::new([0u8; 32]);
    hkdf.expand(b"encrypt", &mut aes[..])
        .map_err(|_| OneTimeError::Crypto)?;
    hkdf.expand(b"auth", &mut auth[..])
        .map_err(|_| OneTimeError::Crypto)?;
    let read_token = Zeroizing::new(hex(*auth));
    let read_token_hash = hex(Sha256::digest(read_token.as_bytes()));
    Ok(KeyMaterial {
        random_key: Zeroizing::new(random_key.to_owned()),
        aes,
        read_token,
        read_token_hash,
    })
}

fn cipher(key: &[u8; 32]) -> Result<Aes256Gcm, OneTimeError> {
    Aes256Gcm::new_from_slice(key).map_err(|_| OneTimeError::Crypto)
}

fn encrypt_bytes(key: &[u8; 32], plain: &[u8]) -> Result<(Vec<u8>, Vec<u8>), OneTimeError> {
    let mut iv = vec![0u8; 12];
    getrandom::fill(&mut iv).map_err(|_| OneTimeError::Crypto)?;
    let ct = cipher(key)?
        .encrypt(Nonce::from_slice(&iv), plain)
        .map_err(|_| OneTimeError::Crypto)?;
    Ok((iv, ct))
}

pub(super) fn encrypt_text(key: &[u8; 32], plain: &[u8]) -> Result<String, OneTimeError> {
    if plain.is_empty() || plain.len() > MAX_TEXT || std::str::from_utf8(plain).is_err() {
        return Err(OneTimeError::InvalidInput);
    }
    let (iv, ct) = encrypt_bytes(key, plain)?;
    Ok(format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(iv),
        URL_SAFE_NO_PAD.encode(ct)
    ))
}

pub(super) fn decrypt_text(
    key: &[u8; 32],
    crypted: &str,
) -> Result<Zeroizing<String>, OneTimeError> {
    let (iv, ct) = crypted
        .split_once('.')
        .ok_or(OneTimeError::CorruptPayload)?;
    let iv = URL_SAFE_NO_PAD
        .decode(iv)
        .map_err(|_| OneTimeError::CorruptPayload)?;
    let ct = URL_SAFE_NO_PAD
        .decode(ct)
        .map_err(|_| OneTimeError::CorruptPayload)?;
    if iv.len() != 12 || ct.len() > MAX_TEXT + 16 || ct.len() < 16 {
        return Err(OneTimeError::CorruptPayload);
    }
    let mut plain = Zeroizing::new(
        cipher(key)?
            .decrypt(Nonce::from_slice(&iv), ct.as_ref())
            .map_err(|_| OneTimeError::CorruptPayload)?,
    );
    match String::from_utf8(std::mem::take(&mut *plain)) {
        Ok(text) => Ok(Zeroizing::new(text)),
        Err(err) => {
            let _ = Zeroizing::new(err.into_bytes());
            Err(OneTimeError::CorruptPayload)
        }
    }
}

fn safe_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

pub(super) fn encrypt_file(
    key: &[u8; 32],
    name: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<Vec<u8>, OneTimeError> {
    if !safe_filename(name) || mime.is_empty() || mime.len() > 255 {
        return Err(OneTimeError::InvalidInput);
    }
    if bytes.is_empty() || bytes.len() > MAX_FILE {
        return Err(OneTimeError::TooLarge);
    }
    let meta = serde_json::to_vec(&FileMeta {
        name: name.into(),
        mime: mime.into(),
        size: bytes.len(),
    })
    .map_err(|_| OneTimeError::InvalidInput)?;
    let mut plain = Zeroizing::new(Vec::with_capacity(4 + meta.len() + bytes.len()));
    plain.extend_from_slice(&(meta.len() as u32).to_be_bytes());
    plain.extend_from_slice(&meta);
    plain.extend_from_slice(bytes);
    let (iv, ct) = encrypt_bytes(key, &plain)?;
    let mut out = iv;
    out.extend_from_slice(&ct);
    Ok(out)
}

pub(super) fn decrypt_file(key: &[u8; 32], encrypted: &[u8]) -> Result<OpenedSecret, OneTimeError> {
    if encrypted.len() < 28 || encrypted.len() > MAX_CIPHERTEXT {
        return Err(OneTimeError::CorruptPayload);
    }
    let plain = Zeroizing::new(
        cipher(key)?
            .decrypt(Nonce::from_slice(&encrypted[..12]), &encrypted[12..])
            .map_err(|_| OneTimeError::CorruptPayload)?,
    );
    let len = plain.get(..4).ok_or(OneTimeError::CorruptPayload)?;
    let len =
        u32::from_be_bytes(len.try_into().map_err(|_| OneTimeError::CorruptPayload)?) as usize;
    let meta_end = 4usize
        .checked_add(len)
        .ok_or(OneTimeError::CorruptPayload)?;
    if len > 4096 || meta_end > plain.len() {
        return Err(OneTimeError::CorruptPayload);
    }
    let meta: FileMeta =
        serde_json::from_slice(&plain[4..meta_end]).map_err(|_| OneTimeError::CorruptPayload)?;
    let bytes = Zeroizing::new(plain[meta_end..].to_vec());
    if !safe_filename(&meta.name)
        || meta.mime.is_empty()
        || meta.mime.len() > 255
        || bytes.is_empty()
        || bytes.len() > MAX_FILE
        || meta.size != bytes.len()
    {
        return Err(OneTimeError::CorruptPayload);
    }
    Ok(OpenedSecret::File {
        name: meta.name,
        mime: meta.mime,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_v3_key_derivation_vector() {
        let k = derive("K7bQ2mXp9vRt4nLw8zYc").unwrap();
        assert_eq!(
            &*k.read_token,
            "5e6c13f429c1e6eb0c69bc2e67e98e7aa18db0a4bac73f943858694ac3fbe957"
        );
        assert_eq!(
            k.read_token_hash,
            "3bfecb0a1d1bc37a3e70eb843af6578ee1fa34c19fd059a89dfbdda4523bf396"
        );
    }

    #[test]
    fn official_v3_text_decryption_vector() {
        let k = derive("K7bQ2mXp9vRt4nLw8zYc").unwrap();
        assert_eq!(
            decrypt_text(
                &k.aes,
                "9uCJlv0mLOve6cWh.-Z5xKVVauhg2NAM1n-AjlKZsT4m5sWjAYgKGql9AIl0"
            )
            .unwrap()
            .as_str(),
            "hello from 1time"
        );
    }

    #[test]
    fn file_round_trip_and_path_rejection() {
        let k = derive("K7bQ2mXp9vRt4nLw8zYc").unwrap();
        let encrypted = encrypt_file(&k.aes, "hello.txt", "text/plain", b"hello").unwrap();
        let OpenedSecret::File { name, mime, bytes } = decrypt_file(&k.aes, &encrypted).unwrap()
        else {
            panic!("not a file")
        };
        assert_eq!(
            (name.as_str(), mime.as_str(), bytes.as_slice()),
            ("hello.txt", "text/plain", b"hello".as_slice())
        );
        assert!(encrypt_file(&k.aes, "../bad", "text/plain", b"x").is_err());
    }
}
