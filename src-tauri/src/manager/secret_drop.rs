//! One-time secret capabilities are never part of a chat message or its persisted log.
//! This module keeps them in the OS credential store, scoped to this chat identity.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Runtime, Webview};
use tauri_plugin_dialog::DialogExt;
use tmgr_onetime::{
    read_once, save_text, OneTimeError, OpenedSecret, DEFAULT_TTL_SECONDS, MAX_TEXT,
};
use url::Url;
use zeroize::Zeroizing;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use super::backend::{ChatMessage, HistoryParams, ManagerBackend, RoomKind, RoomRef};

const SERVICE: &str = "dev.tmgr.desktop.secret-drop";
const HOST: &str = "onetime.aow.space";
const MAX_TTL_MS: u64 = 65 * 60 * 1000;
const MAX_CARD_TTL_MS: u64 = 3_720_000;
const MAX_CAPS_PER_IDENTITY: usize = 64;
static REVEAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static CAP_STORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
const FILE_RETRY_TTL: Duration = Duration::from_secs(120);
struct PendingFile {
    room: RoomRef,
    name: String,
    bytes: Zeroizing<Vec<u8>>,
    expires: Instant,
}
static PENDING_FILES: LazyLock<Mutex<HashMap<String, PendingFile>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn file_key(scope_fp: &str, card_id: &str) -> String {
    format!("{scope_fp}:{card_id}")
}

fn pending_file_exists(scope_fp: &str, card_id: &str, room: &RoomRef) -> bool {
    let Ok(mut files) = PENDING_FILES.lock() else { return false };
    files.retain(|_, item| Instant::now() < item.expires);
    files.get(&file_key(scope_fp, card_id)).is_some_and(|item| &item.room == room)
}

fn remember_failed_file(scope_fp: &str, card_id: &str, room: RoomRef, name: String, bytes: Zeroizing<Vec<u8>>) -> Result<(), String> {
    let mut files = PENDING_FILES.lock().map_err(|_| "ReadUncertain")?;
    files.retain(|_, item| Instant::now() < item.expires);
    let key = file_key(scope_fp, card_id);
    let expires = Instant::now() + FILE_RETRY_TTL;
    files.insert(key.clone(), PendingFile { room, name, bytes, expires });
    drop(files);
    // Expire even when the user leaves Manager and no further status call runs.
    let _ = std::thread::Builder::new().name("secret-file-expiry".into()).spawn(move || {
        std::thread::sleep(FILE_RETRY_TTL);
        if let Ok(mut files) = PENDING_FILES.lock() {
            if files.get(&key).is_some_and(|item| item.expires <= Instant::now()) {
                files.remove(&key);
            }
        }
    });
    Ok(())
}

fn save_pending_file(scope_fp: &str, card_id: &str, room: &RoomRef, folder: &std::path::Path) -> Result<String, String> {
    let mut files = PENDING_FILES.lock().map_err(|_| "FileSaveExpired")?;
    files.retain(|_, item| Instant::now() < item.expires);
    let key = file_key(scope_fp, card_id);
    let item = files.get(&key).filter(|item| &item.room == room).ok_or_else(|| "FileSaveExpired".to_owned())?;
    let saved_path = write_revealed_file(folder, &item.name, &item.bytes).map_err(|_| "FileSavePending".to_owned())?;
    files.remove(&key);
    Ok(saved_path)
}

#[derive(Serialize, Deserialize)]
struct CapIndexEntry {
    card_id: String,
    expires_at_ms: u64,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretCapWire {
    pub v: u32,
    pub card_id: String,
    pub room: RoomRef,
    pub url: String,
    pub expires_at_ms: u64,
}

impl Drop for SecretCapWire {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.url);
    }
}

#[derive(Serialize, Deserialize)]
pub struct SavedSecretCap {
    pub card_id: String,
    pub room: RoomRef,
    pub url: Option<String>,
    pub sender_device: String,
    pub sender_fp: String,
    pub expires_at_ms: u64,
    pub state: SecretCapState,
}

impl Drop for SavedSecretCap {
    fn drop(&mut self) {
        if let Some(url) = self.url.as_mut() {
            zeroize::Zeroize::zeroize(url);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretCapState {
    Ready,
    Opened,
    Expired,
    Uncertain,
    SaveFailed,
}

fn hex_id(value: &str, prefix: &str, hex_len: usize) -> bool {
    value.len() == prefix.len() + hex_len
        && value.starts_with(prefix)
        && value[prefix.len()..]
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

pub fn valid_card_id(id: &str) -> bool {
    hex_id(id, "m_", 32)
}

pub fn valid_cap_id(id: &str) -> bool {
    hex_id(id, "z_", 32)
}

pub fn valid_fp(fp: &str) -> bool {
    fp.len() == 64 && fp.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn valid_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if url.as_str() != raw
        || url.scheme() != "https"
        || url.host_str() != Some(HOST)
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || !matches!(url.path(), "/v/" | "/f/")
    {
        return false;
    }
    url.fragment().is_some_and(|f| {
        f.len() == 42
            && f.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}

pub fn valid_cap(cap: &SecretCapWire) -> bool {
    cap.v == 1
        && valid_card_id(&cap.card_id)
        && cap.room.kind == RoomKind::Manager
        && cap.room.session.is_none()
        && !cap.room.machine.is_empty()
        && cap.room.machine.len() <= 128
        && cap.expires_at_ms > 0
        && cap.url.len() <= 512
        && valid_url(&cap.url)
}

pub fn valid_cap_at(cap: &SecretCapWire, now_ms: u64) -> bool {
    valid_cap(cap) && cap.expires_at_ms > now_ms && cap.expires_at_ms - now_ms <= MAX_TTL_MS
}

pub fn valid_card(msg: &ChatMessage) -> bool {
    let Some(card) = &msg.secret_drop else {
        return true;
    };
    card.v == 1
        && matches!(card.content_kind.as_str(), "text" | "file")
        && card.expires_at_ms > msg.ts_ms
        && card.expires_at_ms - msg.ts_ms <= MAX_CARD_TTL_MS
        && card.cap_sha256.len() == 64
        && card
            .cap_sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        && msg.room.kind == RoomKind::Manager
        && msg.room.session.is_none()
        && msg.kind == "text"
        && msg.author.kind == "system"
        && msg.author.id == "runner"
        && msg.author.machine.as_deref() == Some(msg.room.machine.as_str())
        && msg.author.agent.is_none()
        && msg.body_md
            == if card.content_kind == "file" {
                "One-time file"
            } else {
                "One-time secret"
            }
        && msg.attachments.is_empty()
        && msg.reply_to.is_none()
        && msg.decision.is_none()
        && msg.mention.is_none()
        && msg.poll.is_none()
}

/// The Desktop display type omits some chat.v1 fields. Validate the raw secret
/// card with the shared IPC contract before deserializing into that type.
pub fn valid_card_wire(raw: &serde_json::Value) -> bool {
    if raw.get("secret_drop").is_none() {
        return true;
    }
    serde_json::from_value::<tmgr_ipc::chat::ChatMessage>(raw.clone())
        .is_ok_and(|message| message.validate().is_ok())
}

pub fn cap_matches_card(cap: &SavedSecretCap, card: &ChatMessage) -> bool {
    let Some(meta) = &card.secret_drop else {
        return false;
    };
    let Some(url) = &cap.url else { return false };
    let digest = Sha256::digest(url.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    valid_card(card)
        && card.id == cap.card_id
        && card.room == cap.room
        && card.author.machine.as_deref() == Some(cap.room.machine.as_str())
        && meta.expires_at_ms == cap.expires_at_ms
        && meta.cap_sha256 == digest
        && (if url.contains("/f/#") { "file" } else { "text" }) == meta.content_kind
}

fn entry(scope_fp: &str, card_id: &str) -> Result<keyring::Entry, String> {
    if !valid_fp(scope_fp) || !valid_card_id(card_id) {
        return Err("invalid secret capability identity".into());
    }
    keyring::Entry::new(SERVICE, &format!("{scope_fp}:{card_id}"))
        .map_err(|_| "secret credential store unavailable".into())
}

fn index_entry(scope_fp: &str) -> Result<keyring::Entry, String> {
    if !valid_fp(scope_fp) {
        return Err("invalid secret capability identity".into());
    }
    keyring::Entry::new(SERVICE, &format!("{scope_fp}:index"))
        .map_err(|_| "secret credential store unavailable".into())
}

fn reserve_cap_slot(scope_fp: &str, card_id: &str, expiry: u64) -> Result<bool, String> {
    let index_key = index_entry(scope_fp)?;
    let mut index: Vec<CapIndexEntry> = match index_key.get_password() {
        Ok(raw) => {
            serde_json::from_str(&raw).map_err(|_| "secret credential index is unreadable")?
        }
        Err(keyring::Error::NoEntry) => Vec::new(),
        Err(_) => return Err("secret credential store unavailable".into()),
    };
    let now = now_ms();
    for stale in index.iter().filter(|item| item.expires_at_ms <= now) {
        entry(scope_fp, &stale.card_id)?
            .delete_credential()
            .or_else(|e| {
                if matches!(e, keyring::Error::NoEntry) {
                    Ok(())
                } else {
                    Err(e)
                }
            })
            .map_err(|_| "secret credential store unavailable")?;
    }
    index.retain(|item| item.expires_at_ms > now);
    let added = if let Some(existing) = index.iter().find(|item| item.card_id == card_id) {
        if existing.expires_at_ms != expiry {
            return Err("conflicting secret capability".into());
        }
        false
    } else {
        if index.len() >= MAX_CAPS_PER_IDENTITY {
            return Err("secret capability storage is full".into());
        }
        index.push(CapIndexEntry {
            card_id: card_id.to_owned(),
            expires_at_ms: expiry,
        });
        true
    };
    index_key
        .set_password(
            &serde_json::to_string(&index)
                .map_err(|_| "secret credential index could not be encoded")?,
        )
        .map_err(|_| "secret credential store unavailable".to_owned())?;
    Ok(added)
}

fn without_cap_slot(index: &mut Vec<CapIndexEntry>, card_id: &str, expiry: u64) {
    index.retain(|item| item.card_id != card_id || item.expires_at_ms != expiry);
}

fn rollback_cap_slot(scope_fp: &str, card_id: &str, expiry: u64) -> Result<(), String> {
    let index_key = index_entry(scope_fp)?;
    let raw = index_key
        .get_password()
        .map_err(|_| "secret credential store unavailable".to_owned())?;
    let mut index: Vec<CapIndexEntry> =
        serde_json::from_str(&raw).map_err(|_| "secret credential index is unreadable".to_owned())?;
    without_cap_slot(&mut index, card_id, expiry);
    index_key
        .set_password(&serde_json::to_string(&index).map_err(|_| "secret credential index could not be encoded".to_owned())?)
        .map_err(|_| "secret credential store unavailable".to_owned())
}

pub struct SecretCapStore;

impl SecretCapStore {
    pub fn put(
        scope_fp: &str,
        cap: SecretCapWire,
        sender_device: &str,
        sender_fp: &str,
    ) -> Result<(), String> {
        let _store_lock = CAP_STORE_LOCK.lock().map_err(|_| "secret credential store unavailable")?;
        if !valid_cap(&cap) || !valid_fp(sender_fp) || sender_device.is_empty() {
            return Err("invalid secret capability".into());
        }
        let item = SavedSecretCap {
            card_id: cap.card_id.clone(),
            room: cap.room.clone(),
            url: Some(cap.url.clone()),
            sender_device: sender_device.to_owned(),
            sender_fp: sender_fp.to_owned(),
            expires_at_ms: cap.expires_at_ms,
            state: SecretCapState::Ready,
        };
        drop(cap);
        let key = entry(scope_fp, &item.card_id)?;
        let already_stored = match key.get_password() {
            Ok(existing) => {
                let existing = Zeroizing::new(existing);
                let old: SavedSecretCap = serde_json::from_str(&existing)
                    .map_err(|_| "secret credential is unreadable")?;
                if old.card_id == item.card_id
                    && old.room == item.room
                    && old.sender_device == item.sender_device
                    && old.sender_fp == item.sender_fp
                    && old.expires_at_ms == item.expires_at_ms
                    && (old.state != SecretCapState::Ready || old.url == item.url)
                {
                    true
                } else {
                    return Err("conflicting secret capability".into());
                }
            }
            Err(keyring::Error::NoEntry) => false,
            Err(_) => return Err("secret credential store unavailable".into()),
        };
        let added = reserve_cap_slot(scope_fp, &item.card_id, item.expires_at_ms)?;
        if already_stored { return Ok(()); }
        let value = Zeroizing::new(
            serde_json::to_string(&item).map_err(|_| "secret credential could not be encoded")?,
        );
        if key.set_password(&value).is_err() {
            if added {
                rollback_cap_slot(scope_fp, &item.card_id, item.expires_at_ms)?;
            }
            return Err("secret credential store unavailable".into());
        }
        Ok(())
    }

    pub fn get(scope_fp: &str, card_id: &str) -> Result<Option<SavedSecretCap>, String> {
        let value = match entry(scope_fp, card_id)?.get_password() {
            Ok(value) => Zeroizing::new(value),
            Err(keyring::Error::NoEntry) => return Ok(None),
            Err(_) => return Err("secret credential store unavailable".into()),
        };
        let item: SavedSecretCap =
            serde_json::from_str(&value).map_err(|_| "secret credential is unreadable")?;
        if item.card_id != card_id
            || item.url.as_deref().is_some_and(|url| !valid_url(url))
            || !valid_fp(&item.sender_fp)
            || (item.state == SecretCapState::Ready && item.url.is_none())
        {
            return Err("secret credential is invalid".into());
        }
        Ok(Some(item))
    }

    pub fn mark(scope_fp: &str, card_id: &str, state: SecretCapState) -> Result<(), String> {
        if state == SecretCapState::Ready {
            return Err("invalid secret state".into());
        }
        let Some(mut item) = Self::get(scope_fp, card_id)? else {
            return Err("secret capability is not ready".into());
        };
        item.url = None;
        item.state = state;
        let value =
            serde_json::to_string(&item).map_err(|_| "secret credential could not be encoded")?;
        entry(scope_fp, card_id)?
            .set_password(&value)
            .map_err(|_| "secret credential store unavailable".into())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretDropStatus {
    Preparing,
    Ready,
    Opened,
    Expired,
    Uncertain,
    SavePending,
    SaveFailed,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SecretDropReveal {
    Text { text: String },
    File { saved_path: String },
}

impl Drop for SecretDropReveal {
    fn drop(&mut self) {
        if let Self::Text { text } = self {
            zeroize::Zeroize::zeroize(text);
        }
    }
}

fn safe_file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':'))
        .take(120)
        .collect();
    let trimmed = clean.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        "secret-file".into()
    } else {
        trimmed.into()
    }
}

fn write_revealed_file(
    folder: &std::path::Path,
    name: &str,
    bytes: &[u8],
) -> Result<String, String> {
    use std::io::Write;
    let base = safe_file_name(name);
    for n in 0..100 {
        let file_name = if n == 0 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let path = folder.join(file_name);
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut file) => {
                if file.write_all(bytes).is_err() || file.sync_all().is_err() {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err("file could not be saved after one-time read".into());
                }
                return Ok(path.to_string_lossy().into_owned());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("file could not be saved after one-time read".into()),
        }
    }
    Err("file could not be saved after one-time read".into())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn card_in_history(
    backend: &dyn ManagerBackend,
    room: &RoomRef,
    card_id: &str,
) -> Result<ChatMessage, String> {
    let mut before = None;
    for _ in 0..20 {
        let page = backend.history(HistoryParams {
            room: room.clone(),
            before: before.clone(),
            limit: Some(100),
        })?;
        if let Some(card) = page.iter().find(|msg| msg.id == card_id) {
            return Ok(card.clone());
        }
        if page.len() < 100 {
            break;
        }
        before = page.first().map(|msg| msg.id.clone());
    }
    Err("one-time secret card is not in this chat".into())
}

#[tauri::command]
pub async fn manager_secret_drop_status<R: Runtime>(
    window: Webview<R>,
    app: AppHandle<R>,
    card_id: String,
    room: RoomRef,
) -> Result<SecretDropStatus, String> {
    if !super::is_manager_label(window.label())
        || !valid_card_id(&card_id)
        || room.kind != RoomKind::Manager
        || room.session.is_some()
    {
        return Err("invalid secret card".into());
    }
    let relay = super::relay_of(&app)?;
    let backend = super::backend_of(&app)?;
    super::blocking(move || {
        let card = card_in_history(backend.as_ref(), &room, &card_id)?;
        if !valid_card(&card) || card.secret_drop.is_none() {
            return Err("invalid secret card".into());
        }
        let scope = relay
            .trust_state()?
            .self_fp
            .ok_or_else(|| "chat is not paired".to_owned())?;
        if pending_file_exists(&scope, &card_id, &room) {
            return Ok(SecretDropStatus::SavePending);
        }
        if card.secret_drop.as_ref().is_some_and(|meta| meta.expires_at_ms <= now_ms()) {
            return Ok(SecretDropStatus::Expired);
        }
        let Some(cap) = SecretCapStore::get(&scope, &card_id)? else {
            return Ok(SecretDropStatus::Preparing);
        };
        if cap.state == SecretCapState::Ready
            && (!cap_matches_card(&cap, &card)
                || !relay.is_bound_runner(&room.machine, &cap.sender_device, &cap.sender_fp))
        {
            return Ok(SecretDropStatus::Preparing);
        }
        if cap.state == SecretCapState::Ready && cap.expires_at_ms <= now_ms() {
            SecretCapStore::mark(&scope, &card_id, SecretCapState::Expired)?;
            return Ok(SecretDropStatus::Expired);
        }
        Ok(match cap.state {
            SecretCapState::Ready => SecretDropStatus::Ready,
            SecretCapState::Opened => SecretDropStatus::Opened,
            SecretCapState::Expired => SecretDropStatus::Expired,
            SecretCapState::Uncertain => SecretDropStatus::Uncertain,
            SecretCapState::SaveFailed => SecretDropStatus::SaveFailed,
        })
    })
    .await
}

#[tauri::command]
pub async fn manager_secret_drop_reveal<R: Runtime>(
    window: Webview<R>,
    app: AppHandle<R>,
    card_id: String,
    room: RoomRef,
) -> Result<SecretDropReveal, String> {
    if !super::is_manager_label(window.label())
        || !valid_card_id(&card_id)
        || room.kind != RoomKind::Manager
        || room.session.is_some()
    {
        return Err("invalid secret card".into());
    }
    let relay = super::relay_of(&app)?;
    let backend = super::backend_of(&app)?;
    super::blocking(move || {
        // Serialize destructive reads across windows and repeated button presses.
        let _claim = REVEAL_LOCK
            .lock()
            .map_err(|_| "secret reveal is unavailable")?;
        let card = card_in_history(backend.as_ref(), &room, &card_id)?;
        if !valid_card(&card) || card.secret_drop.is_none() {
            return Err("invalid secret card".into());
        }
        let scope = relay
            .trust_state()?
            .self_fp
            .ok_or_else(|| "chat is not paired".to_owned())?;
        let mut cap = SecretCapStore::get(&scope, &card_id)?
            .ok_or_else(|| "secret capability is not ready".to_owned())?;
        if cap.state != SecretCapState::Ready
            || !cap_matches_card(&cap, &card)
            || !relay.is_bound_runner(&room.machine, &cap.sender_device, &cap.sender_fp)
        {
            return Err("secret capability does not match this card".into());
        }
        if cap.expires_at_ms <= now_ms() {
            SecretCapStore::mark(&scope, &card_id, SecretCapState::Expired)?;
            return Err("ConsumedOrExpired".into());
        }
        let is_file = card
            .secret_drop
            .as_ref()
            .is_some_and(|x| x.content_kind == "file");
        let folder = if is_file {
            let picked = app
                .dialog()
                .file()
                .set_title("Save one-time file in folder")
                .blocking_pick_folder()
                .ok_or_else(|| "cancelled".to_owned())?;
            Some(
                picked
                    .into_path()
                    .map_err(|_| "invalid save folder".to_owned())?,
            )
        } else {
            None
        };
        if let Some(dir) = folder.as_ref() {
            // Detect unavailable or read-only targets before the destructive service request.
            tempfile::NamedTempFile::new_in(dir).map_err(|_| "save folder is not writable")?;
        }
        super::presence::confirm_secret_reveal()?;
        let url = Zeroizing::new(
            cap.url
                .take()
                .ok_or_else(|| "secret capability is not ready".to_owned())?,
        );
        // Clear the stored bearer before the destructive POST. A timeout must not trigger a retry.
        SecretCapStore::mark(&scope, &card_id, SecretCapState::Uncertain)?;
        match read_once(&url) {
            Ok(OpenedSecret::Text(text)) if !is_file => {
                let _ = SecretCapStore::mark(&scope, &card_id, SecretCapState::Opened);
                Ok(SecretDropReveal::Text {
                    text: text.as_str().to_owned(),
                })
            }
            Ok(OpenedSecret::File { name, bytes, .. }) if is_file => {
                match write_revealed_file(folder.as_ref().unwrap(), &name, &bytes) {
                    Ok(saved_path) => {
                        let _ = SecretCapStore::mark(&scope, &card_id, SecretCapState::Opened);
                        Ok(SecretDropReveal::File { saved_path })
                    }
                    Err(_) => {
                        remember_failed_file(&scope, &card_id, room.clone(), name, bytes)?;
                        let _ = SecretCapStore::mark(&scope, &card_id, SecretCapState::SaveFailed);
                        Err("FileSavePending".into())
                    }
                }
            }
            Ok(_) => Err("ReadUncertain".into()),
            Err(OneTimeError::ConsumedOrExpired) => {
                let _ = SecretCapStore::mark(&scope, &card_id, SecretCapState::Expired);
                Err("ConsumedOrExpired".into())
            }
            Err(_) => Err("ReadUncertain".into()),
        }
    })
    .await
}

#[tauri::command]
pub async fn manager_secret_drop_retry_save<R: Runtime>(
    window: Webview<R>, app: AppHandle<R>, card_id: String, room: RoomRef,
) -> Result<SecretDropReveal, String> {
    if !super::is_manager_label(window.label()) || !valid_card_id(&card_id) || room.kind != RoomKind::Manager || room.session.is_some() {
        return Err("invalid secret card".into());
    }
    let relay = super::relay_of(&app)?;
    let backend = super::backend_of(&app)?;
    super::blocking(move || {
        let _claim = REVEAL_LOCK.lock().map_err(|_| "secret reveal is unavailable")?;
        let card = card_in_history(backend.as_ref(), &room, &card_id)?;
        if !valid_card(&card) || card.secret_drop.as_ref().is_none_or(|meta| meta.content_kind != "file") {
            return Err("invalid secret file card".into());
        }
        let scope = relay.trust_state()?.self_fp.ok_or_else(|| "chat is not paired".to_owned())?;
        if !pending_file_exists(&scope, &card_id, &room) { return Err("FileSaveExpired".into()); }
        let folder = app.dialog().file().set_title("Save one-time file in folder").blocking_pick_folder()
            .ok_or_else(|| "cancelled".to_owned())?.into_path().map_err(|_| "invalid save folder".to_owned())?;
        tempfile::NamedTempFile::new_in(&folder).map_err(|_| "save folder is not writable".to_owned())?;
        super::presence::confirm_secret_reveal()?;
        let saved_path = save_pending_file(&scope, &card_id, &room, &folder)?;
        let _ = SecretCapStore::mark(&scope, &card_id, SecretCapState::Opened);
        Ok(SecretDropReveal::File { saved_path })
    }).await
}

const MAX_SECRET_NOTE_LEN: usize = 120;

#[derive(Serialize)]
pub struct CreatedSecret {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub expires_at_ms: u64,
}

impl Drop for CreatedSecret {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.url);
    }
}

fn validate_secret_create_input(text: &str, note: Option<&str>) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Err("secret text is empty".into());
    }
    if text.len() > MAX_TEXT {
        return Err("secret exceeds the supported size".into());
    }
    let Some(raw_note) = note else {
        return Ok(None);
    };
    let trimmed = raw_note.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_SECRET_NOTE_LEN {
        return Err("secret label is too long".into());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("secret label contains invalid characters".into());
    }
    Ok(Some(trimmed.to_owned()))
}

#[tauri::command]
pub async fn manager_secret_create<R: Runtime>(
    window: Webview<R>,
    text: String,
    note: Option<String>,
) -> Result<CreatedSecret, String> {
    let secret = Zeroizing::new(text);
    if !super::is_manager_label(window.label()) {
        return Err("invalid Manager window".into());
    }
    let clean_note = validate_secret_create_input(&secret, note.as_deref())?;
    super::blocking(move || {
        let link = save_text(secret.as_bytes()).map_err(|e| e.to_string())?;
        let expires_at_ms = now_ms().saturating_add(u64::from(DEFAULT_TTL_SECONDS) * 1000);
        Ok(CreatedSecret {
            url: link.expose().to_owned(),
            note: clean_note,
            expires_at_ms,
        })
    })
    .await
}

/// Reauthenticate before showing a result that arrived while Manager was hidden.
/// No bearer URL or revealed content crosses this command boundary.
#[tauri::command]
pub async fn manager_secret_drop_reauth<R: Runtime>(window: Webview<R>) -> Result<(), String> {
    if !super::is_manager_label(window.label()) {
        return Err("invalid Manager window".into());
    }
    super::blocking(super::presence::confirm_secret_reveal).await
}

#[cfg(test)]
mod tests {
    use super::super::backend::{Author, SecretDropWire};
    use super::*;

    const LINK: &str = "https://onetime.aow.space/v/#ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnop";

    #[test]
    fn accepts_only_exact_host_and_fragment_shape() {
        assert!(valid_url(LINK));
        for value in [
            "http://onetime.aow.space/v/#ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnop",
            "https://onetime.aow.space.evil.test/v/#ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnop",
            "https://onetime.aow.space/v/?x=1#ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnop",
            "https://onetime.aow.space/v/#short",
            "https://onetime.aow.space/path/#ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnop",
        ] {
            assert!(!valid_url(value), "unexpectedly accepted {value}");
        }
    }

    #[test]
    fn card_ids_are_fixed_hex() {
        assert!(valid_card_id("m_0123456789abcdef0123456789abcdef"));
        assert!(!valid_card_id("m_0123456789abcdef0123456789abcdefz"));
        assert!(!valid_card_id("m_0123456789ABCDEF0123456789abcdef"));
    }

    #[test]
    fn sender_fixture_is_a_valid_desktop_card() {
        let message: ChatMessage = serde_json::from_str(include_str!(
            "../../../crates/tmgr-ipc/tests/fixtures/secret_drop_card_v1.json"
        ))
        .unwrap();
        assert!(valid_card(&message));
        assert_eq!(message.author.machine.as_deref(), Some(message.room.machine.as_str()));
    }

    #[test]
    fn secret_card_requires_runner_author_identity() {
        let mut message = card(LINK);
        message.author.id = "someone-else".into();
        assert!(!valid_card(&message));
        message = card(LINK);
        message.author.machine = None;
        assert!(!valid_card(&message));
        message = card(LINK);
        message.author.agent = Some("agent".into());
        assert!(!valid_card(&message));
    }

    #[test]
    fn secret_card_expiry_uses_shared_ipc_bound() {
        let mut message = card(LINK);
        message.ts_ms = 1_000;
        message.secret_drop.as_mut().unwrap().expires_at_ms = message.ts_ms + 3_720_000;
        assert!(valid_card(&message));
        message.secret_drop.as_mut().unwrap().expires_at_ms += 1;
        assert!(!valid_card(&message));
    }

    #[test]
    fn secret_card_wire_rejects_fields_hidden_by_desktop_message_type() {
        let raw: serde_json::Value = serde_json::from_str(include_str!(
            "../../../crates/tmgr-ipc/tests/fixtures/secret_drop_card_v1.json"
        ))
        .unwrap();
        assert!(valid_card_wire(&raw));
        for (field, value) in [
            ("device", serde_json::json!("mobile")),
            ("agent", serde_json::json!("agent")),
        ] {
            let mut altered = raw.clone();
            altered["author"][field] = value;
            assert!(!valid_card_wire(&altered), "accepted author.{field}");
        }
        let mut altered = raw.clone();
        altered["session_meta"] = serde_json::json!({"state":"working"});
        assert!(!valid_card_wire(&altered));
        let mut altered = raw.clone();
        altered["user_turn"] = serde_json::json!(true);
        assert!(!valid_card_wire(&altered));
    }

    #[test]
    fn failed_bearer_write_releases_only_its_new_index_slot() {
        let mut index = vec![
            CapIndexEntry { card_id: "m_00000000000000000000000000000001".into(), expires_at_ms: 100 },
            CapIndexEntry { card_id: "m_00000000000000000000000000000002".into(), expires_at_ms: 200 },
        ];
        without_cap_slot(&mut index, "m_00000000000000000000000000000002", 200);
        assert_eq!(index.len(), 1);
        assert_eq!(index[0].card_id, "m_00000000000000000000000000000001");
        // Repeating cleanup is safe when a failed vault write is retried.
        without_cap_slot(&mut index, "m_00000000000000000000000000000002", 200);
        assert_eq!(index.len(), 1);
        without_cap_slot(&mut index, "m_00000000000000000000000000000001", 999);
        assert_eq!(index.len(), 1);
    }

    #[test]
    fn failed_file_save_can_retry_from_short_lived_native_memory() {
        let dir = tempfile::tempdir().unwrap();
        let room = card(LINK).room;
        let card_id = "m_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let scope = "b".repeat(64);
        let bytes = Zeroizing::new(b"test-only-file".to_vec());
        assert!(write_revealed_file(&dir.path().join("missing"), "note.txt", &bytes).is_err());
        remember_failed_file(&scope, card_id, room.clone(), "note.txt".into(), bytes).unwrap();
        assert!(pending_file_exists(&scope, card_id, &room));
        assert_eq!(save_pending_file("wrong-scope", card_id, &room, dir.path()), Err("FileSaveExpired".into()));
        let path = save_pending_file(&scope, card_id, &room, dir.path()).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"test-only-file");
        assert!(!pending_file_exists(&scope, card_id, &room));
    }

    fn card(url: &str) -> ChatMessage {
        let digest = Sha256::digest(url.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        ChatMessage {
            v: 1,
            id: "m_0123456789abcdef0123456789abcdef".into(),
            room: RoomRef {
                kind: RoomKind::Manager,
                machine: "mx_1".into(),
                session: None,
            },
            author: Author {
                kind: "system".into(),
                id: "runner".into(),
                machine: Some("mx_1".into()),
                agent: None,
            },
            ts_ms: 1000,
            kind: "text".into(),
            body_md: "One-time secret".into(),
            attachments: vec![],
            reply_to: None,
            decision: None,
            user_turn: false,
            mention: None,
            poll: None,
            artifact: None,
            dialog_ref: None,
            secret_drop: Some(SecretDropWire {
                v: 1,
                content_kind: "text".into(),
                expires_at_ms: 3_600_000,
                cap_sha256: digest,
            }),
        }
    }

    #[test]
    fn cap_requires_exact_card_hash_room_sender_machine_and_expiry() {
        let card = card(LINK);
        let cap = SavedSecretCap {
            card_id: card.id.clone(),
            room: card.room.clone(),
            url: Some(LINK.into()),
            sender_device: "runner-device".into(),
            sender_fp: "a".repeat(64),
            expires_at_ms: 3_600_000,
            state: SecretCapState::Ready,
        };
        assert!(cap_matches_card(&cap, &card));
        let mut altered = card.clone();
        altered.secret_drop.as_mut().unwrap().cap_sha256 = "b".repeat(64);
        assert!(!cap_matches_card(&cap, &altered));
        altered = card.clone();
        altered.room.machine = "mx_other".into();
        assert!(!cap_matches_card(&cap, &altered));
        altered = card.clone();
        altered.author.machine = None;
        assert!(!cap_matches_card(&cap, &altered));
        altered = card.clone();
        altered.secret_drop.as_mut().unwrap().expires_at_ms += 1;
        assert!(!cap_matches_card(&cap, &altered));
    }

    #[test]
    fn saves_file_with_restricted_permissions_and_no_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let first = write_revealed_file(dir.path(), "../../secret\n.txt", b"first").unwrap();
        let second = write_revealed_file(dir.path(), "../../secret\n.txt", b"second").unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&first).unwrap(), b"first");
        assert_eq!(std::fs::read(&second).unwrap(), b"second");
        assert!(std::path::Path::new(&first).parent().unwrap() == dir.path());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&first).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn serializing_chat_card_does_not_include_capability_url() {
        let json = serde_json::to_string(&card(LINK)).unwrap();
        assert!(!json.contains(LINK));
        assert!(!json.contains("onetime.aow.space"));
    }

    #[test]
    fn card_metadata_rejects_injected_bearer_url() {
        let mut value = serde_json::to_value(card(LINK)).unwrap();
        value["secret_drop"]["url"] = serde_json::json!(LINK);
        assert!(serde_json::from_value::<ChatMessage>(value).is_err());
    }

    #[test]
    fn secret_create_validates_text_and_note() {
        assert!(validate_secret_create_input("", None).is_err());
        assert!(validate_secret_create_input("   \n\t ", None).is_err());
        assert!(validate_secret_create_input(&"x".repeat(MAX_TEXT + 1), None).is_err());
        assert_eq!(validate_secret_create_input("ok", Some("   ")).unwrap(), None);
        assert_eq!(
            validate_secret_create_input("ok", Some("  Stripe test key  "))
                .unwrap()
                .as_deref(),
            Some("Stripe test key")
        );
        assert!(validate_secret_create_input("ok", Some("bad\nlabel")).is_err());
        assert!(
            validate_secret_create_input("ok", Some(&"a".repeat(MAX_SECRET_NOTE_LEN + 1))).is_err()
        );
    }

    #[test]
    fn created_secret_serializes_expected_fields() {
        let with_note = CreatedSecret {
            url: LINK.into(),
            note: Some("Stripe key".into()),
            expires_at_ms: 12345,
        };
        let v = serde_json::to_value(&with_note).unwrap();
        assert_eq!(v["url"], LINK);
        assert_eq!(v["note"], "Stripe key");
        assert_eq!(v["expires_at_ms"], 12345);

        let without_note = CreatedSecret {
            url: LINK.into(),
            note: None,
            expires_at_ms: 12345,
        };
        let v2 = serde_json::to_value(&without_note).unwrap();
        assert!(v2.get("note").is_none());
    }
}
