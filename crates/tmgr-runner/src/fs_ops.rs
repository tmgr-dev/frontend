use std::collections::VecDeque;
use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};
use tmgr_ipc::fs_rpc::{
    limits::{
        DEFAULT_LIST_LIMIT, MAX_FILE_BYTES, MAX_LIST_LIMIT, MAX_PATH_CHARS, MAX_QUERY_CHARS,
        MAX_WALK_VISITED,
    },
    FsListResult, FsRpcErrorCode, SessionFileContent, SessionFileEntry, SessionFileWriteResult,
};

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

static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsError {
    pub code: FsRpcErrorCode,
    pub message: String,
}

impl FsError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self {
            code: FsRpcErrorCode::Invalid,
            message: msg.into(),
        }
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self {
            code: FsRpcErrorCode::NotFound,
            message: msg.into(),
        }
    }

    pub fn conflict(msg: impl Into<String>) -> Self {
        Self {
            code: FsRpcErrorCode::Conflict,
            message: msg.into(),
        }
    }

    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self {
            code: FsRpcErrorCode::Forbidden,
            message: msg.into(),
        }
    }

    pub fn limit(msg: impl Into<String>) -> Self {
        Self {
            code: FsRpcErrorCode::Limit,
            message: msg.into(),
        }
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            code: FsRpcErrorCode::Internal,
            message: msg.into(),
        }
    }
}

fn modified_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn stat_modified_ms(st: &libc::stat) -> u64 {
    if st.st_mtime < 0 {
        return 0;
    }
    let secs = st.st_mtime as u64;
    let nsec = st.st_mtime_nsec.max(0) as u64;
    secs.saturating_mul(1_000).saturating_add(nsec / 1_000_000)
}

fn cstring_name(name: &OsStr) -> Result<CString, FsError> {
    CString::new(name.as_bytes()).map_err(|_| FsError::invalid("invalid file path"))
}

fn open_dir_root(cwd: &str) -> Result<(OwnedFd, PathBuf), FsError> {
    if cwd.trim().is_empty() || cwd.contains('\0') {
        return Err(FsError::invalid("invalid session working directory"));
    }
    let canonical = fs::canonicalize(Path::new(cwd))
        .map_err(|_| FsError::not_found("session working directory unavailable"))?;
    let c_path = cstring_name(canonical.as_os_str())?;
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let e = io::Error::last_os_error();
        return Err(match e.kind() {
            ErrorKind::NotFound => FsError::not_found("session working directory unavailable"),
            ErrorKind::PermissionDenied => FsError::forbidden("session working directory denied"),
            _ => FsError::invalid("session working directory is not a directory"),
        });
    }
    Ok((unsafe { OwnedFd::from_raw_fd(fd) }, canonical))
}

fn open_subdir_nofollow(parent: BorrowedFd<'_>, name: &OsStr) -> Result<OwnedFd, FsError> {
    let c_name = cstring_name(name)?;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            c_name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ELOOP) {
            return Err(FsError::forbidden("path escapes session working directory"));
        }
        if e.raw_os_error() == Some(libc::ENOTDIR) {
            if fstatat_nofollow(parent, &c_name).is_ok_and(|st| is_symlink_stat(&st)) {
                return Err(FsError::forbidden("path escapes session working directory"));
            }
            return Err(FsError::not_found("file not found"));
        }
        return Err(match e.kind() {
            ErrorKind::NotFound => FsError::not_found("file not found"),
            ErrorKind::PermissionDenied => FsError::forbidden("directory is inaccessible"),
            _ => FsError::internal(format!("failed to open directory: {e}")),
        });
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_file_readonly_nofollow(parent: BorrowedFd<'_>, name: &OsStr) -> Result<File, FsError> {
    let c_name = cstring_name(name)?;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            c_name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
        )
    };
    if fd < 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ELOOP) {
            return Err(FsError::forbidden("path escapes session working directory"));
        }
        return Err(match e.kind() {
            ErrorKind::NotFound => FsError::not_found("file not found"),
            ErrorKind::PermissionDenied => FsError::forbidden("file is not readable"),
            _ => FsError::internal(format!("failed to open file: {e}")),
        });
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn fstatat_nofollow(parent: BorrowedFd<'_>, name: &CStr) -> Result<libc::stat, io::Error> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            &mut st,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(st)
    }
}

fn is_regular_stat(st: &libc::stat) -> bool {
    (st.st_mode & libc::S_IFMT) == libc::S_IFREG
}

fn is_dir_stat(st: &libc::stat) -> bool {
    (st.st_mode & libc::S_IFMT) == libc::S_IFDIR
}

fn is_symlink_stat(st: &libc::stat) -> bool {
    (st.st_mode & libc::S_IFMT) == libc::S_IFLNK
}

fn content_rev(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn read_dir_names_fd(dir: BorrowedFd<'_>, max_entries: usize) -> Result<Vec<OsString>, io::Error> {
    let dup_fd = unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    if dup_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let dirp = unsafe { libc::fdopendir(dup_fd) };
    if dirp.is_null() {
        let e = io::Error::last_os_error();
        unsafe { libc::close(dup_fd) };
        return Err(e);
    }
    let mut names = Vec::new();
    while names.len() < max_entries {
        let ent = unsafe { libc::readdir(dirp) };
        if ent.is_null() {
            break;
        }
        let cname = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) };
        let bytes = cname.to_bytes();
        if bytes == b"." || bytes == b".." {
            continue;
        }
        names.push(OsString::from_vec(bytes.to_vec()));
    }
    unsafe { libc::closedir(dirp) };
    names.sort();
    Ok(names)
}

fn open_rel_dir_nofollow(root: BorrowedFd<'_>, parts: &[OsString]) -> Result<OwnedFd, FsError> {
    let mut cur = {
        let dup_fd = unsafe { libc::fcntl(root.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
        if dup_fd < 0 {
            return Err(FsError::internal(format!(
                "failed to dup root directory: {}",
                io::Error::last_os_error()
            )));
        }
        unsafe { OwnedFd::from_raw_fd(dup_fd) }
    };
    for seg in parts {
        cur = open_subdir_nofollow(cur.as_fd_borrowed(), seg)?;
    }
    Ok(cur)
}

fn read_utf8_from_handle(file: &mut File, meta: &fs::Metadata) -> Result<String, FsError> {
    if !meta.is_file() {
        return Err(FsError::invalid("target path is not a regular file"));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(FsError::limit(format!(
            "file is too large to open (limit {} MB)",
            MAX_FILE_BYTES / (1024 * 1024)
        )));
    }
    let mut buf = Vec::with_capacity(meta.len().min(MAX_FILE_BYTES) as usize);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| FsError::internal(format!("failed to read file: {e}")))?;
    if (buf.len() as u64) > MAX_FILE_BYTES {
        return Err(FsError::limit(format!(
            "file is too large to open (limit {} MB)",
            MAX_FILE_BYTES / (1024 * 1024)
        )));
    }
    if buf.contains(&0) {
        return Err(FsError::invalid("binary files cannot be edited here"));
    }
    String::from_utf8(buf)
        .map_err(|_| FsError::invalid("binary or non-UTF-8 files cannot be edited here"))
}

struct ConfinedFd {
    parent_fd: OwnedFd,
    file_name: OsString,
    canonical_target: PathBuf,
    rel_path: String,
}

fn normalize_relative_components(
    cwd: &str,
    canonical_cwd: &Path,
    path: &str,
) -> Result<Vec<OsString>, FsError> {
    if path.trim().is_empty() || path.contains('\0') || path.chars().count() > MAX_PATH_CHARS {
        return Err(FsError::invalid("invalid file path"));
    }
    let raw = Path::new(path);
    let rel_input = if raw.is_absolute() {
        if let Ok(stripped) = raw.strip_prefix(canonical_cwd) {
            stripped
        } else if let Ok(stripped) = raw.strip_prefix(Path::new(cwd)) {
            stripped
        } else {
            return Err(FsError::forbidden("path escapes session working directory"));
        }
    } else {
        raw
    };

    let mut parts: Vec<OsString> = Vec::new();
    for comp in rel_input.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.pop().is_none() {
                    return Err(FsError::forbidden("path escapes session working directory"));
                }
            }
            Component::Normal(seg) => parts.push(seg.to_os_string()),
            Component::RootDir | Component::Prefix(_) => {
                return Err(FsError::forbidden("path escapes session working directory"));
            }
        }
    }
    if parts.is_empty() {
        return Err(FsError::invalid("target path is a directory, not a file"));
    }
    Ok(parts)
}

fn resolve_confined_fd(cwd: &str, path: &str) -> Result<ConfinedFd, FsError> {
    let (mut dir_fd, canonical_cwd) = open_dir_root(cwd)?;
    let parts = normalize_relative_components(cwd, &canonical_cwd, path)?;
    let (file_name, parent_parts) = parts
        .split_last()
        .ok_or_else(|| FsError::invalid("target path is a directory, not a file"))?;

    let mut canonical_target = canonical_cwd;
    for seg in parent_parts {
        dir_fd = open_subdir_nofollow(dir_fd.as_fd_borrowed(), seg)?;
        canonical_target.push(seg);
    }
    canonical_target.push(file_name);

    let rel_path = parts
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");

    Ok(ConfinedFd {
        parent_fd: dir_fd,
        file_name: file_name.clone(),
        canonical_target,
        rel_path,
    })
}

trait BorrowFdExt {
    fn as_fd_borrowed(&self) -> BorrowedFd<'_>;
}

impl BorrowFdExt for OwnedFd {
    fn as_fd_borrowed(&self) -> BorrowedFd<'_> {
        unsafe { BorrowedFd::borrow_raw(self.as_raw_fd()) }
    }
}

fn is_ignored_dir(name: &str) -> bool {
    IGNORED_DIRS.contains(&name)
}

fn matches_query(rel_lower: &str, tokens: &[String]) -> bool {
    tokens.iter().all(|t| rel_lower.contains(t.as_str()))
}

pub fn fs_list(
    cwd: &str,
    query: Option<&str>,
    limit: Option<usize>,
) -> Result<FsListResult, FsError> {
    if let Some(q) = query {
        if q.contains('\0') || q.chars().count() > MAX_QUERY_CHARS {
            return Err(FsError::invalid("invalid query"));
        }
    }
    let (root_fd, _) = open_dir_root(cwd)?;
    let capped_limit = limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT);
    let tokens: Vec<String> = query
        .unwrap_or("")
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let has_query = !tokens.is_empty();

    let mut queue: VecDeque<(Vec<OsString>, String)> = VecDeque::new();
    queue.push_back((Vec::new(), String::new()));
    let mut visited: usize = 0;
    let mut matches: Vec<SessionFileEntry> = Vec::new();
    let collect_cap = if has_query {
        capped_limit.saturating_mul(4).min(2_000)
    } else {
        capped_limit
    };

    while let Some((rel_parts, prefix)) = queue.pop_front() {
        let remaining = MAX_WALK_VISITED.saturating_sub(visited);
        if remaining == 0 {
            break;
        }
        let Ok(dir_fd) = open_rel_dir_nofollow(root_fd.as_fd_borrowed(), &rel_parts) else {
            continue;
        };
        let Ok(children) = read_dir_names_fd(dir_fd.as_fd_borrowed(), remaining) else {
            continue;
        };

        for name in children {
            visited += 1;
            if visited > MAX_WALK_VISITED {
                break;
            }
            let Ok(c_name) = CString::new(name.as_bytes()) else {
                continue;
            };
            let Ok(st) = fstatat_nofollow(dir_fd.as_fd_borrowed(), &c_name) else {
                continue;
            };
            if is_symlink_stat(&st) {
                continue;
            }
            let name_str = name.to_string_lossy();
            let rel_path = if prefix.is_empty() {
                name_str.into_owned()
            } else {
                format!("{prefix}/{name_str}")
            };
            if is_dir_stat(&st) {
                let leaf = name.to_string_lossy();
                if is_ignored_dir(&leaf) {
                    continue;
                }
                if queue.len() < MAX_WALK_VISITED {
                    let mut next_parts = rel_parts.clone();
                    next_parts.push(name);
                    queue.push_back((next_parts, rel_path));
                }
                continue;
            }
            if !is_regular_stat(&st) {
                continue;
            }
            if has_query && !matches_query(&rel_path.to_ascii_lowercase(), &tokens) {
                continue;
            }
            matches.push(SessionFileEntry {
                rel_path,
                size_bytes: st.st_size.max(0) as u64,
                modified_ms: stat_modified_ms(&st),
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
            let a_name = a
                .rel_path
                .rsplit('/')
                .next()
                .unwrap_or(&a.rel_path)
                .to_ascii_lowercase();
            let b_name = b
                .rel_path
                .rsplit('/')
                .next()
                .unwrap_or(&b.rel_path)
                .to_ascii_lowercase();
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
    Ok(FsListResult { files: matches })
}

pub fn fs_read(cwd: &str, path: &str) -> Result<SessionFileContent, FsError> {
    let confined = resolve_confined_fd(cwd, path)?;
    let mut file =
        open_file_readonly_nofollow(confined.parent_fd.as_fd_borrowed(), &confined.file_name)?;
    let meta = file
        .metadata()
        .map_err(|e| FsError::internal(format!("failed to inspect file: {e}")))?;
    let content = read_utf8_from_handle(&mut file, &meta)?;
    let rev = Some(content_rev(content.as_bytes()));
    let read_only = meta.permissions().readonly();
    Ok(SessionFileContent {
        path: confined.canonical_target.to_string_lossy().into_owned(),
        rel_path: confined.rel_path,
        content,
        size_bytes: meta.len(),
        modified_ms: modified_ms(&meta),
        read_only,
        rev,
    })
}

struct TmpUnlinkGuard<'a> {
    parent_fd: BorrowedFd<'a>,
    name: CString,
    armed: bool,
}

impl Drop for TmpUnlinkGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            unsafe {
                libc::unlinkat(self.parent_fd.as_raw_fd(), self.name.as_ptr(), 0);
            }
        }
    }
}

fn create_temp_in_dir(
    parent_fd: BorrowedFd<'_>,
    mode: libc::mode_t,
) -> Result<(File, CString), FsError> {
    for _ in 0..8 {
        let mut r = [0u8; 8];
        getrandom::fill(&mut r).map_err(|_| FsError::internal("random source failed"))?;
        let mut name = String::with_capacity(28);
        name.push_str(".tmgr-fs-");
        for b in r {
            name.push_str(&format!("{b:02x}"));
        }
        name.push_str(".tmp");
        let c_name = CString::new(name).map_err(|_| FsError::internal("invalid temp name"))?;
        let fd = unsafe {
            libc::openat(
                parent_fd.as_raw_fd(),
                c_name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                mode as libc::c_uint,
            )
        };
        if fd >= 0 {
            return Ok((unsafe { File::from_raw_fd(fd) }, c_name));
        }
        let e = io::Error::last_os_error();
        if e.kind() != ErrorKind::AlreadyExists {
            return Err(FsError::internal(format!(
                "failed to stage file write: {e}"
            )));
        }
    }
    Err(FsError::internal("failed to allocate staging file"))
}

pub fn fs_write(
    cwd: &str,
    path: &str,
    content: &str,
    expected_modified_ms: Option<u64>,
    expected_rev: Option<&str>,
    force: bool,
) -> Result<SessionFileWriteResult, FsError> {
    if (content.len() as u64) > MAX_FILE_BYTES {
        return Err(FsError::limit(format!(
            "file is too large to save (limit {} MB)",
            MAX_FILE_BYTES / (1024 * 1024)
        )));
    }
    if content.as_bytes().contains(&0) {
        return Err(FsError::invalid("binary content cannot be written here"));
    }
    if !force && expected_modified_ms.is_none() && expected_rev.is_none() {
        return Err(FsError::invalid(
            "expected_modified_ms is required unless force is true",
        ));
    }

    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let confined = resolve_confined_fd(cwd, path)?;
    let c_target = cstring_name(&confined.file_name)?;
    let parent_fd = confined.parent_fd.as_fd_borrowed();

    let mut existing = open_file_readonly_nofollow(parent_fd, &confined.file_name)?;
    let existing_meta = existing
        .metadata()
        .map_err(|e| FsError::internal(format!("failed to inspect file: {e}")))?;
    let existing_text = read_utf8_from_handle(&mut existing, &existing_meta)?;
    if existing_meta.permissions().readonly() {
        return Err(FsError::forbidden("file is read-only"));
    }
    let orig_dev = existing_meta.dev();
    let orig_ino = existing_meta.ino();
    let orig_mtime_sec = existing_meta.mtime();
    let orig_mtime_nsec = existing_meta.mtime_nsec();
    let orig_mode = (existing_meta.mode() & 0o777) as libc::mode_t;
    let current_ms = modified_ms(&existing_meta);
    let current_rev = content_rev(existing_text.as_bytes());
    drop(existing);

    if !force {
        if let Some(expected) = expected_modified_ms {
            if current_ms != expected {
                return Err(FsError::conflict(format!(
                    "conflict: file changed on disk (expected {expected}, current {current_ms})"
                )));
            }
        }
        if let Some(expected_hash) = expected_rev {
            if current_rev != expected_hash {
                return Err(FsError::conflict("conflict: file content changed on disk"));
            }
        }
    }

    let (mut tmp_file, tmp_name) = create_temp_in_dir(parent_fd, orig_mode)?;
    let mut unlink_guard = TmpUnlinkGuard {
        parent_fd,
        name: tmp_name.clone(),
        armed: true,
    };

    tmp_file
        .write_all(content.as_bytes())
        .and_then(|_| tmp_file.flush())
        .map_err(|e| FsError::internal(format!("failed to write staged file: {e}")))?;
    let _ = tmp_file.sync_all();
    let raw_tmp = tmp_file.into_raw_fd();
    let chmod_rc = unsafe { libc::fchmod(raw_tmp, orig_mode) };
    let chmod_err = (chmod_rc < 0).then(io::Error::last_os_error);
    unsafe { libc::close(raw_tmp) };
    if let Some(e) = chmod_err {
        return Err(FsError::internal(format!(
            "failed to preserve file permissions: {e}"
        )));
    }

    let pre = fstatat_nofollow(parent_fd, &c_target)
        .map_err(|e| FsError::internal(format!("failed to inspect target before replace: {e}")))?;
    if !is_regular_stat(&pre) {
        return Err(FsError::forbidden(
            "refusing to replace non-regular file or symlink",
        ));
    }
    if !force {
        #[allow(clippy::unnecessary_cast)]
        let same_identity = pre.st_dev as u64 == orig_dev && pre.st_ino as u64 == orig_ino;
        let same_mtime = pre.st_mtime == orig_mtime_sec && pre.st_mtime_nsec == orig_mtime_nsec;
        if !same_identity || !same_mtime {
            return Err(FsError::conflict(format!(
                "conflict: file changed on disk (expected {}, current {})",
                expected_modified_ms.unwrap_or(current_ms),
                stat_modified_ms(&pre)
            )));
        }
    }

    let rc = unsafe {
        libc::renameat(
            parent_fd.as_raw_fd(),
            tmp_name.as_ptr(),
            parent_fd.as_raw_fd(),
            c_target.as_ptr(),
        )
    };
    if rc < 0 {
        let e = io::Error::last_os_error();
        return Err(FsError::internal(format!("failed to replace file: {e}")));
    }
    unlink_guard.armed = false;

    let updated = fstatat_nofollow(parent_fd, &c_target)
        .map_err(|e| FsError::internal(format!("failed to stat saved file: {e}")))?;

    Ok(SessionFileWriteResult {
        path: confined.canonical_target.to_string_lossy().into_owned(),
        rel_path: confined.rel_path,
        size_bytes: updated.st_size.max(0) as u64,
        modified_ms: stat_modified_ms(&updated),
        rev: Some(content_rev(content.as_bytes())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use tempfile::TempDir;

    #[test]
    fn blocks_path_traversal_and_symlink_escape() {
        let outer = TempDir::new().unwrap();
        let workspace = outer.path().join("ws");
        let outside_dir = outer.path().join("outside_dir");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        let outside = outer.path().join("secret.txt");
        fs::write(&outside, "outside-secret").unwrap();
        let outside_nested = outside_dir.join("nested.txt");
        fs::write(&outside_nested, "outside-nested").unwrap();
        let link = workspace.join("escape.txt");
        symlink(&outside, &link).unwrap();
        let dir_link = workspace.join("dir_escape");
        symlink(&outside_dir, &dir_link).unwrap();

        let cwd = workspace.to_string_lossy().into_owned();
        let err_trav = fs_read(&cwd, "../secret.txt").unwrap_err();
        assert_eq!(err_trav.code, FsRpcErrorCode::Forbidden);
        assert!(err_trav.message.contains("escapes"));

        let err_link = fs_read(&cwd, "escape.txt").unwrap_err();
        assert_eq!(err_link.code, FsRpcErrorCode::Forbidden);
        assert!(err_link.message.contains("escapes"));

        // Intermediate directory symlink escape must also be blocked by openat(O_NOFOLLOW).
        let err_dir_link = fs_read(&cwd, "dir_escape/nested.txt").unwrap_err();
        assert_eq!(err_dir_link.code, FsRpcErrorCode::Forbidden);

        let err_dir_write =
            fs_write(&cwd, "dir_escape/nested.txt", "overwrite", None, None, true).unwrap_err();
        assert_eq!(err_dir_write.code, FsRpcErrorCode::Forbidden);
        assert_eq!(
            fs::read_to_string(&outside_nested).unwrap(),
            "outside-nested"
        );

        let err_write = fs_write(&cwd, "escape.txt", "overwrite", None, None, true).unwrap_err();
        assert_eq!(err_write.code, FsRpcErrorCode::Forbidden);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "outside-secret");

        let listed = fs_list(&cwd, None, None).unwrap();
        assert!(listed.files.iter().all(|e| e.rel_path != "escape.txt"));
        assert!(listed
            .files
            .iter()
            .all(|e| !e.rel_path.starts_with("dir_escape")));
    }

    #[test]
    fn read_write_roundtrip_preserves_permissions_and_detects_conflicts() {
        let dir = TempDir::new().unwrap();
        let sub = dir.path().join("src");
        fs::create_dir_all(&sub).unwrap();
        let file_path = sub.join("hello.rs");
        fs::write(&file_path, "fn main() {}\n").unwrap();
        fs::set_permissions(&file_path, fs::Permissions::from_mode(0o640)).unwrap();

        let cwd = dir.path().to_string_lossy().into_owned();
        let read1 = fs_read(&cwd, "src/hello.rs").unwrap();
        assert_eq!(read1.rel_path, "src/hello.rs");
        assert_eq!(read1.content, "fn main() {}\n");
        assert!(!read1.read_only);

        let missing_expected = fs_write(&cwd, "src/hello.rs", "v2", None, None, false).unwrap_err();
        assert_eq!(missing_expected.code, FsRpcErrorCode::Invalid);

        let stale = read1.modified_ms.saturating_sub(5_000);
        let conflict = fs_write(&cwd, "src/hello.rs", "v2", Some(stale), None, false).unwrap_err();
        assert_eq!(conflict.code, FsRpcErrorCode::Conflict);

        let rev_conflict = fs_write(
            &cwd,
            "src/hello.rs",
            "v2",
            Some(read1.modified_ms),
            Some("0000000000000000000000000000000000000000000000000000000000000000"),
            false,
        )
        .unwrap_err();
        assert_eq!(rev_conflict.code, FsRpcErrorCode::Conflict);

        let written = fs_write(
            &cwd,
            "src/hello.rs",
            "fn main() { println!(\"hi\"); }\n",
            Some(read1.modified_ms),
            read1.rev.as_deref(),
            false,
        )
        .unwrap();
        assert_eq!(written.rel_path, "src/hello.rs");
        let mode = fs::metadata(&file_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);

        let forced = fs_write(&cwd, "src/hello.rs", "forced\n", Some(stale), None, true).unwrap();
        assert_eq!(forced.size_bytes, 7);
        assert_eq!(fs::read_to_string(&file_path).unwrap(), "forced\n");
    }

    #[test]
    fn rejects_binary_non_utf8_and_oversized_files() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("bin.dat"), b"hello\0world").unwrap();
        fs::write(dir.path().join("bad_utf8.txt"), [0xff, 0xfe, 0xfd]).unwrap();
        fs::write(
            dir.path().join("huge.txt"),
            vec![b'a'; (MAX_FILE_BYTES as usize) + 1],
        )
        .unwrap();
        fs::write(dir.path().join("ok.txt"), "ok").unwrap();

        let cwd = dir.path().to_string_lossy().into_owned();
        assert_eq!(
            fs_read(&cwd, "bin.dat").unwrap_err().code,
            FsRpcErrorCode::Invalid
        );
        assert_eq!(
            fs_read(&cwd, "bad_utf8.txt").unwrap_err().code,
            FsRpcErrorCode::Invalid
        );
        assert_eq!(
            fs_read(&cwd, "huge.txt").unwrap_err().code,
            FsRpcErrorCode::Limit
        );
        assert_eq!(
            fs_write(&cwd, "bin.dat", "text", None, None, true)
                .unwrap_err()
                .code,
            FsRpcErrorCode::Invalid
        );
        assert_eq!(
            fs_write(&cwd, "ok.txt", "bad\0body", None, None, true)
                .unwrap_err()
                .code,
            FsRpcErrorCode::Invalid
        );
    }

    #[test]
    fn lists_files_ignoring_heavy_dirs() {
        let dir = TempDir::new().unwrap();
        for ignored in [
            ".git",
            "node_modules",
            "target",
            "dist",
            ".serena",
            "vendor",
        ] {
            let d = dir.path().join(ignored);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("hidden.txt"), "skip").unwrap();
        }
        fs::create_dir_all(dir.path().join("src/components")).unwrap();
        fs::write(dir.path().join("README.md"), "readme").unwrap();
        fs::write(dir.path().join("src/main.ts"), "main").unwrap();
        fs::write(dir.path().join("src/components/Drawer.vue"), "drawer").unwrap();

        let cwd = dir.path().to_string_lossy().into_owned();
        let all = fs_list(&cwd, None, None).unwrap();
        let paths: Vec<&str> = all.files.iter().map(|e| e.rel_path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["README.md", "src/components/Drawer.vue", "src/main.ts"]
        );

        let filtered = fs_list(&cwd, Some("drawer"), None).unwrap();
        assert_eq!(filtered.files.len(), 1);
        assert_eq!(filtered.files[0].rel_path, "src/components/Drawer.vue");

        let capped = fs_list(&cwd, None, Some(2)).unwrap();
        assert_eq!(capped.files.len(), 2);
    }
}
