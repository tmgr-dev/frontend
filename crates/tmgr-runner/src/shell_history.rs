use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::redact::looks_secret;

const MAX_COMMAND: usize = 4096;
const ROTATE_AT: u64 = 5 * 1024 * 1024;
const KEEP: usize = 10_000;
const DEFAULT_LIMIT: usize = 100;
const MAX_LIMIT: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub command: String,
    pub cwd: Option<String>,
    pub exit: Option<i32>,
    pub started_ms: u64,
    pub duration_ms: u64,
    pub session: String,
}

type Cache = Arc<Mutex<Option<Vec<Entry>>>>;

fn shared_cache(path: &Path) -> Cache {
    static CACHES: OnceLock<Mutex<std::collections::HashMap<PathBuf, Cache>>> = OnceLock::new();
    CACHES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(path.to_path_buf())
        .or_default()
        .clone()
}

fn lock_cache(c: &Cache) -> std::sync::MutexGuard<'_, Option<Vec<Entry>>> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug)]
pub struct ShellHistory {
    path: PathBuf,
    cache: Cache,
}

impl ShellHistory {
    pub fn new(dir: &Path) -> Self {
        let path = dir.join("shell-history").join("history.jsonl");
        Self {
            cache: shared_cache(&path),
            path,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn ensure_dir(&self) -> io::Result<()> {
        let dir = self.path.parent().expect("history path has a parent");
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }

    pub fn append(&self, mut entry: Entry) -> io::Result<()> {
        if entry.command.trim().is_empty()
            || entry.command.starts_with(' ')
            || looks_secret(&entry.command)
        {
            return Ok(());
        }
        if entry.command.len() > MAX_COMMAND {
            let mut cut = MAX_COMMAND;
            while !entry.command.is_char_boundary(cut) {
                cut -= 1;
            }
            entry.command.truncate(cut);
        }
        self.ensure_dir()?;
        let mut line = serde_json::to_vec(&entry).map_err(io::Error::other)?;
        line.push(b'\n');
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&self.path)?;
        f.write_all(&line)?;
        if let Some(cached) = lock_cache(&self.cache).as_mut() {
            cached.push(entry);
            let extra = cached.len().saturating_sub(KEEP);
            cached.drain(..extra);
        }
        if f.metadata()?.len() > ROTATE_AT {
            drop(f);
            self.rotate()?;
        }
        Ok(())
    }

    pub fn with_entries<R>(&self, f: impl FnOnce(&[Entry]) -> R) -> R {
        let mut guard = lock_cache(&self.cache);
        let entries = guard.get_or_insert_with(|| {
            let mut all = self.read_all();
            all.retain(|e| !looks_secret(&e.command));
            let skip = all.len().saturating_sub(KEEP);
            all.drain(..skip);
            all
        });
        f(entries)
    }

    fn read_all(&self) -> Vec<Entry> {
        let Ok(bytes) = read_nofollow(&self.path) else {
            return Vec::new();
        };
        String::from_utf8_lossy(&bytes)
            .lines()
            .filter_map(|l| serde_json::from_str::<Entry>(l).ok())
            .collect()
    }

    fn rotate(&self) -> io::Result<()> {
        let all = self.read_all();
        let skip = all.len().saturating_sub(KEEP);
        let mut out = Vec::new();
        for e in &all[skip..] {
            out.extend(serde_json::to_vec(e).map_err(io::Error::other)?);
            out.push(b'\n');
        }
        crate::wire::write_atomic(&self.path, &out)?;
        *lock_cache(&self.cache) = None;
        Ok(())
    }

    pub fn query(
        &self,
        session: Option<&str>,
        cwd: Option<&str>,
        prefix: Option<&str>,
        limit: Option<usize>,
        before_ms: Option<u64>,
    ) -> Vec<Entry> {
        let limit = limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
        self.read_all()
            .into_iter()
            .rev()
            .filter(|e| session.is_none_or(|s| e.session == s))
            .filter(|e| cwd.is_none_or(|c| e.cwd.as_deref() == Some(c)))
            .filter(|e| prefix.is_none_or(|p| e.command.starts_with(p)))
            .filter(|e| before_ms.is_none_or(|b| e.started_ms < b))
            .filter(|e| !looks_secret(&e.command))
            .take(limit)
            .collect()
    }

    pub fn clear(&self) -> io::Result<()> {
        *lock_cache(&self.cache) = None;
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

fn read_nofollow(path: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn entry(cmd: &str, ts: u64) -> Entry {
        Entry {
            command: cmd.into(),
            cwd: Some("/w".into()),
            exit: Some(0),
            started_ms: ts,
            duration_ms: 5,
            session: "s_1".into(),
        }
    }

    fn store() -> (tempfile::TempDir, ShellHistory) {
        let d = tempfile::tempdir().unwrap();
        let h = ShellHistory::new(d.path());
        (d, h)
    }

    #[test]
    fn append_query_newest_first_and_private_modes() {
        let (d, h) = store();
        for i in 0..5 {
            h.append(entry(&format!("cmd{i}"), i)).unwrap();
        }
        let got = h.query(None, None, None, None, None);
        assert_eq!(got[0].command, "cmd4");
        assert_eq!(got.len(), 5);
        let dir_mode = std::fs::metadata(d.path().join("shell-history"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dir_mode & 0o777, 0o700);
        let file_mode = std::fs::metadata(h.path()).unwrap().permissions().mode();
        assert_eq!(file_mode & 0o777, 0o600);
    }

    #[test]
    fn skips_empty_and_space_prefixed_and_caps_length() {
        let (_d, h) = store();
        h.append(entry("", 1)).unwrap();
        h.append(entry("   ", 1)).unwrap();
        h.append(entry(" secret", 1)).unwrap();
        h.append(entry(&"é".repeat(3000), 2)).unwrap();
        let got = h.query(None, None, None, None, None);
        assert_eq!(got.len(), 1);
        assert!(got[0].command.len() <= 4096);
        assert!(got[0].command.chars().all(|c| c == 'é'));
    }

    #[test]
    fn secret_commands_are_never_stored_and_old_ones_are_hidden() {
        let (_d, h) = store();
        h.append(entry("export API_TOKEN=abc123", 1)).unwrap();
        h.append(entry("curl https://u:p@example.com", 2)).unwrap();
        h.append(entry("export PATH=/a:$PATH", 3)).unwrap();
        let raw = std::fs::read_to_string(h.path()).unwrap();
        assert!(!raw.contains("API_TOKEN") && !raw.contains("u:p@"));
        assert_eq!(h.query(None, None, None, None, None).len(), 1);

        let mut blob = serde_json::to_string(&entry("export DB_PASSWORD=x", 4)).unwrap();
        blob.push('\n');
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(h.path())
            .unwrap();
        f.write_all(blob.as_bytes()).unwrap();
        let got = h.query(None, None, None, None, None);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].command, "export PATH=/a:$PATH");
    }

    #[test]
    fn cache_is_shared_filtered_and_follows_appends_and_clear() {
        let (d, h) = store();
        h.append(entry("one", 1)).unwrap();
        let count = |h: &ShellHistory| h.with_entries(|e| e.len());
        assert_eq!(count(&h), 1);
        let other = ShellHistory::new(d.path());
        other.append(entry("two", 2)).unwrap();
        assert_eq!(count(&h), 2);
        h.clear().unwrap();
        assert_eq!(count(&other), 0);
    }

    #[test]
    fn filters_and_limit() {
        let (_d, h) = store();
        let mut e = entry("git status", 10);
        h.append(e.clone()).unwrap();
        e.command = "git log".into();
        e.started_ms = 20;
        e.cwd = Some("/other".into());
        e.session = "s_2".into();
        h.append(e).unwrap();
        h.append(entry("ls", 30)).unwrap();
        assert_eq!(h.query(Some("s_2"), None, None, None, None).len(), 1);
        assert_eq!(h.query(None, Some("/w"), None, None, None).len(), 2);
        assert_eq!(h.query(None, None, Some("git"), None, None).len(), 2);
        assert_eq!(h.query(None, None, None, None, Some(20)).len(), 1);
        assert_eq!(h.query(None, None, None, Some(1), None)[0].command, "ls");
        assert_eq!(h.query(None, None, None, Some(0), None).len(), 0);
    }

    #[test]
    fn limit_is_capped_at_500() {
        let (_d, h) = store();
        let mut blob = String::new();
        for i in 0..600 {
            blob.push_str(&serde_json::to_string(&entry(&format!("c{i}"), i)).unwrap());
            blob.push('\n');
        }
        h.ensure_dir().unwrap();
        std::fs::write(h.path(), blob).unwrap();
        assert_eq!(h.query(None, None, None, Some(10_000), None).len(), 500);
    }

    #[test]
    fn corrupt_lines_are_skipped() {
        let (_d, h) = store();
        h.append(entry("good1", 1)).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(h.path())
            .unwrap();
        f.write_all(b"not json\n{\"command\":1}\n\n").unwrap();
        h.append(entry("good2", 2)).unwrap();
        let got = h.query(None, None, None, None, None);
        assert_eq!(
            got.iter().map(|e| e.command.as_str()).collect::<Vec<_>>(),
            vec!["good2", "good1"]
        );
    }

    #[test]
    fn clear_removes_everything() {
        let (_d, h) = store();
        h.clear().unwrap();
        h.append(entry("a", 1)).unwrap();
        h.clear().unwrap();
        assert!(h.query(None, None, None, None, None).is_empty());
    }

    #[test]
    fn rotation_keeps_newest_ten_thousand() {
        let (_d, h) = store();
        let big = "x".repeat(4000);
        let mut blob = Vec::new();
        for i in 0..1400u64 {
            let e = entry(&format!("{big}{i}"), i);
            blob.extend(serde_json::to_vec(&e).unwrap());
            blob.push(b'\n');
        }
        h.ensure_dir().unwrap();
        std::fs::write(h.path(), &blob).unwrap();
        assert!(blob.len() as u64 > ROTATE_AT);
        h.append(entry("last", 9999)).unwrap();
        assert_eq!(h.read_all().len(), 1401);

        let mid = "y".repeat(520);
        let mut blob = Vec::new();
        for i in 0..10_500u64 {
            blob.extend(serde_json::to_vec(&entry(&format!("{mid}{i}"), i)).unwrap());
            blob.push(b'\n');
        }
        std::fs::write(h.path(), &blob).unwrap();
        h.append(entry("last", 99_999)).unwrap();
        let all = h.read_all();
        assert_eq!(all.len(), KEEP);
        assert_eq!(all.last().unwrap().command, "last");
        assert!(all[0].started_ms >= 501);
        let mode = std::fs::metadata(h.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn refuses_symlinked_history_file() {
        let (d, h) = store();
        h.ensure_dir().unwrap();
        let target = d.path().join("elsewhere");
        std::fs::write(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, h.path()).unwrap();
        assert!(h.append(entry("ls", 1)).is_err());
        assert_eq!(std::fs::read(&target).unwrap().len(), 0);
    }
}
