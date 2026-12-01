use crate::wire::write_atomic;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use tmgr_ipc::dirs::{ensure_private_dir, questions_dir, QUESTIONS_LOCK};
use tmgr_ipc::proto::valid_session_id;

pub const MAX_PER_SESSION: usize = 200;
const MAX_FILES: usize = 512;
const MAX_FILE: u64 = 8 << 20;
const KEEP_S: u64 = 30 * 24 * 3600;
const MARKS: &str = "marks.jsonl";
const SETTINGS: &str = "settings.json";
const STORE_LOCK: &str = "store.lock";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Open,
    Answered,
    Ignored,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Answered => "answered",
            Status::Ignored => "ignored",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Rule,
    Haiku,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub session: String,
    pub text: String,
    pub asked_s: u64,
    pub origin: Origin,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub reply: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub item: String,
    #[serde(default)]
    pub pos: u64,
    #[serde(default)]
    pub turn: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    #[serde(flatten)]
    pub q: Question,
    pub status: Status,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionFile {
    pub transcript: String,
    pub offset: u64,
    pub questions: Vec<Question>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Mark {
    id: String,
    status: Status,
    at_s: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub haiku: bool,
}

#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

pub fn question_id(session: &str, start: u64, text: &str) -> String {
    let mut h = Sha256::new();
    h.update(session.as_bytes());
    h.update([0]);
    h.update(start.to_le_bytes());
    h.update([0]);
    h.update(text.as_bytes());
    h.finalize()[..6]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .and_then(|f| f.take(MAX_FILE).read_to_end(&mut buf))
        .ok()?;
    Some(buf)
}

pub struct ScanLock {
    _file: File,
}

pub struct MutationLock {
    _file: File,
}

#[derive(Clone, Debug)]
pub struct TurnInput {
    pub user: String,
    pub text: String,
    pub asked: Vec<String>,
    pub turn: u64,
    pub asked_s: u64,
}

fn clip_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    if max_bytes <= 3 {
        let mut end = max_bytes;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        return s[..end].to_string();
    }
    let mut end = max_bytes - 3;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", s[..end].trim_end())
}

pub fn project_open_questions(entries: Vec<Entry>) -> Vec<tmgr_ipc::chat::OpenQuestion> {
    let mut out = Vec::new();
    for e in entries {
        if e.status != Status::Open {
            continue;
        }
        if !tmgr_ipc::chat::valid_question_id(&e.q.id) {
            continue;
        }
        let text = clip_utf8_bytes(
            &super::rules::collapse(&e.q.text),
            tmgr_ipc::chat::limits::MAX_QUESTION_TEXT,
        );
        if text.is_empty() {
            continue;
        }
        let context = if e.q.item.is_empty() {
            String::new()
        } else {
            let cleaned: String =
                e.q.item
                    .chars()
                    .filter(|c| !c.is_control() || *c == '\n')
                    .collect();
            clip_utf8_bytes(cleaned.trim(), tmgr_ipc::chat::limits::MAX_QUESTION_CONTEXT)
        };
        let q = tmgr_ipc::chat::OpenQuestion {
            id: e.q.id,
            text,
            asked_s: e.q.asked_s,
            context,
        };
        if q.validate().is_ok() {
            out.push(q);
            if out.len() >= tmgr_ipc::chat::limits::MAX_OPEN_QUESTIONS {
                break;
            }
        }
    }
    out
}

impl Store {
    pub fn new(runner_dir: &Path) -> Store {
        Store {
            dir: questions_dir(runner_dir),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, session: &str) -> Option<PathBuf> {
        valid_session_id(session).then(|| self.dir.join(format!("{session}.json")))
    }

    pub fn try_lock(&self) -> std::io::Result<Option<ScanLock>> {
        ensure_private_dir(&self.dir)?;
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.dir.join(QUESTIONS_LOCK))?;
        let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        Ok((rc == 0).then_some(ScanLock { _file: f }))
    }

    pub fn mutation_lock(&self) -> std::io::Result<MutationLock> {
        ensure_private_dir(&self.dir)?;
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.dir.join(STORE_LOCK))?;
        loop {
            let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
            if rc == 0 {
                return Ok(MutationLock { _file: f });
            }
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }

    pub fn settings(&self) -> Settings {
        read_file(&self.dir.join(SETTINGS))
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, s: Settings) -> std::io::Result<()> {
        let _guard = self.mutation_lock()?;
        ensure_private_dir(&self.dir)?;
        let bytes = serde_json::to_vec(&s).map_err(std::io::Error::other)?;
        write_atomic(&self.dir.join(SETTINGS), &bytes)
    }

    pub fn load(&self, session: &str) -> SessionFile {
        self.path(session)
            .and_then(|p| read_file(&p))
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save_locked(
        &self,
        _lock: &MutationLock,
        session: &str,
        file: &SessionFile,
        now_s: u64,
    ) -> std::io::Result<()> {
        let path = self
            .path(session)
            .ok_or_else(|| std::io::Error::other("invalid session id"))?;
        ensure_private_dir(&self.dir)?;
        let mut file = file.clone();
        file.questions
            .retain(|q| q.asked_s.saturating_add(KEEP_S) > now_s);
        let excess = file.questions.len().saturating_sub(MAX_PER_SESSION);
        file.questions.drain(..excess);
        let bytes = serde_json::to_vec(&file).map_err(std::io::Error::other)?;
        write_atomic(&path, &bytes)
    }

    pub fn save(&self, session: &str, file: &SessionFile, now_s: u64) -> std::io::Result<()> {
        let guard = self.mutation_lock()?;
        self.save_locked(&guard, session, file, now_s)
    }

    fn mark_many_locked(
        &self,
        _lock: &MutationLock,
        ids: &[String],
        status: Status,
        now_s: u64,
    ) -> std::io::Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        ensure_private_dir(&self.dir)?;
        let mut buf = Vec::new();
        for id in ids {
            buf.push(b'\n');
            let line = serde_json::to_vec(&Mark {
                id: id.clone(),
                status,
                at_s: now_s,
            })
            .map_err(std::io::Error::other)?;
            buf.extend_from_slice(&line);
            buf.push(b'\n');
        }
        let mut f = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.dir.join(MARKS))?;
        f.write_all(&buf)?;
        Ok(ids.len())
    }

    pub fn mark(&self, id: &str, status: Status, now_s: u64) -> std::io::Result<()> {
        let guard = self.mutation_lock()?;
        self.mark_many_locked(&guard, &[id.to_string()], status, now_s)?;
        Ok(())
    }

    pub fn mark_many(&self, ids: &[String], status: Status, now_s: u64) -> std::io::Result<usize> {
        let guard = self.mutation_lock()?;
        self.mark_many_locked(&guard, ids, status, now_s)
    }

    pub fn ignore_all_open(&self, session: Option<&str>, now_s: u64) -> std::io::Result<usize> {
        let guard = self.mutation_lock()?;
        let ids: Vec<String> = self
            .entries(session)
            .into_iter()
            .filter(|e| e.status == Status::Open)
            .map(|e| e.q.id)
            .collect();
        self.mark_many_locked(&guard, &ids, Status::Ignored, now_s)
    }

    pub fn open_for_session(&self, session: &str) -> Vec<Entry> {
        self.entries(Some(session))
            .into_iter()
            .filter(|e| e.status == Status::Open)
            .collect()
    }

    pub fn has_question_in_session(&self, session: &str, id: &str) -> bool {
        self.load(session).questions.iter().any(|q| q.id == id)
    }

    pub fn ignore_if_open_in_session(
        &self,
        session: &str,
        id: &str,
        now_s: u64,
    ) -> std::io::Result<bool> {
        let guard = self.mutation_lock()?;
        let file = self.load(session);
        if !file.questions.iter().any(|q| q.id == id) {
            return Ok(false);
        }
        let marks = self.marks();
        if marks.get(id).copied().unwrap_or(Status::Open) == Status::Open {
            self.mark_many_locked(&guard, &[id.to_string()], Status::Ignored, now_s)?;
        }
        Ok(true)
    }

    pub fn ignore_open_ids(
        &self,
        session: Option<&str>,
        ids: &[String],
        now_s: u64,
    ) -> std::io::Result<Vec<String>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let guard = self.mutation_lock()?;
        let open: Vec<String> = self
            .entries(session)
            .into_iter()
            .filter(|e| e.status == Status::Open && ids.iter().any(|id| id == &e.q.id))
            .map(|e| e.q.id)
            .collect();
        self.mark_many_locked(&guard, &open, Status::Ignored, now_s)?;
        Ok(open)
    }

    pub fn record_batch(
        &self,
        session: &str,
        turns: &[TurnInput],
        checkpoint: Option<(&Path, u64)>,
        now_s: u64,
    ) -> std::io::Result<bool> {
        if !valid_session_id(session) {
            return Err(std::io::Error::other("invalid session id"));
        }
        let guard = self.mutation_lock()?;
        let mut file = self.load(session);
        let marks = self.marks();
        let mut dirty = false;
        let mut added = false;

        for turn in turns {
            let mut candidates: Vec<(String, String, usize)> = Vec::new();
            for q in &turn.asked {
                let text =
                    super::rules::clip_head(&super::rules::collapse(q), super::rules::MAX_LEN);
                if !text.is_empty() && !candidates.iter().any(|(t, _, _)| t == &text) {
                    candidates.push((text, String::new(), 0));
                }
            }
            for g in super::rules::groups(&turn.text) {
                if !candidates.iter().any(|(t, _, _)| t == &g.label) {
                    candidates.push((g.label, g.item, g.pos));
                }
            }
            let reply = super::rules::clip_tail(&turn.text, super::tail::REPLY_CAP);
            let user = super::rules::clip_head(&turn.user, super::tail::USER_CAP);
            for (text, item, pos) in candidates {
                let id = question_id(session, turn.turn, &text);
                let known = file.questions.iter().any(|q| {
                    q.id == id
                        || (q.text == text
                            && marks.get(&q.id).copied().unwrap_or(Status::Open) == Status::Open)
                });
                if known {
                    continue;
                }
                file.questions.push(Question {
                    id,
                    session: session.to_string(),
                    text,
                    asked_s: turn.asked_s,
                    origin: Origin::Rule,
                    user: user.clone(),
                    reply: reply.clone(),
                    item,
                    pos: u64::try_from(pos).unwrap_or(u64::MAX),
                    turn: turn.turn,
                });
                dirty = true;
                added = true;
            }
        }

        if let Some((path, offset)) = checkpoint {
            let shown = path.to_string_lossy();
            if file.transcript.is_empty() || file.transcript != shown {
                file.transcript = shown.into_owned();
                file.offset = offset;
                dirty = true;
            } else if offset > file.offset {
                file.offset = offset;
                dirty = true;
            }
        }

        if dirty {
            self.save_locked(&guard, session, &file, now_s)?;
        }
        Ok(added)
    }

    pub(crate) fn marks(&self) -> HashMap<String, Status> {
        let Some(buf) = read_file(&self.dir.join(MARKS)) else {
            return HashMap::new();
        };
        buf.split(|b| *b == b'\n')
            .filter_map(|l| serde_json::from_slice::<Mark>(l).ok())
            .map(|m| (m.id, m.status))
            .collect()
    }

    pub fn entries(&self, session: Option<&str>) -> Vec<Entry> {
        let marks = self.marks();
        let files: Vec<PathBuf> = match session {
            Some(s) => self.path(s).into_iter().collect(),
            None => std::fs::read_dir(&self.dir)
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.path())
                        .filter(|p| {
                            p.file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.starts_with("s_") && n.ends_with(".json"))
                        })
                        .take(MAX_FILES)
                        .collect()
                })
                .unwrap_or_default(),
        };
        let mut out: Vec<Entry> = files
            .iter()
            .filter_map(|p| read_file(p))
            .filter_map(|b| serde_json::from_slice::<SessionFile>(&b).ok())
            .flat_map(|f| f.questions)
            .map(|q| Entry {
                status: marks.get(&q.id).copied().unwrap_or(Status::Open),
                q,
            })
            .collect();
        out.sort_by(|a, b| {
            b.q.asked_s
                .cmp(&a.q.asked_s)
                .then(b.q.turn.cmp(&a.q.turn))
                .then(a.q.pos.cmp(&b.q.pos))
                .then(a.q.id.cmp(&b.q.id))
        });
        out
    }

    pub fn find(&self, prefix: &str) -> Result<Entry, String> {
        if prefix.len() < 4 {
            return Err("give at least 4 characters of the question id".into());
        }
        let mut hits: Vec<Entry> = self
            .entries(None)
            .into_iter()
            .filter(|e| e.q.id.starts_with(prefix))
            .collect();
        match hits.len() {
            0 => Err(format!("no question with id {prefix}")),
            1 => Ok(hits.remove(0)),
            _ => Err(format!("{prefix} matches several questions")),
        }
    }
}
