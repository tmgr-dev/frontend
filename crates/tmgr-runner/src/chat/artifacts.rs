use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tmgr_ipc::artifacts::{
    fits_artifact_wire_budget, infer_mime_from_name, limits, valid_artifact_mime,
    valid_artifact_name, valid_artifact_sha256, valid_artifact_summary, ArtifactAction,
    ArtifactAuthor, ArtifactDocument, ArtifactSummary, ArtifactVersionMeta, ArtifactVersionsResult,
    ARTIFACT_V,
};
use tmgr_ipc::chat::RoomRef;
use tmgr_ipc::dirs::{artifacts_dir, check_private_dir};

use super::store::room_key;

const LOCK_FILE: &str = ".lock";
const META_FILE: &str = "meta.json";
const EXACT_DIFF_MAX_LINES: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactError {
    Invalid(String),
    NotFound(String),
    Conflict(String),
    Limit(String),
    Forbidden(String),
    Internal(String),
}

impl ArtifactError {
    pub fn message(&self) -> &str {
        match self {
            Self::Invalid(s)
            | Self::NotFound(s)
            | Self::Conflict(s)
            | Self::Limit(s)
            | Self::Forbidden(s)
            | Self::Internal(s) => s,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredIdempotency {
    pub req_id: String,
    pub from_device: String,
    pub from_fp: String,
    pub req_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredVersionMeta {
    #[serde(flatten)]
    meta: ArtifactVersionMeta,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    idempotency: Option<StoredIdempotency>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ArtifactMetaFile {
    v: u8,
    name: String,
    latest_version: u32,
    versions: Vec<StoredVersionMeta>,
}

#[derive(Debug, Clone)]
pub struct WriteRequest<'a> {
    pub name: &'a str,
    pub content: &'a str,
    pub mime: Option<&'a str>,
    pub summary: Option<&'a str>,
    pub expected_version: Option<u32>,
    pub author: ArtifactAuthor,
    pub idempotency: Option<StoredIdempotency>,
}

#[derive(Debug, Clone)]
pub struct RollbackRequest<'a> {
    pub name: &'a str,
    pub target_version: u32,
    pub expected_version: Option<u32>,
    pub summary: Option<&'a str>,
    pub author: ArtifactAuthor,
    pub idempotency: Option<StoredIdempotency>,
}

#[derive(Debug, Clone)]
pub struct WriteOutcome {
    pub doc: ArtifactDocument,
    pub action: ArtifactAction,
    pub replayed: bool,
}

struct StoreGuard<'a> {
    _mem: std::sync::MutexGuard<'a, ()>,
    _file: File,
    root_fd: DirFd,
}

struct DirFd(OwnedFd);

struct DirStream(*mut libc::DIR);

impl Drop for DirStream {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                libc::closedir(self.0);
            }
        }
    }
}

fn check_dir_fd(fd: libc::c_int) -> Result<(), ArtifactError> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        return Err(ArtifactError::Internal(format!(
            "fstat artifact dir: {}",
            io::Error::last_os_error()
        )));
    }
    if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR {
        return Err(ArtifactError::Internal(
            "artifact directory is invalid".into(),
        ));
    }
    let uid = unsafe { libc::geteuid() };
    if st.st_uid != uid {
        return Err(ArtifactError::Internal(
            "artifact dir owner mismatch".into(),
        ));
    }
    if (st.st_mode & 0o077) != 0 {
        return Err(ArtifactError::Internal(
            "artifact dir permissions too permissive".into(),
        ));
    }
    Ok(())
}

fn to_cstring(s: &str) -> Result<CString, ArtifactError> {
    CString::new(s).map_err(|_| ArtifactError::Invalid("invalid path component".into()))
}

impl DirFd {
    fn open_root(path: &Path) -> Result<Self, ArtifactError> {
        let cpath = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| ArtifactError::Internal("invalid artifact root path".into()))?;
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let mut raw = unsafe { libc::open(cpath.as_ptr(), flags) };
        if raw < 0 && io::Error::last_os_error().kind() == io::ErrorKind::NotFound {
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(path)
                .map_err(|e| ArtifactError::Internal(format!("create artifact dir: {e}")))?;
            raw = unsafe { libc::open(cpath.as_ptr(), flags) };
        }
        if raw < 0 {
            return Err(ArtifactError::Internal(format!(
                "open artifact root: {}",
                io::Error::last_os_error()
            )));
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        check_dir_fd(fd.as_raw_fd())?;
        Ok(Self(fd))
    }

    fn open_at(&self, name: &str) -> Result<Option<Self>, ArtifactError> {
        let cname = to_cstring(name)?;
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let raw = unsafe { libc::openat(self.0.as_raw_fd(), cname.as_ptr(), flags) };
        if raw < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::NotFound {
                return Ok(None);
            }
            return Err(ArtifactError::Internal(format!("open artifact dir: {err}")));
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        check_dir_fd(fd.as_raw_fd())?;
        Ok(Some(Self(fd)))
    }

    fn open_or_create_at(&self, name: &str) -> Result<Self, ArtifactError> {
        let cname = to_cstring(name)?;
        let rc = unsafe { libc::mkdirat(self.0.as_raw_fd(), cname.as_ptr(), 0o700) };
        if rc != 0 {
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::AlreadyExists {
                return Err(ArtifactError::Internal(format!(
                    "create artifact dir: {err}"
                )));
            }
        }
        self.open_at(name)?
            .ok_or_else(|| ArtifactError::Internal("artifact directory disappeared".into()))
    }

    fn open_lock_file(&self) -> Result<File, ArtifactError> {
        let cname = to_cstring(LOCK_FILE)?;
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let raw = unsafe {
            libc::openat(
                self.0.as_raw_fd(),
                cname.as_ptr(),
                flags,
                0o600 as libc::c_uint,
            )
        };
        if raw < 0 {
            return Err(ArtifactError::Internal(format!(
                "open artifact lock: {}",
                io::Error::last_os_error()
            )));
        }
        let file = unsafe { File::from_raw_fd(raw) };
        let meta = file
            .metadata()
            .map_err(|e| ArtifactError::Internal(format!("stat artifact lock: {e}")))?;
        if !meta.is_file() {
            return Err(ArtifactError::Internal(
                "artifact lock path is not a regular file".into(),
            ));
        }
        Ok(file)
    }

    fn read_bounded_at(&self, filename: &str, max_bytes: u64) -> Result<Vec<u8>, ArtifactError> {
        let cname = to_cstring(filename)?;
        let raw = unsafe {
            libc::openat(
                self.0.as_raw_fd(),
                cname.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if raw < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::NotFound {
                return Err(ArtifactError::NotFound("artifact file not found".into()));
            }
            return Err(ArtifactError::Internal(format!(
                "open artifact file: {err}"
            )));
        }
        let f = unsafe { File::from_raw_fd(raw) };
        let meta = f
            .metadata()
            .map_err(|e| ArtifactError::Internal(format!("stat artifact file: {e}")))?;
        if !meta.is_file() {
            return Err(ArtifactError::Internal(
                "artifact path is not a regular file".into(),
            ));
        }
        if meta.len() > max_bytes {
            return Err(ArtifactError::Internal(
                "artifact file exceeds size bound".into(),
            ));
        }
        let mut out = Vec::new();
        f.take(max_bytes + 1)
            .read_to_end(&mut out)
            .map_err(|e| ArtifactError::Internal(format!("read artifact file: {e}")))?;
        if out.len() as u64 > max_bytes {
            return Err(ArtifactError::Internal(
                "artifact file exceeds size bound".into(),
            ));
        }
        Ok(out)
    }

    fn write_atomic_at(&self, filename: &str, bytes: &[u8]) -> Result<(), ArtifactError> {
        let tmp_name = format!(".{filename}.{}.tmp", rand_hex8());
        let ctmp = to_cstring(&tmp_name)?;
        let cdest = to_cstring(filename)?;
        let flags =
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let raw = unsafe {
            libc::openat(
                self.0.as_raw_fd(),
                ctmp.as_ptr(),
                flags,
                0o600 as libc::c_uint,
            )
        };
        if raw < 0 {
            return Err(ArtifactError::Internal(format!(
                "open temp file: {}",
                io::Error::last_os_error()
            )));
        }
        let mut f = unsafe { File::from_raw_fd(raw) };
        if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
            drop(f);
            unsafe {
                libc::unlinkat(self.0.as_raw_fd(), ctmp.as_ptr(), 0);
            }
            return Err(ArtifactError::Internal(format!("write temp file: {e}")));
        }
        drop(f);
        let rc = unsafe {
            libc::renameat(
                self.0.as_raw_fd(),
                ctmp.as_ptr(),
                self.0.as_raw_fd(),
                cdest.as_ptr(),
            )
        };
        if rc != 0 {
            let err = io::Error::last_os_error();
            unsafe {
                libc::unlinkat(self.0.as_raw_fd(), ctmp.as_ptr(), 0);
            }
            return Err(ArtifactError::Internal(format!("commit {filename}: {err}")));
        }
        unsafe {
            libc::fsync(self.0.as_raw_fd());
        }
        Ok(())
    }

    fn list_entries(&self) -> Result<Vec<(CString, bool)>, ArtifactError> {
        let dup_fd = unsafe { libc::dup(self.0.as_raw_fd()) };
        if dup_fd < 0 {
            return Err(ArtifactError::Internal(format!(
                "dup artifact dir: {}",
                io::Error::last_os_error()
            )));
        }
        unsafe {
            libc::fcntl(dup_fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        let dirp = unsafe { libc::fdopendir(dup_fd) };
        if dirp.is_null() {
            let err = io::Error::last_os_error();
            unsafe {
                libc::close(dup_fd);
            }
            return Err(ArtifactError::Internal(format!(
                "fdopendir artifact dir: {err}"
            )));
        }
        let stream = DirStream(dirp);
        let mut entries = Vec::new();
        loop {
            let ent = unsafe { libc::readdir(stream.0) };
            if ent.is_null() {
                break;
            }
            let cname = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) };
            let bytes = cname.to_bytes();
            if bytes == b"." || bytes == b".." {
                continue;
            }
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            if unsafe {
                libc::fstatat(
                    self.0.as_raw_fd(),
                    cname.as_ptr(),
                    &mut st,
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            } != 0
            {
                continue;
            }
            let is_dir = (st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
            entries.push((cname.to_owned(), is_dir));
        }
        Ok(entries)
    }

    fn remove_subtree_at(&self, name: &str, depth: usize) -> Result<(), ArtifactError> {
        let cname = to_cstring(name)?;
        self.remove_entry_cstr(&cname, depth)
    }

    fn remove_entry_cstr(&self, cname: &CStr, depth: usize) -> Result<(), ArtifactError> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe {
            libc::fstatat(
                self.0.as_raw_fd(),
                cname.as_ptr(),
                &mut st,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        } != 0
        {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::NotFound {
                return Ok(());
            }
            return Err(ArtifactError::Internal(format!(
                "stat artifact entry: {err}"
            )));
        }
        if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR {
            if unsafe { libc::unlinkat(self.0.as_raw_fd(), cname.as_ptr(), 0) } != 0 {
                let err = io::Error::last_os_error();
                if err.kind() != io::ErrorKind::NotFound {
                    return Err(ArtifactError::Internal(format!(
                        "unlink artifact entry: {err}"
                    )));
                }
            }
            return Ok(());
        }
        if depth == 0 {
            return Err(ArtifactError::Internal(
                "artifact directory nesting too deep".into(),
            ));
        }
        let raw = unsafe {
            libc::openat(
                self.0.as_raw_fd(),
                cname.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if raw < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::NotFound {
                return Ok(());
            }
            return Err(ArtifactError::Internal(format!(
                "open artifact dir for removal: {err}"
            )));
        }
        let child_dir = DirFd(unsafe { OwnedFd::from_raw_fd(raw) });
        for (child_name, _) in child_dir.list_entries()? {
            child_dir.remove_entry_cstr(&child_name, depth - 1)?;
        }
        drop(child_dir);
        if unsafe { libc::unlinkat(self.0.as_raw_fd(), cname.as_ptr(), libc::AT_REMOVEDIR) } != 0 {
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::NotFound {
                return Err(ArtifactError::Internal(format!(
                    "remove artifact dir: {err}"
                )));
            }
        }
        Ok(())
    }
}

pub struct ArtifactStore {
    root: PathBuf,
    lock: Mutex<()>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let out = h.finalize();
    let mut s = String::with_capacity(64);
    for b in out {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn blob_filename(version: u32) -> String {
    format!("v{version:04}.blob")
}

fn rand_hex8() -> String {
    let mut buf = [0u8; 8];
    getrandom::fill(&mut buf).expect("system random source");
    let mut s = String::with_capacity(16);
    for b in buf {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn validate_meta(meta: &ArtifactMetaFile, expected_name: &str) -> Result<(), ArtifactError> {
    if meta.v != ARTIFACT_V {
        return Err(ArtifactError::Internal(
            "unsupported artifact metadata version".into(),
        ));
    }
    if meta.name != expected_name || !valid_artifact_name(&meta.name) {
        return Err(ArtifactError::Internal(
            "corrupt artifact metadata name".into(),
        ));
    }
    if meta.versions.is_empty()
        || meta.versions.len() > limits::MAX_VERSIONS as usize
        || meta.latest_version as usize != meta.versions.len()
    {
        return Err(ArtifactError::Internal(
            "corrupt artifact version history".into(),
        ));
    }
    for (idx, entry) in meta.versions.iter().enumerate() {
        let expected_v = (idx + 1) as u32;
        let m = &entry.meta;
        if m.version != expected_v
            || !valid_artifact_mime(&m.mime)
            || !valid_artifact_sha256(&m.sha256)
            || m.size as usize > limits::MAX_CONTENT_BYTES
        {
            return Err(ArtifactError::Internal(
                "corrupt artifact version metadata".into(),
            ));
        }
        if let Some(s) = &m.summary {
            if !valid_artifact_summary(s) {
                return Err(ArtifactError::Internal("corrupt artifact summary".into()));
            }
        }
        if let Some(from) = m.rolled_back_from {
            if from == 0 || from >= expected_v {
                return Err(ArtifactError::Internal(
                    "corrupt artifact rollback metadata".into(),
                ));
            }
        }
    }
    Ok(())
}

fn load_meta(art_dir: &DirFd, expected_name: &str) -> Result<ArtifactMetaFile, ArtifactError> {
    let raw = art_dir.read_bounded_at(META_FILE, limits::MAX_META_BYTES)?;
    let meta: ArtifactMetaFile = serde_json::from_slice(&raw)
        .map_err(|_| ArtifactError::Internal("corrupt artifact metadata JSON".into()))?;
    validate_meta(&meta, expected_name)?;
    Ok(meta)
}

fn load_blob(art_dir: &DirFd, ver: &ArtifactVersionMeta) -> Result<String, ArtifactError> {
    let raw = art_dir.read_bounded_at(
        &blob_filename(ver.version),
        limits::MAX_CONTENT_BYTES as u64,
    )?;
    if raw.len() as u64 != ver.size || sha256_hex(&raw) != ver.sha256 {
        return Err(ArtifactError::Internal(
            "artifact content integrity check failed".into(),
        ));
    }
    String::from_utf8(raw)
        .map_err(|_| ArtifactError::Internal("artifact content is not valid UTF-8".into()))
}

fn doc_from(
    meta: &ArtifactMetaFile,
    ver: &ArtifactVersionMeta,
    content: String,
) -> ArtifactDocument {
    ArtifactDocument {
        name: meta.name.clone(),
        mime: ver.mime.clone(),
        version: ver.version,
        latest_version: meta.latest_version,
        author: ver.author,
        ts_ms: ver.ts_ms,
        size: ver.size,
        sha256: ver.sha256.clone(),
        added_lines: ver.added_lines,
        removed_lines: ver.removed_lines,
        summary: ver.summary.clone(),
        rolled_back_from: ver.rolled_back_from,
        content,
    }
}

pub fn line_diff_stats(old: &str, new: &str) -> (u32, u32) {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    if a.is_empty() {
        return (b.len().min(u32::MAX as usize) as u32, 0);
    }
    if b.is_empty() {
        return (0, a.len().min(u32::MAX as usize) as u32);
    }
    if a.len() <= EXACT_DIFF_MAX_LINES && b.len() <= EXACT_DIFF_MAX_LINES {
        let mut prev = vec![0u32; b.len() + 1];
        let mut cur = vec![0u32; b.len() + 1];
        for line_a in &a {
            for (j, line_b) in b.iter().enumerate() {
                cur[j + 1] = if line_a == line_b {
                    prev[j] + 1
                } else {
                    prev[j + 1].max(cur[j])
                };
            }
            std::mem::swap(&mut prev, &mut cur);
        }
        let lcs = prev[b.len()] as usize;
        return (
            b.len().saturating_sub(lcs).min(u32::MAX as usize) as u32,
            a.len().saturating_sub(lcs).min(u32::MAX as usize) as u32,
        );
    }
    let mut counts: HashMap<&str, i64> = HashMap::with_capacity(a.len().max(b.len()));
    for line in &a {
        *counts.entry(line).or_insert(0) -= 1;
    }
    for line in &b {
        *counts.entry(line).or_insert(0) += 1;
    }
    let mut added: u64 = 0;
    let mut removed: u64 = 0;
    for delta in counts.values() {
        if *delta > 0 {
            added += *delta as u64;
        } else if *delta < 0 {
            removed += (-*delta) as u64;
        }
    }
    (
        added.min(u32::MAX as u64) as u32,
        removed.min(u32::MAX as u64) as u32,
    )
}

impl ArtifactStore {
    pub fn open(runner_dir: &Path) -> io::Result<Self> {
        let root = artifacts_dir(runner_dir);
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&root)?;
        check_private_dir(&root)?;
        Ok(Self {
            root,
            lock: Mutex::new(()),
        })
    }

    fn lock_store(&self) -> Result<StoreGuard<'_>, ArtifactError> {
        let mem = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let root_fd = DirFd::open_root(&self.root)?;
        let file = root_fd.open_lock_file()?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc != 0 {
            return Err(ArtifactError::Internal(format!(
                "lock artifact store: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(StoreGuard {
            _mem: mem,
            _file: file,
            root_fd,
        })
    }

    fn room_key_for(room: &RoomRef) -> Result<String, ArtifactError> {
        room_key(room).map_err(ArtifactError::Invalid)
    }

    fn scan_room_names(room_fd: &DirFd) -> Result<Vec<String>, ArtifactError> {
        let mut names = Vec::new();
        for (cname, is_dir) in room_fd.list_entries()? {
            if !is_dir {
                continue;
            }
            let Ok(name) = cname.into_string() else {
                continue;
            };
            if valid_artifact_name(&name) {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn count(&self, room: &RoomRef) -> u32 {
        let Ok(g) = self.lock_store() else {
            return 0;
        };
        let Ok(key) = Self::room_key_for(room) else {
            return 0;
        };
        let Ok(Some(room_fd)) = g.root_fd.open_at(&key) else {
            return 0;
        };
        Self::scan_room_names(&room_fd)
            .map(|v| v.len().min(limits::MAX_ARTIFACTS_PER_ROOM) as u32)
            .unwrap_or(0)
    }

    pub fn list(
        &self,
        room: &RoomRef,
        room_exists: impl FnOnce() -> bool,
    ) -> Result<Vec<ArtifactSummary>, ArtifactError> {
        let g = self.lock_store()?;
        if !room_exists() {
            return Err(ArtifactError::NotFound("room or session not found".into()));
        }
        let key = Self::room_key_for(room)?;
        let Some(room_fd) = g.root_fd.open_at(&key)? else {
            return Ok(Vec::new());
        };
        let names = Self::scan_room_names(&room_fd)?;
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            let Ok(Some(adir)) = room_fd.open_at(&name) else {
                continue;
            };
            let Ok(meta) = load_meta(&adir, &name) else {
                continue;
            };
            let Some(latest) = meta.versions.last() else {
                continue;
            };
            out.push(ArtifactSummary {
                name: meta.name,
                mime: latest.meta.mime.clone(),
                latest_version: meta.latest_version,
                version_count: meta.versions.len() as u32,
                updated_at_ms: latest.meta.ts_ms,
                updated_by: latest.meta.author,
                size: latest.meta.size,
                added_lines: latest.meta.added_lines,
                removed_lines: latest.meta.removed_lines,
                summary: latest.meta.summary.clone(),
            });
        }
        out.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(out)
    }

    pub fn read(
        &self,
        room: &RoomRef,
        name: &str,
        version: Option<u32>,
        room_exists: impl FnOnce() -> bool,
    ) -> Result<ArtifactDocument, ArtifactError> {
        if !valid_artifact_name(name) {
            return Err(ArtifactError::Invalid("invalid artifact name".into()));
        }
        let g = self.lock_store()?;
        if !room_exists() {
            return Err(ArtifactError::NotFound("room or session not found".into()));
        }
        let key = Self::room_key_for(room)?;
        let Some(room_fd) = g.root_fd.open_at(&key)? else {
            return Err(ArtifactError::NotFound(format!(
                "artifact '{name}' not found"
            )));
        };
        let Some(adir) = room_fd.open_at(name)? else {
            return Err(ArtifactError::NotFound(format!(
                "artifact '{name}' not found"
            )));
        };
        let meta = load_meta(&adir, name)?;
        let target = version.unwrap_or(meta.latest_version);
        if target == 0 || target > meta.latest_version {
            return Err(ArtifactError::NotFound(format!(
                "artifact '{name}' version v{target} not found"
            )));
        }
        let ver = &meta.versions[(target - 1) as usize].meta;
        let content = load_blob(&adir, ver)?;
        Ok(doc_from(&meta, ver, content))
    }

    pub fn versions(
        &self,
        room: &RoomRef,
        name: &str,
        room_exists: impl FnOnce() -> bool,
    ) -> Result<ArtifactVersionsResult, ArtifactError> {
        if !valid_artifact_name(name) {
            return Err(ArtifactError::Invalid("invalid artifact name".into()));
        }
        let g = self.lock_store()?;
        if !room_exists() {
            return Err(ArtifactError::NotFound("room or session not found".into()));
        }
        let key = Self::room_key_for(room)?;
        let Some(room_fd) = g.root_fd.open_at(&key)? else {
            return Err(ArtifactError::NotFound(format!(
                "artifact '{name}' not found"
            )));
        };
        let Some(adir) = room_fd.open_at(name)? else {
            return Err(ArtifactError::NotFound(format!(
                "artifact '{name}' not found"
            )));
        };
        let meta = load_meta(&adir, name)?;
        let mime = meta
            .versions
            .last()
            .map(|v| v.meta.mime.clone())
            .unwrap_or_else(|| infer_mime_from_name(name).into());
        Ok(ArtifactVersionsResult {
            name: meta.name,
            mime,
            latest_version: meta.latest_version,
            versions: meta.versions.into_iter().map(|v| v.meta).collect(),
        })
    }

    pub fn write(
        &self,
        room: &RoomRef,
        req: WriteRequest<'_>,
        room_exists: impl FnOnce() -> bool,
    ) -> Result<WriteOutcome, ArtifactError> {
        if !valid_artifact_name(req.name) {
            return Err(ArtifactError::Invalid("invalid artifact name".into()));
        }
        if !fits_artifact_wire_budget(req.content) {
            return Err(ArtifactError::Limit(
                "artifact content exceeds 512 KiB / wire size limit".into(),
            ));
        }
        if let Some(m) = req.mime {
            if !valid_artifact_mime(m) {
                return Err(ArtifactError::Invalid("invalid artifact MIME type".into()));
            }
        }
        let summary = req
            .summary
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if let Some(s) = &summary {
            if !valid_artifact_summary(s) {
                return Err(ArtifactError::Invalid(
                    "artifact summary must be <= 256 bytes with no control characters".into(),
                ));
            }
        }

        let g = self.lock_store()?;
        if !room_exists() {
            return Err(ArtifactError::NotFound("room or session not found".into()));
        }
        let key = Self::room_key_for(room)?;
        let room_fd_opt = g.root_fd.open_at(&key)?;
        let existing_names = match &room_fd_opt {
            Some(rfd) => Self::scan_room_names(rfd)?,
            None => Vec::new(),
        };
        let lower = req.name.to_ascii_lowercase();
        let exact_exists = existing_names.iter().any(|n| n == req.name);
        if !exact_exists
            && existing_names
                .iter()
                .any(|n| n.to_ascii_lowercase() == lower)
        {
            return Err(ArtifactError::Conflict(format!(
                "an artifact with a conflicting case-insensitive name already exists for '{}'",
                req.name
            )));
        }

        let (adir, mut meta, action, mime, added_lines, removed_lines) = if exact_exists {
            let room_fd = room_fd_opt
                .ok_or_else(|| ArtifactError::Internal("room directory disappeared".into()))?;
            let adir = room_fd
                .open_at(req.name)?
                .ok_or_else(|| ArtifactError::Internal("artifact directory disappeared".into()))?;
            let meta = load_meta(&adir, req.name)?;
            if let Some(idem) = &req.idempotency {
                if let Some(prev) = meta.versions.iter().find(|v| {
                    v.idempotency
                        .as_ref()
                        .is_some_and(|i| i.req_id == idem.req_id)
                }) {
                    let prev_idem = prev.idempotency.as_ref().unwrap();
                    if prev_idem == idem {
                        let content = load_blob(&adir, &prev.meta)?;
                        let act = if prev.meta.version == 1 {
                            ArtifactAction::Created
                        } else if prev.meta.rolled_back_from.is_some() {
                            ArtifactAction::RolledBack
                        } else {
                            ArtifactAction::Updated
                        };
                        return Ok(WriteOutcome {
                            doc: doc_from(&meta, &prev.meta, content),
                            action: act,
                            replayed: true,
                        });
                    }
                    return Err(ArtifactError::Forbidden(
                        "request id already used with different payload or sender".into(),
                    ));
                }
            }
            match req.expected_version {
                Some(0) => {
                    return Err(ArtifactError::Conflict(format!(
                        "artifact '{}' already exists (latest is v{})",
                        req.name, meta.latest_version
                    )));
                }
                Some(exp) if exp != meta.latest_version => {
                    return Err(ArtifactError::Conflict(format!(
                        "version conflict: expected v{exp}, latest is v{}",
                        meta.latest_version
                    )));
                }
                _ => {}
            }
            if meta.versions.len() >= limits::MAX_VERSIONS as usize {
                return Err(ArtifactError::Limit(format!(
                    "maximum {} versions reached for '{}'",
                    limits::MAX_VERSIONS,
                    req.name
                )));
            }
            let prev_meta = &meta.versions.last().unwrap().meta;
            let prev_content = load_blob(&adir, prev_meta)?;
            let (added, removed) = line_diff_stats(&prev_content, req.content);
            let mime = req
                .mime
                .map(str::to_owned)
                .unwrap_or_else(|| prev_meta.mime.clone());
            (adir, meta, ArtifactAction::Updated, mime, added, removed)
        } else {
            if let Some(exp) = req.expected_version {
                if exp > 0 {
                    return Err(ArtifactError::Conflict(format!(
                        "artifact '{}' does not exist (expected v{exp})",
                        req.name
                    )));
                }
            }
            if existing_names.len() >= limits::MAX_ARTIFACTS_PER_ROOM {
                return Err(ArtifactError::Limit(format!(
                    "maximum {} artifacts per room reached",
                    limits::MAX_ARTIFACTS_PER_ROOM
                )));
            }
            let room_fd = match room_fd_opt {
                Some(rfd) => rfd,
                None => g.root_fd.open_or_create_at(&key)?,
            };
            let adir = room_fd.open_or_create_at(req.name)?;
            let (added, removed) = line_diff_stats("", req.content);
            let mime = req
                .mime
                .map(str::to_owned)
                .unwrap_or_else(|| infer_mime_from_name(req.name).to_owned());
            let meta = ArtifactMetaFile {
                v: ARTIFACT_V,
                name: req.name.to_owned(),
                latest_version: 0,
                versions: Vec::new(),
            };
            (adir, meta, ArtifactAction::Created, mime, added, removed)
        };

        let next_version = meta.latest_version + 1;
        let bytes = req.content.as_bytes();
        let entry = ArtifactVersionMeta {
            version: next_version,
            mime,
            author: req.author,
            ts_ms: now_ms(),
            size: bytes.len() as u64,
            sha256: sha256_hex(bytes),
            added_lines,
            removed_lines,
            summary,
            rolled_back_from: None,
        };
        adir.write_atomic_at(&blob_filename(next_version), bytes)?;
        meta.latest_version = next_version;
        meta.versions.push(StoredVersionMeta {
            meta: entry.clone(),
            idempotency: req.idempotency,
        });
        let meta_bytes = serde_json::to_vec(&meta)
            .map_err(|e| ArtifactError::Internal(format!("encode artifact metadata: {e}")))?;
        adir.write_atomic_at(META_FILE, &meta_bytes)?;

        Ok(WriteOutcome {
            doc: doc_from(&meta, &entry, req.content.to_owned()),
            action,
            replayed: false,
        })
    }

    pub fn rollback(
        &self,
        room: &RoomRef,
        req: RollbackRequest<'_>,
        room_exists: impl FnOnce() -> bool,
    ) -> Result<WriteOutcome, ArtifactError> {
        if !valid_artifact_name(req.name) {
            return Err(ArtifactError::Invalid("invalid artifact name".into()));
        }
        let summary = req
            .summary
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if let Some(s) = &summary {
            if !valid_artifact_summary(s) {
                return Err(ArtifactError::Invalid(
                    "artifact summary must be <= 256 bytes with no control characters".into(),
                ));
            }
        }

        let g = self.lock_store()?;
        if !room_exists() {
            return Err(ArtifactError::NotFound("room or session not found".into()));
        }
        let key = Self::room_key_for(room)?;
        let Some(room_fd) = g.root_fd.open_at(&key)? else {
            return Err(ArtifactError::NotFound(format!(
                "artifact '{}' not found",
                req.name
            )));
        };
        let Some(adir) = room_fd.open_at(req.name)? else {
            return Err(ArtifactError::NotFound(format!(
                "artifact '{}' not found",
                req.name
            )));
        };
        let mut meta = load_meta(&adir, req.name)?;
        if let Some(idem) = &req.idempotency {
            if let Some(prev) = meta.versions.iter().find(|v| {
                v.idempotency
                    .as_ref()
                    .is_some_and(|i| i.req_id == idem.req_id)
            }) {
                let prev_idem = prev.idempotency.as_ref().unwrap();
                if prev_idem == idem {
                    let content = load_blob(&adir, &prev.meta)?;
                    return Ok(WriteOutcome {
                        doc: doc_from(&meta, &prev.meta, content),
                        action: ArtifactAction::RolledBack,
                        replayed: true,
                    });
                }
                return Err(ArtifactError::Forbidden(
                    "request id already used with different payload or sender".into(),
                ));
            }
        }
        if let Some(exp) = req.expected_version {
            if exp != meta.latest_version {
                return Err(ArtifactError::Conflict(format!(
                    "version conflict: expected v{exp}, latest is v{}",
                    meta.latest_version
                )));
            }
        }
        if req.target_version == 0 || req.target_version > meta.latest_version {
            return Err(ArtifactError::NotFound(format!(
                "artifact '{}' version v{} not found",
                req.name, req.target_version
            )));
        }
        if meta.versions.len() >= limits::MAX_VERSIONS as usize {
            return Err(ArtifactError::Limit(format!(
                "maximum {} versions reached for '{}'",
                limits::MAX_VERSIONS,
                req.name
            )));
        }
        let target_meta = meta.versions[(req.target_version - 1) as usize]
            .meta
            .clone();
        let target_content = load_blob(&adir, &target_meta)?;
        let latest_meta = &meta.versions.last().unwrap().meta;
        let latest_content = load_blob(&adir, latest_meta)?;
        let (added_lines, removed_lines) = line_diff_stats(&latest_content, &target_content);

        let next_version = meta.latest_version + 1;
        let bytes = target_content.as_bytes();
        let entry = ArtifactVersionMeta {
            version: next_version,
            mime: target_meta.mime,
            author: req.author,
            ts_ms: now_ms(),
            size: bytes.len() as u64,
            sha256: sha256_hex(bytes),
            added_lines,
            removed_lines,
            summary,
            rolled_back_from: Some(req.target_version),
        };
        adir.write_atomic_at(&blob_filename(next_version), bytes)?;
        meta.latest_version = next_version;
        meta.versions.push(StoredVersionMeta {
            meta: entry.clone(),
            idempotency: req.idempotency,
        });
        let meta_bytes = serde_json::to_vec(&meta)
            .map_err(|e| ArtifactError::Internal(format!("encode artifact metadata: {e}")))?;
        adir.write_atomic_at(META_FILE, &meta_bytes)?;

        Ok(WriteOutcome {
            doc: doc_from(&meta, &entry, target_content),
            action: ArtifactAction::RolledBack,
            replayed: false,
        })
    }

    pub fn remove_room(&self, room: &RoomRef) -> Result<(), ArtifactError> {
        let g = self.lock_store()?;
        let key = Self::room_key_for(room)?;
        g.root_fd.remove_subtree_at(&key, 4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (tempfile::TempDir, ArtifactStore) {
        let tmp = tempfile::tempdir().unwrap();
        let store = ArtifactStore::open(tmp.path()).unwrap();
        (tmp, store)
    }

    fn sess_room() -> RoomRef {
        RoomRef::session("mx_0123456789abcdef", "s_abcdefghij")
    }

    #[test]
    fn create_update_versions_read_and_non_destructive_rollback() {
        let (_tmp, store) = temp_store();
        let room = sess_room();

        let v1 = store
            .write(
                &room,
                WriteRequest {
                    name: "plan.md",
                    content: "# Plan\nline1\nline2\n",
                    mime: None,
                    summary: Some("initial"),
                    expected_version: Some(0),
                    author: ArtifactAuthor::Agent,
                    idempotency: None,
                },
                || true,
            )
            .unwrap();
        assert_eq!(v1.action, ArtifactAction::Created);
        assert_eq!(v1.doc.version, 1);
        assert_eq!(v1.doc.mime, "text/markdown");
        assert_eq!((v1.doc.added_lines, v1.doc.removed_lines), (3, 0));

        // Duplicate create with expected_version=0 fails with Conflict
        let err = store
            .write(
                &room,
                WriteRequest {
                    name: "plan.md",
                    content: "x",
                    mime: None,
                    summary: None,
                    expected_version: Some(0),
                    author: ArtifactAuthor::User,
                    idempotency: None,
                },
                || true,
            )
            .unwrap_err();
        assert!(matches!(err, ArtifactError::Conflict(_)));

        // Case-insensitive collision fails with Conflict
        let err = store
            .write(
                &room,
                WriteRequest {
                    name: "PLAN.md",
                    content: "x",
                    mime: None,
                    summary: None,
                    expected_version: Some(0),
                    author: ArtifactAuthor::User,
                    idempotency: None,
                },
                || true,
            )
            .unwrap_err();
        assert!(matches!(err, ArtifactError::Conflict(_)));

        // Update to v2 with new MIME
        let v2 = store
            .write(
                &room,
                WriteRequest {
                    name: "plan.md",
                    content: "# Plan\nline1\nline3\nline4\n",
                    mime: Some("text/plain"),
                    summary: Some("edited"),
                    expected_version: Some(1),
                    author: ArtifactAuthor::User,
                    idempotency: None,
                },
                || true,
            )
            .unwrap();
        assert_eq!(v2.action, ArtifactAction::Updated);
        assert_eq!(v2.doc.version, 2);
        assert_eq!(v2.doc.mime, "text/plain");
        assert_eq!((v2.doc.added_lines, v2.doc.removed_lines), (2, 1));

        // Non-destructive rollback to v1 creates v3 and restores text/markdown
        let v3 = store
            .rollback(
                &room,
                RollbackRequest {
                    name: "plan.md",
                    target_version: 1,
                    expected_version: Some(2),
                    summary: Some("revert"),
                    author: ArtifactAuthor::User,
                    idempotency: None,
                },
                || true,
            )
            .unwrap();
        assert_eq!(v3.action, ArtifactAction::RolledBack);
        assert_eq!(v3.doc.version, 3);
        assert_eq!(v3.doc.latest_version, 3);
        assert_eq!(v3.doc.rolled_back_from, Some(1));
        assert_eq!(v3.doc.mime, "text/markdown");
        assert_eq!(v3.doc.content, "# Plan\nline1\nline2\n");

        // All 3 versions remain readable
        let vers = store.versions(&room, "plan.md", || true).unwrap();
        assert_eq!(vers.versions.len(), 3);
        assert_eq!(
            store.read(&room, "plan.md", Some(2), || true).unwrap().mime,
            "text/plain"
        );
        assert_eq!(store.count(&room), 1);
    }

    #[test]
    fn atomic_idempotency_replays_same_request_and_refuses_mismatch() {
        let (_tmp, store) = temp_store();
        let room = sess_room();
        let idem = StoredIdempotency {
            req_id: "ar_0123456789abcdef0123456789abcdef".into(),
            from_device: "dev-1".into(),
            from_fp: "a".repeat(64),
            req_sha256: "b".repeat(64),
        };
        let first = store
            .write(
                &room,
                WriteRequest {
                    name: "notes.md",
                    content: "hello",
                    mime: None,
                    summary: None,
                    expected_version: None,
                    author: ArtifactAuthor::User,
                    idempotency: Some(idem.clone()),
                },
                || true,
            )
            .unwrap();
        assert!(!first.replayed);
        assert_eq!(first.doc.version, 1);

        // Exact replay returns v1 without creating v2
        let replay = store
            .write(
                &room,
                WriteRequest {
                    name: "notes.md",
                    content: "hello",
                    mime: None,
                    summary: None,
                    expected_version: None,
                    author: ArtifactAuthor::User,
                    idempotency: Some(idem.clone()),
                },
                || true,
            )
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.doc.version, 1);
        assert_eq!(
            store
                .versions(&room, "notes.md", || true)
                .unwrap()
                .versions
                .len(),
            1
        );

        // Reusing req_id with different digest is refused
        let mut bad = idem;
        bad.req_sha256 = "c".repeat(64);
        let err = store
            .write(
                &room,
                WriteRequest {
                    name: "notes.md",
                    content: "other",
                    mime: None,
                    summary: None,
                    expected_version: None,
                    author: ArtifactAuthor::User,
                    idempotency: Some(bad),
                },
                || true,
            )
            .unwrap_err();
        assert!(matches!(err, ArtifactError::Forbidden(_)));
    }

    #[test]
    fn symlink_artifact_dir_and_deleted_room_reads_are_refused() {
        let (_tmp, store) = temp_store();
        let room_a = RoomRef::session("mx_0123456789abcdef", "s_aaaaaaaaaa");
        let room_b = RoomRef::session("mx_0123456789abcdef", "s_bbbbbbbbbb");

        store
            .write(
                &room_a,
                WriteRequest {
                    name: "secret.md",
                    content: "room A secret",
                    mime: None,
                    summary: None,
                    expected_version: Some(0),
                    author: ArtifactAuthor::Agent,
                    idempotency: None,
                },
                || true,
            )
            .unwrap();

        // Deleted room refuses list, read, and versions even before remove_room
        assert!(matches!(
            store.list(&room_a, || false),
            Err(ArtifactError::NotFound(_))
        ));
        assert!(matches!(
            store.read(&room_a, "secret.md", None, || false),
            Err(ArtifactError::NotFound(_))
        ));
        assert!(matches!(
            store.versions(&room_a, "secret.md", || false),
            Err(ArtifactError::NotFound(_))
        ));

        // Create room_b and plant a symlink room_b/secret.md -> room_a/secret.md
        let key_a = room_key(&room_a).unwrap();
        let key_b = room_key(&room_b).unwrap();
        let dir_b = store.root.join(&key_b);
        fs::DirBuilder::new().mode(0o700).create(&dir_b).unwrap();
        std::os::unix::fs::symlink(
            store.root.join(&key_a).join("secret.md"),
            dir_b.join("secret.md"),
        )
        .unwrap();

        assert!(store.read(&room_b, "secret.md", None, || true).is_err());
        assert!(store.versions(&room_b, "secret.md", || true).is_err());
        assert!(store
            .rollback(
                &room_b,
                RollbackRequest {
                    name: "secret.md",
                    target_version: 1,
                    expected_version: None,
                    summary: None,
                    author: ArtifactAuthor::User,
                    idempotency: None,
                },
                || true,
            )
            .is_err());
        assert!(store.list(&room_b, || true).unwrap().is_empty());

        // remove_room removes symlink without touching room_a
        store.remove_room(&room_b).unwrap();
        assert_eq!(
            store
                .read(&room_a, "secret.md", None, || true)
                .unwrap()
                .content,
            "room A secret"
        );
    }
}
