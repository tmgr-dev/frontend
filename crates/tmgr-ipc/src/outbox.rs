use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE: &str = "outbox.json";
pub const LOCK: &str = "outbox.lock";
pub const SOCK: &str = "outbox.sock";

const ALLOWED_SCHEMES: [&str; 5] = ["https:", "http:", "tg:", "slack:", "mailto:"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OutboxChannel {
    Telegram,
    Jira,
    Gitlab,
    Rocketchat,
    Slack,
    Email,
    #[default]
    Other,
}

impl OutboxChannel {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tg" | "telegram" => Self::Telegram,
            "jira" => Self::Jira,
            "gl" | "gitlab" => Self::Gitlab,
            "rc" | "rocketchat" | "rocket.chat" => Self::Rocketchat,
            "slack" => Self::Slack,
            "email" | "mail" => Self::Email,
            _ => Self::Other,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Telegram => "Telegram",
            Self::Jira => "Jira",
            Self::Gitlab => "GitLab",
            Self::Rocketchat => "Rocket.Chat",
            Self::Slack => "Slack",
            Self::Email => "Email",
            Self::Other => "App",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OutboxUrgency {
    Urgent,
    Promise,
    #[default]
    Normal,
}

impl OutboxUrgency {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "urgent" | "hot" => Self::Urgent,
            "promise" => Self::Promise,
            _ => Self::Normal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum OutboxState {
    #[default]
    Pending,
    Done,
    Snoozed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxLastTopic {
    pub topic: String,
    pub status: String,
    pub waiting_for: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxReplyTarget {
    pub author: String,
    pub time: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxContextMessage {
    pub author: String,
    pub time: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_target: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxVariant {
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxItem {
    pub id: String,
    pub channel: OutboxChannel,
    pub who: String,
    #[serde(default, rename = "where")]
    pub where_: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deep_link: Option<String>,
    #[serde(default)]
    pub urgency: OutboxUrgency,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promise_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_topic: Option<OutboxLastTopic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_target: Option<OutboxReplyTarget>,
    #[serde(default)]
    pub context_messages: Vec<OutboxContextMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_summary: Option<String>,
    #[serde(default)]
    pub variants: Vec<OutboxVariant>,
    #[serde(default)]
    pub active_variant_index: usize,
    pub draft_text: String,
    #[serde(default)]
    pub state: OutboxState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OutboxCreateIn {
    pub channel: OutboxChannel,
    pub who: String,
    #[serde(default, rename = "where")]
    pub where_: String,
    #[serde(default)]
    pub deep_link: Option<String>,
    #[serde(default)]
    pub urgency: OutboxUrgency,
    #[serde(default)]
    pub promise_label: Option<String>,
    #[serde(default)]
    pub last_topic: Option<OutboxLastTopic>,
    #[serde(default)]
    pub reply_target: Option<OutboxReplyTarget>,
    #[serde(default)]
    pub context_messages: Vec<OutboxContextMessage>,
    #[serde(default)]
    pub context_summary: Option<String>,
    #[serde(default)]
    pub variants: Vec<OutboxVariant>,
    #[serde(default)]
    pub active_variant_index: usize,
    pub draft_text: String,
    #[serde(default)]
    pub state: Option<OutboxState>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct OutboxFile {
    version: u32,
    items: Vec<OutboxItem>,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub fn new_outbox_id() -> String {
    static LAST_MS: Mutex<u64> = Mutex::new(0);
    let now = now_ms().max(0) as u64;
    let ms = {
        let mut last = LAST_MS.lock().unwrap_or_else(|p| p.into_inner());
        *last = now.max(*last + 1);
        *last & 0xffff_ffff_ffff
    };
    let mut r = [0u8; 8];
    getrandom::fill(&mut r).expect("system random source");
    let hex: String = r.iter().map(|b| format!("{b:02x}")).collect();
    format!("ob_{ms:012x}{hex}")
}

pub fn valid_outbox_id(id: &str) -> bool {
    id.strip_prefix("ob_").is_some_and(|rest| {
        rest.len() == 28 && rest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

pub fn validate_deep_link(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("deepLink cannot be empty".to_owned());
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) || trimmed.contains(char::is_whitespace) {
        return Err("deepLink contains invalid characters".to_owned());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !ALLOWED_SCHEMES
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return Err("deepLink must use https, http, tg, slack, or mailto".to_owned());
    }
    Ok(trimmed.to_owned())
}

pub fn outbox_dir() -> io::Result<PathBuf> {
    if let Some(p) = std::env::var_os("TMGR_OUTBOX_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(p));
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
        Ok(home.join("Library/Application Support/dev.tmgr.desktop/outbox"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let home = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
        let data = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"));
        Ok(data.join("dev.tmgr.desktop/outbox"))
    }
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is not set"))?;
        Ok(appdata.join("dev.tmgr.desktop\\outbox"))
    }
}

pub fn notify_desktop(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let sock = dir.join(SOCK);
        if let Ok(mut stream) = UnixStream::connect(sock) {
            let _ = stream.write_all(b"changed\n");
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

pub struct OutboxStore {
    dir: PathBuf,
}

impl OutboxStore {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, String> {
        let dir = dir.into();
        ensure_dir(&dir).map_err(|e| format!("failed to prepare outbox dir: {e}"))?;
        Ok(Self { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn list(&self) -> Result<Vec<OutboxItem>, String> {
        self.list_with_woken().map(|(items, _)| items)
    }

    pub fn list_with_woken(&self) -> Result<(Vec<OutboxItem>, bool), String> {
        self.with_lock(|data| {
            let now = now_ms();
            let mut changed = false;
            for item in &mut data.items {
                if item.state == OutboxState::Snoozed
                    && item.snoozed_until.is_some_and(|until| until <= now)
                {
                    item.state = OutboxState::Pending;
                    item.snoozed_until = None;
                    item.updated_at = now;
                    changed = true;
                }
            }
            let mut items = data.items.clone();
            items.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
            Ok((changed, (items, changed)))
        })
    }

    pub fn wake_expired(&self) -> Result<bool, String> {
        self.list_with_woken().map(|(_, woken)| woken)
    }

    pub fn pending_count(&self) -> Result<usize, String> {
        let items = self.list()?;
        Ok(items
            .into_iter()
            .filter(|i| i.state == OutboxState::Pending)
            .count())
    }

    pub fn create(&self, input: OutboxCreateIn) -> Result<OutboxItem, String> {
        let who = input.who.trim().to_owned();
        if who.is_empty() {
            return Err("who is required".to_owned());
        }
        let draft_text = input.draft_text.trim().to_owned();
        if draft_text.is_empty() {
            return Err("draftText is required".to_owned());
        }
        let deep_link = match input.deep_link {
            Some(ref link) if !link.trim().is_empty() => Some(validate_deep_link(link)?),
            _ => None,
        };
        let now = now_ms();
        let mut variants = input.variants;
        if variants.is_empty() {
            variants.push(OutboxVariant {
                label: "1 · Direct".to_owned(),
                text: draft_text.clone(),
            });
        }
        let active_variant_index = input
            .active_variant_index
            .min(variants.len().saturating_sub(1));
        let item = OutboxItem {
            id: new_outbox_id(),
            channel: input.channel,
            who,
            where_: input.where_.trim().to_owned(),
            deep_link,
            urgency: input.urgency,
            promise_label: input
                .promise_label
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
            last_topic: input.last_topic,
            reply_target: input.reply_target,
            context_messages: input.context_messages,
            context_summary: input
                .context_summary
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
            variants,
            active_variant_index,
            draft_text,
            state: match input.state {
                Some(OutboxState::Done) => OutboxState::Done,
                _ => OutboxState::Pending,
            },
            snoozed_until: None,
            created_at: now,
            updated_at: now,
        };
        self.with_lock(|data| {
            data.items.insert(0, item.clone());
            Ok((true, item))
        })
    }

    pub fn update_draft(
        &self,
        id: &str,
        draft_text: String,
        active_variant_index: Option<usize>,
    ) -> Result<OutboxItem, String> {
        self.with_lock(|data| {
            let item = data
                .items
                .iter_mut()
                .find(|i| i.id == id)
                .ok_or_else(|| format!("outbox item not found: {id}"))?;
            if item.state != OutboxState::Pending {
                return Err(format!("cannot update draft for non-pending item: {id}"));
            }
            item.draft_text = draft_text;
            if let Some(idx) = active_variant_index {
                if !item.variants.is_empty() {
                    item.active_variant_index = idx.min(item.variants.len() - 1);
                }
            }
            item.updated_at = now_ms();
            Ok((true, item.clone()))
        })
    }

    pub fn mark_done(&self, id: &str) -> Result<OutboxItem, String> {
        self.with_lock(|data| {
            let item = data
                .items
                .iter_mut()
                .find(|i| i.id == id)
                .ok_or_else(|| format!("outbox item not found: {id}"))?;
            if item.state != OutboxState::Pending {
                return Err(format!("cannot mark non-pending item done: {id}"));
            }
            item.state = OutboxState::Done;
            item.snoozed_until = None;
            item.updated_at = now_ms();
            Ok((true, item.clone()))
        })
    }

    pub fn snooze(&self, id: &str, snoozed_until: i64) -> Result<OutboxItem, String> {
        self.with_lock(|data| {
            let item = data
                .items
                .iter_mut()
                .find(|i| i.id == id)
                .ok_or_else(|| format!("outbox item not found: {id}"))?;
            if item.state != OutboxState::Pending {
                return Err(format!("cannot snooze non-pending item: {id}"));
            }
            item.state = OutboxState::Snoozed;
            item.snoozed_until = Some(snoozed_until);
            item.updated_at = now_ms();
            Ok((true, item.clone()))
        })
    }

    pub fn restore(&self, id: &str) -> Result<OutboxItem, String> {
        self.with_lock(|data| {
            let item = data
                .items
                .iter_mut()
                .find(|i| i.id == id)
                .ok_or_else(|| format!("outbox item not found: {id}"))?;
            if item.state == OutboxState::Pending {
                return Err(format!("item is already pending: {id}"));
            }
            item.state = OutboxState::Pending;
            item.snoozed_until = None;
            item.updated_at = now_ms();
            Ok((true, item.clone()))
        })
    }

    pub fn delete(&self, id: &str) -> Result<bool, String> {
        self.with_lock(|data| {
            let Some(pos) = data.items.iter().position(|i| i.id == id) else {
                return Ok((false, false));
            };
            if data.items[pos].state == OutboxState::Pending {
                return Err(format!("cannot delete pending item: {id}"));
            }
            data.items.remove(pos);
            Ok((true, true))
        })
    }

    fn with_lock<T>(
        &self,
        f: impl FnOnce(&mut OutboxFile) -> Result<(bool, T), String>,
    ) -> Result<T, String> {
        let _guard = LockGuard::acquire(&self.dir.join(LOCK))?;
        let path = self.dir.join(FILE);
        let mut data = read_store(&path)?;
        let (dirty, result) = f(&mut data)?;
        if dirty {
            data.version = 1;
            write_store_atomic(&self.dir, &path, &data)?;
        }
        Ok(result)
    }
}

fn ensure_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        crate::dirs::ensure_private_dir(dir)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir)
    }
}

fn read_store(path: &Path) -> Result<OutboxFile, String> {
    match fs::read_to_string(path) {
        Ok(raw) if raw.trim().is_empty() => Ok(OutboxFile {
            version: 1,
            items: Vec::new(),
        }),
        Ok(raw) => serde_json::from_str(&raw).map_err(|e| format!("corrupt outbox store: {e}")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(OutboxFile {
            version: 1,
            items: Vec::new(),
        }),
        Err(e) => Err(format!("failed to read outbox store: {e}")),
    }
}

fn write_store_atomic(dir: &Path, path: &Path, data: &OutboxFile) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(data).map_err(|e| e.to_string())?;
    let mut r = [0u8; 6];
    getrandom::fill(&mut r).expect("system random source");
    let suffix: String = r.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = dir.join(format!(".outbox.tmp.{suffix}"));

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("failed to create temp outbox file: {e}"))?;
    if let Err(e) = file.write_all(&json).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed to write outbox store: {e}"));
    }
    drop(file);
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("failed to replace outbox store: {e}")
    })
}

struct LockGuard {
    #[cfg(unix)]
    file: File,
}

impl LockGuard {
    fn acquire(path: &Path) -> Result<Self, String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            use std::os::unix::io::AsRawFd;
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(path)
                .map_err(|e| format!("failed to open outbox lock: {e}"))?;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
            if rc != 0 {
                return Err(format!(
                    "failed to lock outbox: {}",
                    io::Error::last_os_error()
                ));
            }
            Ok(Self { file })
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(Self {})
        }
    }
}

#[cfg(unix)]
impl Drop for LockGuard {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::{tempdir, TempDir};

    fn private_dir() -> TempDir {
        let dir = tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        dir
    }

    fn sample_input() -> OutboxCreateIn {
        OutboxCreateIn {
            channel: OutboxChannel::Telegram,
            who: "Alex (Product)".to_owned(),
            where_: "Direct message".to_owned(),
            deep_link: Some("tg://resolve?domain=alex_pm".to_owned()),
            urgency: OutboxUrgency::Urgent,
            promise_label: Some("Client waiting".to_owned()),
            last_topic: Some(OutboxLastTopic {
                topic: "CSV export fix".to_owned(),
                status: "Released in 0.9.220".to_owned(),
                waiting_for: "Confirm to Alex".to_owned(),
            }),
            reply_target: Some(OutboxReplyTarget {
                author: "Alex".to_owned(),
                time: "09:38".to_owned(),
                text: "Did it ship?".to_owned(),
            }),
            context_messages: vec![OutboxContextMessage {
                author: "Alex".to_owned(),
                time: "09:38".to_owned(),
                text: "Did it ship?".to_owned(),
                is_target: Some(true),
            }],
            context_summary: None,
            variants: vec![
                OutboxVariant {
                    label: "1 · Direct".to_owned(),
                    text: "Yes, shipped.".to_owned(),
                },
                OutboxVariant {
                    label: "2 · Short".to_owned(),
                    text: "Shipped in 0.9.220.".to_owned(),
                },
            ],
            active_variant_index: 0,
            draft_text: "Yes, shipped.".to_owned(),
            state: None,
        }
    }

    #[test]
    fn create_update_snooze_done_restore_delete_roundtrip() {
        let dir = private_dir();
        let store = OutboxStore::open(dir.path().join("outbox")).unwrap();
        assert_eq!(store.pending_count().unwrap(), 0);

        let created = store.create(sample_input()).unwrap();
        assert!(valid_outbox_id(&created.id));
        assert_eq!(created.state, OutboxState::Pending);
        assert_eq!(store.pending_count().unwrap(), 1);

        let updated = store
            .update_draft(&created.id, "Shipped in 0.9.220.".to_owned(), Some(1))
            .unwrap();
        assert_eq!(updated.draft_text, "Shipped in 0.9.220.");
        assert_eq!(updated.active_variant_index, 1);

        let future = now_ms() + 3_600_000;
        let snoozed = store.snooze(&created.id, future).unwrap();
        assert_eq!(snoozed.state, OutboxState::Snoozed);
        assert_eq!(snoozed.snoozed_until, Some(future));
        assert_eq!(store.pending_count().unwrap(), 0);

        let restored = store.restore(&created.id).unwrap();
        assert_eq!(restored.state, OutboxState::Pending);
        assert_eq!(restored.snoozed_until, None);
        assert_eq!(store.pending_count().unwrap(), 1);

        let done = store.mark_done(&created.id).unwrap();
        assert_eq!(done.state, OutboxState::Done);
        assert_eq!(store.pending_count().unwrap(), 0);
        assert!(store.snooze(&created.id, future).is_err());
        assert!(store
            .update_draft(&created.id, "nope".to_owned(), None)
            .is_err());

        let restored_from_done = store.restore(&created.id).unwrap();
        assert_eq!(restored_from_done.state, OutboxState::Pending);
        assert!(store.restore(&created.id).is_err());
        assert!(store.delete(&created.id).is_err());

        store.mark_done(&created.id).unwrap();
        assert!(store.delete(&created.id).unwrap());
        assert!(!store.delete(&created.id).unwrap());
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn expired_snooze_auto_wakes_on_list() {
        let dir = private_dir();
        let store = OutboxStore::open(dir.path().join("outbox")).unwrap();
        let created = store.create(sample_input()).unwrap();
        store.snooze(&created.id, now_ms() - 1000).unwrap();

        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].state, OutboxState::Pending);
        assert_eq!(listed[0].snoozed_until, None);
    }

    #[test]
    fn validates_deep_link_schemes() {
        assert!(validate_deep_link("https://gitlab.com/org/repo/-/merge_requests/1").is_ok());
        assert!(validate_deep_link("http://localhost:3000/chat").is_ok());
        assert!(validate_deep_link("tg://resolve?domain=alex").is_ok());
        assert!(validate_deep_link("slack://channel?team=T1&id=C1").is_ok());
        assert!(validate_deep_link("mailto:alex@example.com").is_ok());

        assert!(validate_deep_link("javascript:alert(1)").is_err());
        assert!(validate_deep_link("file:///etc/passwd").is_err());
        assert!(validate_deep_link("data:text/html,hi").is_err());
        assert!(validate_deep_link("https://example.com/\nfoo").is_err());
        assert!(validate_deep_link("   ").is_err());
    }

    #[test]
    fn deserializes_minimal_create_input_without_where() {
        let raw = r#"{"channel":"telegram","who":"@alex","draftText":"Hi"}"#;
        let parsed: OutboxCreateIn = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.channel, OutboxChannel::Telegram);
        assert_eq!(parsed.who, "@alex");
        assert_eq!(parsed.where_, "");
        assert_eq!(parsed.draft_text, "Hi");
    }
}
