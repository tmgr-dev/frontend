use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tempfile::NamedTempFile;

use super::backend::{ManagerBackend, RoomInfo};

pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const DEFAULT_LIST_LIMIT: usize = 200;
pub const MAX_LIST_LIMIT: usize = 500;
const MAX_WALK_VISITED: usize = 25_000;

const IGNORED_DIRS: &[&str] = &[
  ".git",
  "node_modules",
  "target",
  "dist",
  ".serena",
  "vendor",
  ".next",
  ".nuxt",
  "__pycache__",
  ".venv",
  "build",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionFileEntry {
  pub rel_path: String,
  pub size_bytes: u64,
  pub modified_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionFileContent {
  pub path: String,
  pub rel_path: String,
  pub content: String,
  pub size_bytes: u64,
  pub modified_ms: u64,
  pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionFileWriteResult {
  pub path: String,
  pub rel_path: String,
  pub size_bytes: u64,
  pub modified_ms: u64,
}

fn modified_ms(meta: &fs::Metadata) -> u64 {
  meta
    .modified()
    .ok()
    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
    .map(|d| d.as_millis() as u64)
    .unwrap_or(0)
}

fn normalize_rel_path(rel: &Path) -> String {
  rel
    .components()
    .map(|c| c.as_os_str().to_string_lossy().into_owned())
    .collect::<Vec<_>>()
    .join("/")
}

fn canonicalize_cwd(cwd: &str) -> Result<PathBuf, String> {
  if cwd.trim().is_empty() || cwd.contains('\0') {
    return Err("invalid session working directory".to_owned());
  }
  let canonical = fs::canonicalize(Path::new(cwd))
    .map_err(|e| format!("session working directory unavailable: {e}"))?;
  if !canonical.is_dir() {
    return Err("session working directory is not a directory".to_owned());
  }
  Ok(canonical)
}

fn verify_allowed_cwd(rooms: &[RoomInfo], cwd: &str) -> Result<PathBuf, String> {
  let requested = canonicalize_cwd(cwd)?;
  let allowed = rooms
    .iter()
    .filter(|r| r.local)
    .filter_map(|r| r.cwd.as_deref())
    .filter_map(|room_cwd| fs::canonicalize(Path::new(room_cwd)).ok())
    .any(|room_canonical| room_canonical == requested);
  if !allowed {
    return Err("working directory does not match any active local session".to_owned());
  }
  Ok(requested)
}

fn verify_backend_cwd(backend: &dyn ManagerBackend, cwd: &str) -> Result<PathBuf, String> {
  let rooms = backend.rooms()?;
  verify_allowed_cwd(&rooms, cwd)
}

fn open_readonly_no_follow(path: &Path) -> Result<File, String> {
  let mut opts = OpenOptions::new();
  opts.read(true);
  #[cfg(unix)]
  {
    use std::os::unix::fs::OpenOptionsExt;
    opts.custom_flags(libc::O_NOFOLLOW);
  }
  opts
    .open(path)
    .map_err(|e| format!("failed to open file: {e}"))
}

fn read_utf8_from_handle(file: &mut File, meta: &fs::Metadata) -> Result<String, String> {
  if !meta.is_file() {
    return Err("target path is not a regular file".to_owned());
  }
  if meta.len() > MAX_FILE_BYTES {
    return Err(format!(
      "file is too large to open (limit {} MB)",
      MAX_FILE_BYTES / (1024 * 1024)
    ));
  }
  let mut buf = Vec::with_capacity(meta.len().min(MAX_FILE_BYTES) as usize);
  file
    .take(MAX_FILE_BYTES + 1)
    .read_to_end(&mut buf)
    .map_err(|e| format!("failed to read file: {e}"))?;
  if (buf.len() as u64) > MAX_FILE_BYTES {
    return Err(format!(
      "file is too large to open (limit {} MB)",
      MAX_FILE_BYTES / (1024 * 1024)
    ));
  }
  if buf.contains(&0) {
    return Err("binary files cannot be edited here".to_owned());
  }
  String::from_utf8(buf)
    .map_err(|_| "binary or non-UTF-8 files cannot be edited here".to_owned())
}

struct ConfinedFile {
  canonical_cwd: PathBuf,
  canonical_target: PathBuf,
  rel_path: String,
}

fn resolve_confined_file(cwd: &str, path: &str) -> Result<ConfinedFile, String> {
  if path.trim().is_empty() || path.contains('\0') {
    return Err("invalid file path".to_owned());
  }
  let canonical_cwd = canonicalize_cwd(cwd)?;
  let raw = Path::new(path);
  let candidate = if raw.is_absolute() {
    raw.to_path_buf()
  } else {
    canonical_cwd.join(raw)
  };
  let canonical_target =
    fs::canonicalize(&candidate).map_err(|e| format!("file not found or inaccessible: {e}"))?;
  if !canonical_target.starts_with(&canonical_cwd) {
    return Err("path escapes session working directory".to_owned());
  }
  if canonical_target == canonical_cwd {
    return Err("target path is a directory, not a file".to_owned());
  }
  let rel_path = normalize_rel_path(
    canonical_target
      .strip_prefix(&canonical_cwd)
      .map_err(|_| "path escapes session working directory".to_owned())?,
  );
  Ok(ConfinedFile {
    canonical_cwd,
    canonical_target,
    rel_path,
  })
}

fn is_ignored_dir(name: &str) -> bool {
  IGNORED_DIRS.contains(&name)
}

fn matches_query(rel_lower: &str, tokens: &[String]) -> bool {
  tokens.iter().all(|t| rel_lower.contains(t.as_str()))
}

fn list_files_sync(
  cwd: &str,
  query: Option<&str>,
  limit: Option<usize>,
) -> Result<Vec<SessionFileEntry>, String> {
  let canonical_cwd = canonicalize_cwd(cwd)?;
  let capped_limit = limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT);
  let tokens: Vec<String> = query
    .unwrap_or("")
    .split_whitespace()
    .map(|s| s.to_ascii_lowercase())
    .filter(|s| !s.is_empty())
    .collect();
  let has_query = !tokens.is_empty();

  let mut queue: VecDeque<PathBuf> = VecDeque::new();
  queue.push_back(canonical_cwd.clone());
  let mut visited: usize = 0;
  let mut matches: Vec<SessionFileEntry> = Vec::new();
  let collect_cap = if has_query {
    capped_limit.saturating_mul(4).min(2_000)
  } else {
    capped_limit
  };

  while let Some(dir) = queue.pop_front() {
    let entries = match fs::read_dir(&dir) {
      Ok(e) => e,
      Err(_) => continue,
    };
    let mut children: Vec<fs::DirEntry> = entries.filter_map(Result::ok).collect();
    children.sort_by_key(|e| e.file_name());

    for entry in children {
      visited += 1;
      if visited > MAX_WALK_VISITED {
        break;
      }
      let ft = match entry.file_type() {
        Ok(ft) => ft,
        Err(_) => continue,
      };
      if ft.is_symlink() {
        continue;
      }
      let path = entry.path();
      if ft.is_dir() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if is_ignored_dir(&name_str) {
          continue;
        }
        queue.push_back(path);
        continue;
      }
      if !ft.is_file() {
        continue;
      }
      let Ok(rel) = path.strip_prefix(&canonical_cwd) else {
        continue;
      };
      let rel_path = normalize_rel_path(rel);
      if has_query && !matches_query(&rel_path.to_ascii_lowercase(), &tokens) {
        continue;
      }
      let Ok(meta) = entry.metadata() else {
        continue;
      };
      matches.push(SessionFileEntry {
        rel_path,
        size_bytes: meta.len(),
        modified_ms: modified_ms(&meta),
      });
      if matches.len() >= collect_cap {
        break;
      }
    }
    if visited > MAX_WALK_VISITED || matches.len() >= collect_cap {
      break;
    }
  }

  if has_query {
    let first_tok = tokens[0].as_str();
    matches.sort_by(|a, b| {
      let a_name = a.rel_path.rsplit('/').next().unwrap_or(&a.rel_path).to_ascii_lowercase();
      let b_name = b.rel_path.rsplit('/').next().unwrap_or(&b.rel_path).to_ascii_lowercase();
      let a_prefix = a_name.starts_with(first_tok);
      let b_prefix = b_name.starts_with(first_tok);
      let a_name_hit = a_name.contains(first_tok);
      let b_name_hit = b_name.contains(first_tok);
      b_prefix
        .cmp(&a_prefix)
        .then_with(|| b_name_hit.cmp(&a_name_hit))
        .then_with(|| a.rel_path.len().cmp(&b.rel_path.len()))
        .then_with(|| a.rel_path.cmp(&b.rel_path))
    });
  } else {
    matches.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
  }
  matches.truncate(capped_limit);
  Ok(matches)
}

fn read_file_sync(cwd: &str, path: &str) -> Result<SessionFileContent, String> {
  let confined = resolve_confined_file(cwd, path)?;
  let mut file = open_readonly_no_follow(&confined.canonical_target)?;
  let meta = file
    .metadata()
    .map_err(|e| format!("failed to inspect file: {e}"))?;
  let content = read_utf8_from_handle(&mut file, &meta)?;

  Ok(SessionFileContent {
    path: confined.canonical_target.to_string_lossy().into_owned(),
    rel_path: confined.rel_path,
    size_bytes: content.len() as u64,
    content,
    modified_ms: modified_ms(&meta),
    read_only: meta.permissions().readonly(),
  })
}

fn write_file_sync(
  cwd: &str,
  path: &str,
  content: &str,
  expected_modified_ms: Option<u64>,
  force: bool,
) -> Result<SessionFileWriteResult, String> {
  if (content.len() as u64) > MAX_FILE_BYTES {
    return Err(format!(
      "file content exceeds maximum size ({} MB)",
      MAX_FILE_BYTES / (1024 * 1024)
    ));
  }
  if content.as_bytes().contains(&0) {
    return Err("binary content cannot be written here".to_owned());
  }
  if !force && expected_modified_ms.is_none() {
    return Err("expected_modified_ms is required unless force is true".to_owned());
  }

  let confined = resolve_confined_file(cwd, path)?;
  let mut existing = open_readonly_no_follow(&confined.canonical_target)?;
  let existing_meta = existing
    .metadata()
    .map_err(|e| format!("failed to inspect file: {e}"))?;
  let _ = read_utf8_from_handle(&mut existing, &existing_meta)?;
  if existing_meta.permissions().readonly() {
    return Err("file is read-only".to_owned());
  }
  drop(existing);

  let current_ms = modified_ms(&existing_meta);
  if !force {
    if let Some(expected) = expected_modified_ms {
      if current_ms != expected {
        return Err(format!(
          "conflict: file changed on disk (expected {expected}, current {current_ms})"
        ));
      }
    }
  }

  let parent = confined
    .canonical_target
    .parent()
    .ok_or_else(|| "file has no parent directory".to_owned())?;
  let canonical_parent = fs::canonicalize(parent)
    .map_err(|e| format!("failed to resolve parent directory: {e}"))?;
  if !canonical_parent.starts_with(&confined.canonical_cwd) {
    return Err("path escapes session working directory".to_owned());
  }

  let orig_perms = existing_meta.permissions();
  let mut tmp = NamedTempFile::new_in(&canonical_parent)
    .map_err(|e| format!("failed to stage file write: {e}"))?;
  tmp
    .write_all(content.as_bytes())
    .and_then(|_| tmp.flush())
    .map_err(|e| format!("failed to write staged file: {e}"))?;
  let _ = tmp.as_file().sync_all();
  fs::set_permissions(tmp.path(), orig_perms)
    .map_err(|e| format!("failed to preserve file permissions: {e}"))?;

  let pre_persist_meta = fs::symlink_metadata(&confined.canonical_target)
    .map_err(|e| format!("failed to inspect target before replace: {e}"))?;
  if pre_persist_meta.file_type().is_symlink() || !pre_persist_meta.is_file() {
    return Err("refusing to replace non-regular file or symlink".to_owned());
  }
  if !force {
    if let Some(expected) = expected_modified_ms {
      let latest_ms = modified_ms(&pre_persist_meta);
      if latest_ms != expected {
        return Err(format!(
          "conflict: file changed on disk (expected {expected}, current {latest_ms})"
        ));
      }
    }
  }

  tmp
    .persist(&confined.canonical_target)
    .map_err(|e| format!("failed to replace file: {}", e.error))?;

  let updated_meta = fs::metadata(&confined.canonical_target)
    .map_err(|e| format!("failed to stat saved file: {e}"))?;

  Ok(SessionFileWriteResult {
    path: confined.canonical_target.to_string_lossy().into_owned(),
    rel_path: confined.rel_path,
    size_bytes: updated_meta.len(),
    modified_ms: modified_ms(&updated_meta),
  })
}

#[tauri::command]
pub async fn manager_session_list_files<R: Runtime>(
  app: AppHandle<R>,
  cwd: String,
  query: Option<String>,
  limit: Option<usize>,
) -> Result<Vec<SessionFileEntry>, String> {
  let backend = super::backend_of(&app)?;
  tokio::task::spawn_blocking(move || {
    verify_backend_cwd(backend.as_ref(), &cwd)?;
    list_files_sync(&cwd, query.as_deref(), limit)
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn manager_session_read_file<R: Runtime>(
  app: AppHandle<R>,
  cwd: String,
  path: String,
) -> Result<SessionFileContent, String> {
  let backend = super::backend_of(&app)?;
  tokio::task::spawn_blocking(move || {
    verify_backend_cwd(backend.as_ref(), &cwd)?;
    read_file_sync(&cwd, &path)
  })
  .await
  .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn manager_session_write_file<R: Runtime>(
  app: AppHandle<R>,
  cwd: String,
  path: String,
  content: String,
  expected_modified_ms: Option<u64>,
  force: Option<bool>,
) -> Result<SessionFileWriteResult, String> {
  let backend = super::backend_of(&app)?;
  tokio::task::spawn_blocking(move || {
    verify_backend_cwd(backend.as_ref(), &cwd)?;
    write_file_sync(&cwd, &path, &content, expected_modified_ms, force.unwrap_or(false))
  })
  .await
  .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::manager::backend::{RoomKind, RoomRef};
  use tempfile::TempDir;

  fn dummy_room(local: bool, cwd: Option<String>) -> RoomInfo {
    RoomInfo {
      room: RoomRef {
        kind: RoomKind::Session,
        machine: "m1".into(),
        session: Some("s1".into()),
      },
      title: "s1".into(),
      agent: None,
      state: None,
      context_pct: None,
      context_tokens: None,
      model: None,
      effort: None,
      effort_options: None,
      last: None,
      local,
      unrestricted: false,
      mention: None,
      terminal_draft: None,
      questions: Vec::new(),
      artifact_count: None,
      active_dialog: None,
      capture_blocked: None,
      limit_hit: None,
      switch_bypass: false,
      no_sandbox: false,
      bypass: false,
      manager_running: None,
      handoff_from: None,
      switch_available: false,
      can_stop: false,
      can_dismiss_questions: false,
      can_resolve_dialog: false,
      can_rename: false,
      can_interrupt: false,
      can_resume: false,
      can_restart: false,
      can_fork: false,
      can_close: false,
      can_pty: false,
      cwd,
    }
  }

  #[test]
  fn verifies_cwd_against_active_local_rooms_only() {
    let allowed = TempDir::new().unwrap();
    let other = TempDir::new().unwrap();
    let remote = TempDir::new().unwrap();
    let rooms = vec![
      dummy_room(true, Some(allowed.path().to_string_lossy().into_owned())),
      dummy_room(false, Some(remote.path().to_string_lossy().into_owned())),
    ];

    assert!(verify_allowed_cwd(&rooms, &allowed.path().to_string_lossy()).is_ok());
    assert!(verify_allowed_cwd(&rooms, &other.path().to_string_lossy()).is_err());
    assert!(verify_allowed_cwd(&rooms, &remote.path().to_string_lossy()).is_err());
  }

  #[test]
  fn rejects_path_traversal_outside_cwd() {
    let outer = TempDir::new().unwrap();
    let workspace = outer.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let secret = outer.path().join("secret.txt");
    fs::write(&secret, "top-secret").unwrap();

    let cwd = workspace.to_string_lossy().into_owned();
    let err_rel = read_file_sync(&cwd, "../secret.txt").unwrap_err();
    assert!(err_rel.contains("escapes"), "unexpected err: {err_rel}");

    let err_abs = read_file_sync(&cwd, &secret.to_string_lossy()).unwrap_err();
    assert!(err_abs.contains("escapes"), "unexpected err: {err_abs}");

    let err_write = write_file_sync(&cwd, "../secret.txt", "pwned", None, true).unwrap_err();
    assert!(err_write.contains("escapes"), "unexpected err: {err_write}");
    assert_eq!(fs::read_to_string(&secret).unwrap(), "top-secret");
  }

  #[cfg(unix)]
  #[test]
  fn rejects_symlink_escape_for_read_write_and_list() {
    use std::os::unix::fs::symlink;

    let outer = TempDir::new().unwrap();
    let workspace = outer.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let outside = outer.path().join("outside.txt");
    fs::write(&outside, "outside-secret").unwrap();
    let link = workspace.join("escape.txt");
    symlink(&outside, &link).unwrap();

    let cwd = workspace.to_string_lossy().into_owned();
    let err_read = read_file_sync(&cwd, "escape.txt").unwrap_err();
    assert!(err_read.contains("escapes"), "unexpected err: {err_read}");

    let err_write = write_file_sync(&cwd, "escape.txt", "overwrite", None, true).unwrap_err();
    assert!(err_write.contains("escapes"), "unexpected err: {err_write}");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside-secret");

    let listed = list_files_sync(&cwd, None, None).unwrap();
    assert!(listed.iter().all(|e| e.rel_path != "escape.txt"));
  }

  #[test]
  fn read_and_write_round_trip_with_relative_and_absolute_paths() {
    let dir = TempDir::new().unwrap();
    let sub = dir.path().join("src");
    fs::create_dir_all(&sub).unwrap();
    let file_path = sub.join("hello.rs");
    fs::write(&file_path, "fn main() {}\n").unwrap();

    let cwd = dir.path().to_string_lossy().into_owned();
    let read1 = read_file_sync(&cwd, "src/hello.rs").unwrap();
    assert_eq!(read1.rel_path, "src/hello.rs");
    assert_eq!(read1.content, "fn main() {}\n");
    assert!(!read1.read_only);

    let written = write_file_sync(
      &cwd,
      &file_path.to_string_lossy(),
      "fn main() { println!(\"hi\"); }\n",
      Some(read1.modified_ms),
      false,
    )
    .unwrap();
    assert_eq!(written.rel_path, "src/hello.rs");

    let read2 = read_file_sync(&cwd, "src/hello.rs").unwrap();
    assert_eq!(read2.content, "fn main() { println!(\"hi\"); }\n");
    assert_eq!(read2.modified_ms, written.modified_ms);
  }

  #[test]
  fn detects_mtime_conflict_requires_expected_and_allows_force_override() {
    let dir = TempDir::new().unwrap();
    let file_path = dir.path().join("notes.md");
    fs::write(&file_path, "v1").unwrap();
    let cwd = dir.path().to_string_lossy().into_owned();
    let initial = read_file_sync(&cwd, "notes.md").unwrap();

    let missing_expected = write_file_sync(&cwd, "notes.md", "v2", None, false).unwrap_err();
    assert!(missing_expected.contains("expected_modified_ms"));

    let stale_ms = initial.modified_ms.saturating_sub(5_000);
    let err = write_file_sync(&cwd, "notes.md", "v2", Some(stale_ms), false).unwrap_err();
    assert!(err.starts_with("conflict:"), "unexpected err: {err}");
    assert_eq!(fs::read_to_string(&file_path).unwrap(), "v1");

    let forced = write_file_sync(&cwd, "notes.md", "v2", Some(stale_ms), true).unwrap();
    assert_eq!(forced.size_bytes, 2);
    assert_eq!(fs::read_to_string(&file_path).unwrap(), "v2");
  }

  #[test]
  fn rejects_binary_and_non_utf8_files_for_read_and_write() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("bin.dat"), b"hello\0world").unwrap();
    fs::write(dir.path().join("bad_utf8.txt"), [0xff, 0xfe, 0xfd]).unwrap();
    fs::write(dir.path().join("ok.txt"), "hello").unwrap();
    let cwd = dir.path().to_string_lossy().into_owned();

    let err_nul = read_file_sync(&cwd, "bin.dat").unwrap_err();
    assert!(err_nul.contains("binary"), "unexpected err: {err_nul}");

    let err_utf8 = read_file_sync(&cwd, "bad_utf8.txt").unwrap_err();
    assert!(err_utf8.contains("UTF-8"), "unexpected err: {err_utf8}");

    let err_write_bin_target = write_file_sync(&cwd, "bin.dat", "text", None, true).unwrap_err();
    assert!(err_write_bin_target.contains("binary"));

    let err_write_nul_body =
      write_file_sync(&cwd, "ok.txt", "bad\0body", None, true).unwrap_err();
    assert!(err_write_nul_body.contains("binary"));
  }

  #[test]
  fn lists_files_ignoring_heavy_dirs_and_respecting_query_and_limit() {
    let dir = TempDir::new().unwrap();
    for ignored in [".git", "node_modules", "target", "dist", ".serena", "vendor"] {
      let d = dir.path().join(ignored);
      fs::create_dir_all(&d).unwrap();
      fs::write(d.join("hidden.txt"), "skip").unwrap();
    }
    fs::create_dir_all(dir.path().join("src/components")).unwrap();
    fs::write(dir.path().join("README.md"), "readme").unwrap();
    fs::write(dir.path().join("src/main.ts"), "main").unwrap();
    fs::write(dir.path().join("src/components/Drawer.vue"), "drawer").unwrap();

    let cwd = dir.path().to_string_lossy().into_owned();
    let all = list_files_sync(&cwd, None, None).unwrap();
    let paths: Vec<&str> = all.iter().map(|e| e.rel_path.as_str()).collect();
    assert_eq!(
      paths,
      vec!["README.md", "src/components/Drawer.vue", "src/main.ts"]
    );

    let filtered = list_files_sync(&cwd, Some("drawer"), None).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].rel_path, "src/components/Drawer.vue");

    let capped = list_files_sync(&cwd, None, Some(2)).unwrap();
    assert_eq!(capped.len(), 2);
  }
}
