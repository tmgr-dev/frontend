use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const ALARMS_FILE: &str = "alarms_history.json";
const MAX_ALARMS_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ALARMS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmHistoryEntry {
  pub id: String,
  pub title: String,
  pub description: String,
  pub created_at_ms: i64,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub session_id: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub session_title: Option<String>,
  pub status: String,
}

pub fn normalize_status(raw: &str) -> &'static str {
  match raw.trim().to_ascii_lowercase().as_str() {
    "accepted" | "acknowledged" | "ack" => "accepted",
    "declined" | "rejected" | "cancelled" | "canceled" => "declined",
    "missed" | "no_answer" | "timeout" | "timed_out" | "expired" | "failed" => "missed",
    _ => "active",
  }
}

fn state_dir() -> Option<PathBuf> {
  state_dir_from(
    std::env::var_os("XDG_STATE_HOME"),
    std::env::var_os("HOME"),
    std::env::var_os("LOCALAPPDATA"),
    std::env::var_os("USERPROFILE"),
  )
}

fn state_dir_from(
  xdg: Option<std::ffi::OsString>,
  home: Option<std::ffi::OsString>,
  local_app_data: Option<std::ffi::OsString>,
  user_profile: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
  if let Some(x) = xdg.map(PathBuf::from).filter(|p| p.is_absolute()) {
    return Some(x.join("tmgr"));
  }
  if let Some(h) = home.map(PathBuf::from).filter(|p| p.is_absolute()) {
    return Some(h.join(".local").join("state").join("tmgr"));
  }
  if let Some(la) = local_app_data.map(PathBuf::from).filter(|p| p.is_absolute()) {
    return Some(la.join("tmgr"));
  }
  let up = user_profile.map(PathBuf::from).filter(|p| p.is_absolute())?;
  Some(up.join(".local").join("state").join("tmgr"))
}

pub fn alarms_history_path() -> Option<PathBuf> {
  state_dir().map(|d| d.join(ALARMS_FILE))
}

fn sort_newest_first(items: &mut [AlarmHistoryEntry]) {
  items.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms).then_with(|| b.id.cmp(&a.id)));
}

fn normalize_entry(mut entry: AlarmHistoryEntry) -> Option<AlarmHistoryEntry> {
  entry.id = entry.id.trim().to_owned();
  if entry.id.is_empty() {
    return None;
  }
  entry.status = normalize_status(&entry.status).to_owned();
  entry.session_id = entry.session_id.and_then(|s| {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
  });
  entry.session_title = entry.session_title.and_then(|s| {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
  });
  Some(entry)
}

pub fn load_from(path: &Path) -> Result<Vec<AlarmHistoryEntry>, String> {
  let file = match fs::File::open(path) {
    Ok(f) => f,
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
    Err(e) => return Err(format!("could not open alarms history: {e}")),
  };
  let mut buf = Vec::new();
  file
    .take(MAX_ALARMS_FILE_BYTES + 1)
    .read_to_end(&mut buf)
    .map_err(|e| format!("could not read alarms history: {e}"))?;
  if buf.len() as u64 > MAX_ALARMS_FILE_BYTES {
    return Err("alarms history file exceeds maximum supported size".to_owned());
  }
  if buf.iter().all(u8::is_ascii_whitespace) {
    return Ok(Vec::new());
  }
  let raw: Vec<AlarmHistoryEntry> =
    serde_json::from_slice(&buf).map_err(|_| "alarms history file is corrupted".to_owned())?;
  let mut items: Vec<AlarmHistoryEntry> = raw.into_iter().filter_map(normalize_entry).collect();
  sort_newest_first(&mut items);
  items.truncate(MAX_ALARMS);
  Ok(items)
}

fn ensure_private_dir(dir: &Path) -> Result<(), String> {
  fs::create_dir_all(dir).map_err(|e| format!("could not create alarms directory: {e}"))?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
  }
  Ok(())
}

pub fn save_to(path: &Path, items: &[AlarmHistoryEntry]) -> Result<(), String> {
  let dir = path
    .parent()
    .ok_or_else(|| "alarms history path has no parent directory".to_owned())?;
  ensure_private_dir(dir)?;
  let mut normalized: Vec<AlarmHistoryEntry> = items.iter().cloned().filter_map(normalize_entry).collect();
  sort_newest_first(&mut normalized);
  normalized.truncate(MAX_ALARMS);
  let bytes = serde_json::to_vec(&normalized)
    .map_err(|_| "could not serialize alarms history".to_owned())?;

  let mut tmp = NamedTempFile::new_in(dir)
    .map_err(|e| format!("could not create temp alarms file: {e}"))?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    let _ = tmp.as_file().set_permissions(fs::Permissions::from_mode(0o600));
  }
  tmp
    .write_all(&bytes)
    .map_err(|e| format!("could not write alarms history: {e}"))?;
  tmp
    .as_file()
    .sync_all()
    .map_err(|e| format!("could not sync alarms history: {e}"))?;
  tmp
    .persist(path)
    .map_err(|e| format!("could not persist alarms history: {}", e.error))?;
  Ok(())
}

pub fn delete_from(path: &Path, id: &str) -> Result<bool, String> {
  let target = id.trim();
  if target.is_empty() {
    return Ok(false);
  }
  let mut items = load_from(path)?;
  let before = items.len();
  items.retain(|item| item.id != target);
  if items.len() == before {
    return Ok(false);
  }
  save_to(path, &items)?;
  Ok(true)
}

pub fn clear_from(path: &Path) -> Result<usize, String> {
  let items = load_from(path)?;
  let count = items.len();
  if count == 0 && !path.exists() {
    return Ok(0);
  }
  save_to(path, &[])?;
  Ok(count)
}

#[tauri::command]
pub fn manager_alarms_list() -> Result<Vec<AlarmHistoryEntry>, String> {
  let Some(path) = alarms_history_path() else {
    return Ok(Vec::new());
  };
  load_from(&path)
}

#[tauri::command]
pub fn manager_alarms_delete(id: String) -> Result<bool, String> {
  let Some(path) = alarms_history_path() else {
    return Ok(false);
  };
  delete_from(&path, &id)
}

#[tauri::command]
pub fn manager_alarms_clear() -> Result<usize, String> {
  let Some(path) = alarms_history_path() else {
    return Ok(0);
  };
  clear_from(&path)
}

#[cfg(test)]
mod tests {
  use super::*;
  use tempfile::TempDir;

  fn entry(id: &str, created_at_ms: i64, status: &str) -> AlarmHistoryEntry {
    AlarmHistoryEntry {
      id: id.to_owned(),
      title: format!("Title {id}"),
      description: format!("Full untruncated description for {id}"),
      created_at_ms,
      session_id: Some("s_abc123".to_owned()),
      session_title: Some("claude · TM-11765".to_owned()),
      status: status.to_owned(),
    }
  }

  #[test]
  fn load_missing_returns_empty() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(ALARMS_FILE);
    assert_eq!(load_from(&path).unwrap(), Vec::<AlarmHistoryEntry>::new());
  }

  #[test]
  fn save_and_load_sorts_newest_first_and_normalizes_status() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(ALARMS_FILE);
    save_to(
      &path,
      &[
        entry("1", 1000, "acknowledged"),
        entry("3", 3000, "no_answer"),
        entry("2", 2000, "calling"),
        entry("4", 1500, "cancelled"),
      ],
    )
    .unwrap();

    let loaded = load_from(&path).unwrap();
    assert_eq!(
      loaded
        .iter()
        .map(|e| (e.id.as_str(), e.status.as_str()))
        .collect::<Vec<_>>(),
      vec![
        ("3", "missed"),
        ("2", "active"),
        ("4", "declined"),
        ("1", "accepted"),
      ]
    );
  }

  #[test]
  fn delete_removes_single_entry_persistently() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(ALARMS_FILE);
    save_to(&path, &[entry("a", 1000, "active"), entry("b", 2000, "accepted")]).unwrap();

    assert!(delete_from(&path, "a").unwrap());
    assert!(!delete_from(&path, "missing").unwrap());

    let loaded = load_from(&path).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, "b");
  }

  #[test]
  fn clear_removes_all_entries_persistently() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join(ALARMS_FILE);
    save_to(&path, &[entry("a", 1000, "active"), entry("b", 2000, "missed")]).unwrap();

    assert_eq!(clear_from(&path).unwrap(), 2);
    assert!(load_from(&path).unwrap().is_empty());
    assert_eq!(clear_from(&path).unwrap(), 0);
  }

  #[test]
  fn state_dir_supports_unix_and_windows_fallbacks() {
    assert_eq!(
      state_dir_from(Some("/xdg".into()), Some("/home".into()), None, None),
      Some(PathBuf::from("/xdg").join("tmgr"))
    );
    assert_eq!(
      state_dir_from(None, Some("/home".into()), None, None),
      Some(PathBuf::from("/home").join(".local").join("state").join("tmgr"))
    );
    assert_eq!(
      state_dir_from(None, None, Some("/localappdata".into()), None),
      Some(PathBuf::from("/localappdata").join("tmgr"))
    );
    assert_eq!(
      state_dir_from(None, None, None, Some("/userprofile".into())),
      Some(PathBuf::from("/userprofile").join(".local").join("state").join("tmgr"))
    );
  }
}
