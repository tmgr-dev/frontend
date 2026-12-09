//! Local filesystem and Git worktree operations for the Project / Folder Picker (`folders.v1`).

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Command;

use tmgr_ipc::folders::{
    fits_relay_payload_budget, limits, odd_char, valid_branch_name, valid_dir_segment,
    valid_folder_path, worktree_slug, BrowseEntry, FolderBrowseResult, FolderCreateWorktreeResult,
    FolderMkdirResult, FolderPinResult, FolderProject, FolderProjectsResult, FolderRpcErrorCode,
    FolderWorktree, FolderWorktreesResult,
};
use toml_edit::{Array, DocumentMut};

use crate::worktree::GitEnv;

const PINS_FILE: &str = "folder-pins.toml";
const PINS_LOCK_FILE: &str = "folder-pins.toml.lock";
const MAX_SCAN_ENTRIES: usize = 3000;
const MAX_GIT_ENRICH: usize = 40;
const MAX_WT_REPOS: usize = 20;

#[derive(Debug, Clone)]
pub struct FolderError {
    pub code: FolderRpcErrorCode,
    pub message: String,
}

impl FolderError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self {
            code: FolderRpcErrorCode::Invalid,
            message: msg.into(),
        }
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self {
            code: FolderRpcErrorCode::NotFound,
            message: msg.into(),
        }
    }

    pub fn conflict(msg: impl Into<String>) -> Self {
        Self {
            code: FolderRpcErrorCode::Conflict,
            message: msg.into(),
        }
    }

    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self {
            code: FolderRpcErrorCode::Forbidden,
            message: msg.into(),
        }
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            code: FolderRpcErrorCode::Internal,
            message: msg.into(),
        }
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn default_pins_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("TMGR_CONFIG_DIR").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(dir).join(PINS_FILE));
    }
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(dir).join("tmgr").join(PINS_FILE));
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|h| h.join(".config").join("tmgr").join(PINS_FILE))
}

pub fn expand_home(raw: &str, home: &Path) -> Result<PathBuf, FolderError> {
    if !valid_folder_path(raw) {
        return Err(FolderError::invalid("invalid folder path"));
    }
    if raw == "~" {
        return Ok(home.to_path_buf());
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return Ok(home.join(rest));
    }
    Ok(PathBuf::from(raw))
}

fn normalize_display(p: &Path) -> String {
    let mut s = p.to_string_lossy().into_owned();
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s
}

fn parent_string(dir: &str) -> Option<String> {
    if dir == "/" {
        return None;
    }
    match dir.rfind('/') {
        Some(0) => Some("/".into()),
        Some(i) => Some(dir[..i].to_owned()),
        None => None,
    }
}

fn base_name(path: &str) -> String {
    if path == "/" {
        return "/".into();
    }
    path.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_owned()
}

fn canonical_scopes(scope_repos: Option<&[String]>) -> Option<Vec<PathBuf>> {
    let repos = scope_repos?;
    if repos.is_empty() {
        return None;
    }
    let out: Vec<PathBuf> = repos
        .iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .collect();
    Some(out)
}

fn within_scopes(path: &Path, scopes: &Option<Vec<PathBuf>>, allow_worktree_sibling: bool) -> bool {
    let Some(list) = scopes else {
        return true;
    };
    if list.is_empty() {
        return false;
    }
    for root in list {
        if path.starts_with(root) {
            return true;
        }
        if allow_worktree_sibling {
            if let (Some(parent), Some(name)) = (root.parent(), root.file_name()) {
                let wt_container = parent.join(format!("{}-worktrees", name.to_string_lossy()));
                if path.starts_with(&wt_container) {
                    return true;
                }
            }
        }
    }
    false
}

struct FlockGuard(File);

impl Drop for FlockGuard {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

fn lock_pins_file(pins_path: &Path) -> Result<FlockGuard, FolderError> {
    let dir = pins_path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)
        .map_err(|e| FolderError::internal(format!("failed to create config dir: {e}")))?;
    let lock_path = dir.join(PINS_LOCK_FILE);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| FolderError::internal(format!("failed to open pins lock: {e}")))?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
    if rc != 0 {
        return Err(FolderError::internal("failed to lock folder-pins.toml"));
    }
    Ok(FlockGuard(file))
}

fn clean_pins<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out = Vec::new();
    for p in paths {
        if valid_folder_path(p) && p.starts_with('/') && !out.iter().any(|o| o == p) {
            out.push(p.to_owned());
        }
        if out.len() >= limits::MAX_PINS {
            break;
        }
    }
    out
}

pub fn load_pins(path: &Path) -> Vec<String> {
    let Some(doc) = fs::read_to_string(path)
        .ok()
        .and_then(|s| s.parse::<DocumentMut>().ok())
    else {
        return Vec::new();
    };
    let Some(arr) = doc.get("pins").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    clean_pins(arr.iter().filter_map(|v| v.as_str()))
}

fn write_pins_atomic(path: &Path, pins: &[String]) -> Result<(), FolderError> {
    let mut arr = Array::new();
    for p in clean_pins(pins.iter().map(String::as_str)) {
        arr.push(p);
    }
    let mut doc = DocumentMut::new();
    doc["pins"] = toml_edit::value(arr);
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)
        .map_err(|e| FolderError::internal(format!("failed to create pins dir: {e}")))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)
        .map_err(|e| FolderError::internal(format!("failed to create temp pins file: {e}")))?;
    tmp.write_all(doc.to_string().as_bytes())
        .map_err(|e| FolderError::internal(format!("failed to write pins: {e}")))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| FolderError::internal(format!("failed to sync pins: {e}")))?;
    tmp.persist(path)
        .map_err(|e| FolderError::internal(format!("failed to persist pins: {}", e.error)))?;
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

pub fn pin_folder(
    pins_path: &Path,
    raw_path: &str,
    home: &Path,
    scope_repos: Option<&[String]>,
) -> Result<FolderPinResult, FolderError> {
    let expanded = expand_home(raw_path, home)?;
    let canon = fs::canonicalize(&expanded).unwrap_or(expanded);
    let scopes = canonical_scopes(scope_repos);
    if !within_scopes(&canon, &scopes, true) {
        return Err(FolderError::forbidden("path is outside link scope"));
    }
    let norm = normalize_display(&canon);
    let _guard = lock_pins_file(pins_path)?;
    let mut pins = load_pins(pins_path);
    if !pins.iter().any(|p| p == &norm) {
        pins.insert(0, norm);
        pins.truncate(limits::MAX_PINS);
        write_pins_atomic(pins_path, &pins)?;
    }
    Ok(FolderPinResult { pins })
}

pub fn unpin_folder(
    pins_path: &Path,
    raw_path: &str,
    home: &Path,
    scope_repos: Option<&[String]>,
) -> Result<FolderPinResult, FolderError> {
    let expanded = expand_home(raw_path, home)?;
    let canon = fs::canonicalize(&expanded).unwrap_or_else(|_| expanded.clone());
    let scopes = canonical_scopes(scope_repos);
    if !within_scopes(&canon, &scopes, true) {
        return Err(FolderError::forbidden("path is outside link scope"));
    }
    let norm_canon = normalize_display(&canon);
    let norm_raw = normalize_display(&expanded);
    let _guard = lock_pins_file(pins_path)?;
    let mut pins = load_pins(pins_path);
    let before = pins.len();
    pins.retain(|p| p != &norm_canon && p != &norm_raw);
    if pins.len() != before {
        write_pins_atomic(pins_path, &pins)?;
    }
    Ok(FolderPinResult { pins })
}

fn has_any_subdir(dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.take(64).flatten() {
        let name = entry.file_name();
        let Some(s) = name.to_str() else { continue };
        if s.starts_with('.') {
            continue;
        }
        match entry.file_type() {
            Ok(t) if t.is_dir() => return true,
            Ok(t) if t.is_symlink() && fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()) => {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn resolve_git_dir(dir: &Path) -> Option<PathBuf> {
    let dot_git = dir.join(".git");
    let meta = fs::symlink_metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return Some(dot_git);
    }
    if meta.is_file() {
        let content = fs::read_to_string(&dot_git).ok()?;
        let line = content.lines().next()?.trim();
        let rest = line.strip_prefix("gitdir:")?.trim();
        let p = PathBuf::from(rest);
        let resolved = if p.is_absolute() { p } else { dir.join(p) };
        if resolved.is_dir() {
            return Some(resolved);
        }
    }
    None
}

pub fn read_git_branch(dir: &Path) -> Option<String> {
    let git_dir = resolve_git_dir(dir)?;
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let trimmed = head.trim();
    if let Some(rest) = trimmed.strip_prefix("ref: refs/heads/") {
        if !rest.is_empty() && !rest.chars().any(odd_char) {
            return Some(rest.to_owned());
        }
    }
    if let Some(rest) = trimmed.strip_prefix("ref: ") {
        let short = rest.rsplit('/').next().unwrap_or(rest);
        if !short.is_empty() && !short.chars().any(odd_char) {
            return Some(short.to_owned());
        }
    }
    if trimmed.len() >= 7 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(trimmed[..7].to_owned());
    }
    None
}

fn git_cmd(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0");
    cmd
}

fn git_read(dir: &Path, strict: bool, args: &[&str]) -> Option<String> {
    if strict {
        return GitEnv::open_facts(dir).and_then(|g| g.run(args)).ok();
    }
    let out = git_cmd(dir).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn is_git_dirty(dir: &Path, strict: bool) -> bool {
    if resolve_git_dir(dir).is_none() {
        return false;
    }
    let mut args = vec!["status", "--porcelain", "--untracked-files=no"];
    if strict {
        args.push("--ignore-submodules=all");
    }
    git_read(dir, strict, &args).is_some_and(|out| !out.is_empty())
}

#[derive(Debug, Clone)]
pub struct RecentInput {
    pub path: String,
    pub last_ms: u64,
    pub live: u32,
}

pub fn list_projects(
    pins_path: &Path,
    recents: &[RecentInput],
    home: &Path,
    scope_repos: Option<&[String]>,
) -> FolderProjectsResult {
    let scopes = canonical_scopes(scope_repos);
    let raw_pins = load_pins(pins_path);
    let mut pins = Vec::new();
    let mut by_path: HashMap<String, (u64, u32)> = HashMap::new();

    for r in recents {
        let Ok(expanded) = expand_home(&r.path, home) else {
            continue;
        };
        let Ok(canon) = fs::canonicalize(&expanded) else {
            continue;
        };
        if !canon.is_dir() || !within_scopes(&canon, &scopes, true) {
            continue;
        }
        let norm = normalize_display(&canon);
        let entry = by_path.entry(norm).or_insert((0, 0));
        entry.0 = entry.0.max(r.last_ms);
        entry.1 = entry.1.saturating_add(r.live);
    }

    for p in raw_pins {
        let Ok(expanded) = expand_home(&p, home) else {
            continue;
        };
        let Ok(canon) = fs::canonicalize(&expanded) else {
            continue;
        };
        if !canon.is_dir() || !within_scopes(&canon, &scopes, true) {
            continue;
        }
        let norm = normalize_display(&canon);
        if !pins.contains(&norm) {
            pins.push(norm.clone());
        }
        by_path.entry(norm).or_insert((0, 0));
    }

    if let Some(scoped) = &scopes {
        for root in scoped {
            if root.is_dir() {
                let norm = normalize_display(root);
                by_path.entry(norm).or_insert((0, 0));
            }
        }
    }

    let home_norm = normalize_display(home);
    let mut paths: Vec<(String, bool, u64, u32)> = by_path
        .into_iter()
        .filter(|(p, _)| {
            let is_pinned = pins.contains(p);
            is_pinned || (p != "/" && p != &home_norm)
        })
        .map(|(p, (last_ms, live))| {
            let is_pinned = pins.contains(&p);
            (p, is_pinned, last_ms, live)
        })
        .collect();

    paths.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.3.cmp(&a.3))
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| a.0.cmp(&b.0))
    });

    let truncated = paths.len() > limits::MAX_PROJECTS;
    paths.truncate(limits::MAX_PROJECTS);

    let mut projects = Vec::with_capacity(paths.len());
    for (idx, (path, pinned, last_ms, live)) in paths.into_iter().enumerate() {
        let pb = PathBuf::from(&path);
        let (branch, dirty) = if idx < MAX_GIT_ENRICH {
            let br = read_git_branch(&pb);
            let d = br.is_some() && is_git_dirty(&pb, scopes.is_some());
            (br, d)
        } else {
            (None, false)
        };
        let has_children = has_any_subdir(&pb);
        projects.push(FolderProject {
            name: base_name(&path),
            path,
            pinned,
            live,
            last_ms,
            branch,
            dirty,
            has_children,
        });
    }

    FolderProjectsResult {
        home: home_norm,
        pins,
        projects,
        truncated,
    }
}

pub fn browse_folder(
    raw_dir: &str,
    live_counts: &HashMap<String, u32>,
    pins: &[String],
    home: &Path,
    scope_repos: Option<&[String]>,
) -> Result<FolderBrowseResult, FolderError> {
    let expanded = expand_home(raw_dir, home)?;
    let scopes = canonical_scopes(scope_repos);

    if !expanded.exists() {
        let norm = normalize_display(&expanded);
        if scopes.is_some() {
            let mut probe = expanded.as_path();
            let mut allowed = false;
            while let Some(p) = probe.parent() {
                if let Ok(c) = fs::canonicalize(p) {
                    allowed = within_scopes(&c, &scopes, true);
                    break;
                }
                probe = p;
            }
            if !allowed {
                return Err(FolderError::forbidden("path is outside link scope"));
            }
        }
        return Ok(FolderBrowseResult {
            parent: parent_string(&norm),
            dir: norm,
            exists: false,
            entries: Vec::new(),
            truncated: false,
        });
    }

    let canon = fs::canonicalize(&expanded)
        .map_err(|e| FolderError::not_found(format!("cannot access folder: {e}")))?;
    if !canon.is_dir() {
        return Err(FolderError::invalid("path is not a directory"));
    }
    if !within_scopes(&canon, &scopes, true) {
        return Err(FolderError::forbidden("path is outside link scope"));
    }

    let dir_str = normalize_display(&canon);
    let rd = fs::read_dir(&canon)
        .map_err(|e| FolderError::forbidden(format!("cannot read directory: {e}")))?;

    let mut names: Vec<(String, PathBuf)> = Vec::new();
    for entry in rd.take(MAX_SCAN_ENTRIES).flatten() {
        let raw_name = entry.file_name();
        let Some(name) = raw_name.to_str() else {
            continue;
        };
        if name.is_empty() || name.chars().any(odd_char) {
            continue;
        }
        let child_path = entry.path();
        let is_dir = match entry.file_type() {
            Ok(t) if t.is_dir() => true,
            Ok(t) if t.is_symlink() => fs::metadata(&child_path).is_ok_and(|m| m.is_dir()),
            _ => false,
        };
        if !is_dir {
            continue;
        }
        if scopes.is_some() {
            let Ok(child_canon) = fs::canonicalize(&child_path) else {
                continue;
            };
            if !within_scopes(&child_canon, &scopes, true) {
                continue;
            }
        }
        names.push((name.to_owned(), child_path));
    }

    names.sort_by_key(|a| a.0.to_lowercase());
    let truncated = names.len() > limits::MAX_BROWSE_ENTRIES;
    names.truncate(limits::MAX_BROWSE_ENTRIES);

    let pin_set: HashSet<&str> = pins.iter().map(String::as_str).collect();
    let mut entries = Vec::with_capacity(names.len());
    for (idx, (name, child_path)) in names.into_iter().enumerate() {
        let full = if dir_str == "/" {
            format!("/{name}")
        } else {
            format!("{dir_str}/{name}")
        };
        let (is_git, branch, dirty) = if idx < MAX_GIT_ENRICH {
            let br = read_git_branch(&child_path);
            let is_g = br.is_some() || resolve_git_dir(&child_path).is_some();
            let d = is_g && is_git_dirty(&child_path, scopes.is_some());
            (is_g, br, d)
        } else {
            (resolve_git_dir(&child_path).is_some(), None, false)
        };
        let has_children = has_any_subdir(&child_path);
        let live = live_counts.get(&full).copied().unwrap_or(0);
        let pinned = pin_set.contains(full.as_str());
        entries.push(BrowseEntry {
            name,
            path: full,
            has_children,
            is_git,
            branch,
            dirty,
            live,
            pinned,
        });
    }

    Ok(FolderBrowseResult {
        parent: parent_string(&dir_str),
        dir: dir_str,
        exists: true,
        entries,
        truncated,
    })
}

fn git_toplevel(repo: &Path, strict: bool) -> Result<PathBuf, FolderError> {
    let s = git_read(repo, strict, &["rev-parse", "--show-toplevel"])
        .ok_or_else(|| FolderError::invalid("not a git repository"))?;
    if s.is_empty() {
        return Err(FolderError::invalid("not a git repository"));
    }
    fs::canonicalize(&s)
        .map_err(|e| FolderError::internal(format!("cannot canonicalize repo: {e}")))
}

fn parse_worktrees_for_repo(
    toplevel: &Path,
    live_counts: &HashMap<String, u32>,
    pin_set: &HashSet<&str>,
    scopes: &Option<Vec<PathBuf>>,
) -> Vec<FolderWorktree> {
    let Some(text) = git_read(
        toplevel,
        scopes.is_some(),
        &["worktree", "list", "--porcelain"],
    ) else {
        return Vec::new();
    };
    let mut main_wt_str: Option<String> = None;

    let mut result = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut cur_branch: Option<String> = None;
    let mut cur_head: Option<String> = None;

    let mut flush = |cur_path: &mut Option<String>,
                     cur_branch: &mut Option<String>,
                     cur_head: &mut Option<String>| {
        let Some(raw_p) = cur_path.take() else {
            cur_branch.take();
            cur_head.take();
            return;
        };
        let br = cur_branch
            .take()
            .or_else(|| cur_head.take().map(|h| h.chars().take(7).collect()))
            .unwrap_or_else(|| "HEAD".into());
        let Ok(canon) = fs::canonicalize(&raw_p) else {
            return;
        };
        let norm = normalize_display(&canon);
        if main_wt_str.is_none() {
            main_wt_str = Some(norm);
            return;
        }
        let primary = main_wt_str.as_deref().unwrap_or("");
        if norm == primary || !canon.is_dir() || !within_scopes(&canon, scopes, true) {
            return;
        }
        let dirty = is_git_dirty(&canon, scopes.is_some());
        let live = live_counts.get(&norm).copied().unwrap_or(0);
        let pinned = pin_set.contains(norm.as_str());
        result.push(FolderWorktree {
            name: base_name(&norm),
            path: norm,
            parent: base_name(primary),
            parent_path: primary.to_owned(),
            branch: br,
            dirty,
            live,
            pinned,
        });
    };

    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut cur_path, &mut cur_branch, &mut cur_head);
        } else if let Some(p) = line.strip_prefix("worktree ") {
            cur_path = Some(p.trim().to_owned());
        } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
            cur_branch = Some(b.trim().to_owned());
        } else if let Some(h) = line.strip_prefix("HEAD ") {
            cur_head = Some(h.trim().to_owned());
        }
    }
    flush(&mut cur_path, &mut cur_branch, &mut cur_head);
    result
}

pub fn list_worktrees(
    repo: Option<&str>,
    known_repos: &[String],
    live_counts: &HashMap<String, u32>,
    pins: &[String],
    home: &Path,
    scope_repos: Option<&[String]>,
) -> Result<FolderWorktreesResult, FolderError> {
    let scopes = canonical_scopes(scope_repos);
    let pin_set: HashSet<&str> = pins.iter().map(String::as_str).collect();

    let mut toplevels: Vec<PathBuf> = Vec::new();
    let mut seen_tops: HashSet<PathBuf> = HashSet::new();

    if let Some(raw_repo) = repo {
        let expanded = expand_home(raw_repo, home)?;
        let top = git_toplevel(&expanded, scopes.is_some())?;
        if !within_scopes(&top, &scopes, true) {
            return Err(FolderError::forbidden("repo is outside link scope"));
        }
        toplevels.push(top);
    } else {
        for r in known_repos.iter().take(MAX_WT_REPOS * 2) {
            if toplevels.len() >= MAX_WT_REPOS {
                break;
            }
            let p = Path::new(r);
            if resolve_git_dir(p).is_none() {
                continue;
            }
            if let Ok(top) = git_toplevel(p, scopes.is_some()) {
                if within_scopes(&top, &scopes, true) && seen_tops.insert(top.clone()) {
                    toplevels.push(top);
                }
            }
        }
    }

    let mut worktrees = Vec::new();
    let mut seen_wt: HashSet<String> = HashSet::new();
    for top in toplevels {
        for wt in parse_worktrees_for_repo(&top, live_counts, &pin_set, &scopes) {
            if seen_wt.insert(wt.path.clone()) {
                worktrees.push(wt);
            }
        }
    }

    worktrees.sort_by(|a, b| b.live.cmp(&a.live).then_with(|| a.path.cmp(&b.path)));
    let truncated = worktrees.len() > limits::MAX_WORKTREES;
    worktrees.truncate(limits::MAX_WORKTREES);
    Ok(FolderWorktreesResult {
        worktrees,
        truncated,
    })
}

pub fn mkdir_folder(
    raw_parent: &str,
    name: &str,
    home: &Path,
    scope_repos: Option<&[String]>,
) -> Result<FolderMkdirResult, FolderError> {
    if !valid_dir_segment(name) {
        return Err(FolderError::invalid("invalid folder name"));
    }
    let expanded = expand_home(raw_parent, home)?;
    let canon_parent = fs::canonicalize(&expanded)
        .map_err(|e| FolderError::not_found(format!("parent folder does not exist: {e}")))?;
    if !canon_parent.is_dir() {
        return Err(FolderError::invalid("parent path is not a directory"));
    }
    let scopes = canonical_scopes(scope_repos);
    if !within_scopes(&canon_parent, &scopes, true) {
        return Err(FolderError::forbidden(
            "parent folder is outside link scope",
        ));
    }

    let target = canon_parent.join(name);
    let target_str = normalize_display(&target);
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.is_dir() && !meta.file_type().is_symlink() {
            return Ok(FolderMkdirResult {
                path: target_str,
                name: name.to_owned(),
                created: false,
            });
        }
        return Err(FolderError::conflict(
            "a file or symlink already exists at that path",
        ));
    }

    fs::create_dir(&target)
        .map_err(|e| FolderError::internal(format!("failed to create directory: {e}")))?;
    Ok(FolderMkdirResult {
        path: target_str,
        name: name.to_owned(),
        created: true,
    })
}

pub fn create_worktree(
    raw_repo: &str,
    branch: &str,
    live_counts: &HashMap<String, u32>,
    pins: &[String],
    home: &Path,
    scope_repos: Option<&[String]>,
) -> Result<FolderCreateWorktreeResult, FolderError> {
    if !valid_branch_name(branch) {
        return Err(FolderError::invalid("invalid git branch name"));
    }
    let slug = worktree_slug(branch)
        .ok_or_else(|| FolderError::invalid("cannot derive worktree directory name"))?;

    let expanded = expand_home(raw_repo, home)?;
    let scopes = canonical_scopes(scope_repos);
    let toplevel = git_toplevel(&expanded, scopes.is_some())?;
    if !within_scopes(&toplevel, &scopes, true) {
        return Err(FolderError::forbidden("repository is outside link scope"));
    }

    let check = git_cmd(&toplevel)
        .args(["check-ref-format", "--branch", branch])
        .output()
        .map_err(|e| FolderError::internal(format!("git check-ref-format failed: {e}")))?;
    if !check.status.success() {
        return Err(FolderError::invalid("invalid git branch name"));
    }

    let parent_dir = toplevel
        .parent()
        .ok_or_else(|| FolderError::invalid("repository has no parent directory"))?;
    let repo_name = toplevel
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| FolderError::invalid("invalid repository directory name"))?;

    let container = parent_dir.join(format!("{repo_name}-worktrees"));
    if let Ok(meta) = fs::symlink_metadata(&container) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(FolderError::conflict(
                "worktrees container path is not a directory",
            ));
        }
    } else {
        fs::create_dir(&container)
            .map_err(|e| FolderError::internal(format!("failed to create worktrees dir: {e}")))?;
    }
    let canon_container = fs::canonicalize(&container)
        .map_err(|e| FolderError::internal(format!("cannot canonicalize worktrees dir: {e}")))?;
    if canon_container != container || canon_container.starts_with(&toplevel) {
        return Err(FolderError::conflict(
            "worktrees container must be a direct sibling directory",
        ));
    }

    let target = canon_container.join(&slug);
    if target.starts_with(&toplevel) {
        return Err(FolderError::internal(
            "refusing to nest worktree inside repository",
        ));
    }

    let pin_set: HashSet<&str> = pins.iter().map(String::as_str).collect();
    if fs::symlink_metadata(&target).is_ok() {
        let existing = parse_worktrees_for_repo(&toplevel, live_counts, &pin_set, &scopes);
        let canon_target = fs::canonicalize(&target)
            .map(|p| normalize_display(&p))
            .unwrap_or_else(|_| normalize_display(&target));
        if let Some(wt) = existing
            .into_iter()
            .find(|w| w.path == canon_target && w.branch == branch)
        {
            return Ok(FolderCreateWorktreeResult { worktree: wt });
        }
        return Err(FolderError::conflict("worktree directory already exists"));
    }

    let ref_exists = git_cmd(&toplevel)
        .args([
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ])
        .status()
        .is_ok_and(|s| s.success());

    let mut cmd = git_cmd(&toplevel);
    if ref_exists {
        cmd.arg("worktree")
            .arg("add")
            .arg("--")
            .arg(&target)
            .arg(branch);
    } else {
        cmd.arg("worktree")
            .arg("add")
            .arg("-b")
            .arg(branch)
            .arg("--")
            .arg(&target);
    }
    let out = cmd
        .output()
        .map_err(|e| FolderError::internal(format!("git worktree add failed: {e}")))?;
    if !out.status.success() {
        let _ = fs::remove_dir(&target);
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(FolderError::conflict(if stderr.is_empty() {
            "git worktree add failed".into()
        } else {
            stderr
        }));
    }

    let canon_target = fs::canonicalize(&target).unwrap_or(target);
    if !canon_target.starts_with(&canon_container) || canon_target.starts_with(&toplevel) {
        let _ = fs::remove_dir_all(&canon_target);
        return Err(FolderError::forbidden(
            "created worktree escaped sibling container",
        ));
    }
    let norm = normalize_display(&canon_target);
    let toplevel_str = normalize_display(&toplevel);
    let worktree = FolderWorktree {
        name: base_name(&norm),
        path: norm.clone(),
        parent: base_name(&toplevel_str),
        parent_path: toplevel_str,
        branch: branch.to_owned(),
        dirty: false,
        live: live_counts.get(&norm).copied().unwrap_or(0),
        pinned: pin_set.contains(norm.as_str()),
    };
    Ok(FolderCreateWorktreeResult { worktree })
}

pub fn fit_projects_budget(mut res: FolderProjectsResult) -> FolderProjectsResult {
    while !res.projects.is_empty() {
        if let Ok(v) = serde_json::to_value(&res) {
            if fits_relay_payload_budget(&v) {
                break;
            }
        }
        res.projects.pop();
        res.truncated = true;
    }
    res
}

pub fn fit_browse_budget(mut res: FolderBrowseResult) -> FolderBrowseResult {
    while !res.entries.is_empty() {
        if let Ok(v) = serde_json::to_value(&res) {
            if fits_relay_payload_budget(&v) {
                break;
            }
        }
        res.entries.pop();
        res.truncated = true;
    }
    res
}

pub fn fit_worktrees_budget(mut res: FolderWorktreesResult) -> FolderWorktreesResult {
    while !res.worktrees.is_empty() {
        if let Ok(v) = serde_json::to_value(&res) {
            if fits_relay_payload_budget(&v) {
                break;
            }
        }
        res.worktrees.pop();
        res.truncated = true;
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_git_repo(dir: &Path) {
        let status = Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .status()
            .unwrap();
        assert!(status.success());
        Command::new("git")
            .args(["config", "user.email", "test@example.com"])
            .current_dir(dir)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(dir)
            .status()
            .unwrap();
        fs::write(dir.join("README.md"), "hello\n").unwrap();
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(dir)
            .status()
            .unwrap();
        let commit = Command::new("git")
            .args(["-c", "core.hooksPath=/dev/null", "commit", "-m", "init"])
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(commit.success());
    }

    fn marker_hook(tmp: &Path, name: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let marker = tmp.join(format!("{name}.ran"));
        let hook = tmp.join(format!("{name}.sh"));
        fs::write(
            &hook,
            format!("#!/bin/sh\ntouch '{}'\ncat\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        (hook, marker)
    }

    fn git_config(repo: &Path, key: &str, value: &str) {
        Command::new("git")
            .args(["config", key, value])
            .current_dir(repo)
            .status()
            .unwrap();
    }

    #[test]
    fn scoped_git_reads_never_run_programs_from_the_repo_config() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let repo = root.join("repo");
        fs::create_dir(&repo).unwrap();
        init_git_repo(&repo);
        let (hook, marker) = marker_hook(&root, "fsmonitor");
        git_config(&repo, "core.fsmonitor", &hook.to_string_lossy());
        fs::write(repo.join("README.md"), "changed\n").unwrap();
        let _ = is_git_dirty(&repo, false);
        assert!(marker.exists(), "plain git runs the fsmonitor hook");
        fs::remove_file(&marker).unwrap();
        let scoped = Some(vec![repo.clone()]);
        let _ = is_git_dirty(&repo, true);
        let _ = git_toplevel(&repo, true);
        let _ = parse_worktrees_for_repo(&repo, &HashMap::new(), &HashSet::new(), &scoped);
        assert!(!marker.exists());

        let other = root.join("filtered");
        fs::create_dir(&other).unwrap();
        init_git_repo(&other);
        let (clean, ran) = marker_hook(&root, "clean");
        fs::write(other.join(".gitattributes"), "README.md filter=x\n").unwrap();
        git_config(&other, "filter.x.clean", &clean.to_string_lossy());
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(other.join("README.md"), "hellO\n").unwrap();
        assert!(is_git_dirty(&other, true));
        assert!(!ran.exists());
        let _ = is_git_dirty(&other, false);
        assert!(ran.exists(), "plain git runs the clean filter");
    }

    #[test]
    fn pins_mkdir_browse_and_worktrees_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let pins = root.join("cfg").join(PINS_FILE);
        let repo = root.join("demo-repo");
        fs::create_dir(&repo).unwrap();
        init_git_repo(&repo);

        // pin & unpin
        let p_res = pin_folder(&pins, repo.to_str().unwrap(), &root, None).unwrap();
        assert_eq!(p_res.pins, vec![repo.to_str().unwrap().to_string()]);
        let p_res2 = pin_folder(&pins, repo.to_str().unwrap(), &root, None).unwrap();
        assert_eq!(p_res2.pins.len(), 1);

        // projects
        let proj = list_projects(&pins, &[], &root, None);
        assert_eq!(proj.projects.len(), 1);
        assert_eq!(proj.projects[0].branch.as_deref(), Some("main"));
        assert!(proj.projects[0].pinned);

        // mkdir valid + idempotent + reject traversal
        let mk = mkdir_folder(repo.to_str().unwrap(), "sub-a", &root, None).unwrap();
        assert!(mk.created);
        let mk2 = mkdir_folder(repo.to_str().unwrap(), "sub-a", &root, None).unwrap();
        assert!(!mk2.created);
        assert!(mkdir_folder(repo.to_str().unwrap(), "../escape", &root, None).is_err());
        assert!(mkdir_folder(repo.to_str().unwrap(), "a/b", &root, None).is_err());

        // browse
        let br = browse_folder(
            repo.to_str().unwrap(),
            &HashMap::new(),
            &p_res.pins,
            &root,
            None,
        )
        .unwrap();
        assert!(br.exists);
        assert!(br.entries.iter().any(|e| e.name == "sub-a"));

        // non-existent browse
        let missing = browse_folder(
            root.join("does-not-exist").to_str().unwrap(),
            &HashMap::new(),
            &[],
            &root,
            None,
        )
        .unwrap();
        assert!(!missing.exists);
        assert!(missing.entries.is_empty());

        // create sibling worktree (never nested!)
        let wt = create_worktree(
            repo.to_str().unwrap(),
            "feat/hello-world",
            &HashMap::new(),
            &[],
            &root,
            None,
        )
        .unwrap();
        let wt_path = PathBuf::from(&wt.worktree.path);
        assert!(!wt_path.starts_with(&repo));
        assert!(wt_path.starts_with(root.join("demo-repo-worktrees")));
        assert_eq!(wt.worktree.branch, "feat/hello-world");

        // idempotent re-create on same branch
        let wt2 = create_worktree(
            repo.to_str().unwrap(),
            "feat/hello-world",
            &HashMap::new(),
            &[],
            &root,
            None,
        )
        .unwrap();
        assert_eq!(wt2.worktree.path, wt.worktree.path);

        // list worktrees
        let wts = list_worktrees(
            Some(repo.to_str().unwrap()),
            &[],
            &HashMap::new(),
            &[],
            &root,
            None,
        )
        .unwrap();
        assert_eq!(wts.worktrees.len(), 1);
        assert_eq!(wts.worktrees[0].branch, "feat/hello-world");

        // unpin
        let u_res = unpin_folder(&pins, repo.to_str().unwrap(), &root, None).unwrap();
        assert!(u_res.pins.is_empty());
    }
}
