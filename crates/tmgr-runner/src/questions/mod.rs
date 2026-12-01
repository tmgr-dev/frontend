pub mod haiku;
pub mod rules;
mod store;
pub mod tail;

pub use store::{
    project_open_questions, question_id, Entry, MutationLock, Origin, Question, ScanLock,
    SessionFile, Settings, Status, Store, TurnInput, MAX_PER_SESSION,
};

use crate::attach::{locate, locate_unsandboxed_claude, Format, Source};
use rules::{clip_head, clip_tail, collapse, groups, groups_for_spans, Group};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tail::{locate_codex_rollout, Tailer, Turn};

const HAIKU_BACKOFF: Duration = Duration::from_secs(600);
const HAIKU_PER_ROUND: usize = 3;
const MAX_TAILS: usize = 64;

pub struct SessionSrc {
    pub id: String,
    pub format: Format,
    pub home: PathBuf,
    pub cwd: String,
    pub pid: u32,
    pub log_id: Option<String>,
    pub settled: bool,
    pub unsandboxed_ms: Option<u64>,
}

pub struct Scanner {
    store: Store,
    claude: Option<PathBuf>,
    workdir: PathBuf,
    timeout: Duration,
    tails: HashMap<String, Tailer>,
    haiku_off_until: Option<Instant>,
    allowed: Box<dyn Fn(Format) -> bool + Send>,
}

impl Scanner {
    pub fn new(
        store: Store,
        claude: Option<PathBuf>,
        workdir: PathBuf,
        allowed: impl Fn(Format) -> bool + Send + 'static,
    ) -> Scanner {
        Scanner {
            store,
            claude,
            workdir,
            timeout: haiku::TIMEOUT,
            tails: HashMap::new(),
            haiku_off_until: None,
            allowed: Box::new(allowed),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Scanner {
        self.timeout = timeout;
        self
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn forget_denied(&mut self) {
        let claude = (self.allowed)(Format::Claude);
        let codex = (self.allowed)(Format::Codex);
        self.tails.retain(|_, t| match t.format() {
            Format::Claude => claude,
            Format::Codex => codex,
        });
    }

    pub fn scan(&mut self, sources: &[SessionSrc], now_s: u64) -> bool {
        if self.tails.len() > MAX_TAILS {
            self.tails
                .retain(|id, _| sources.iter().any(|s| &s.id == id));
        }
        let mut budget = HAIKU_PER_ROUND;
        let mut changed = false;
        for src in sources {
            changed |= self.scan_one(src, now_s, &mut budget);
        }
        changed
    }

    fn scan_one(&mut self, src: &SessionSrc, now_s: u64, budget: &mut usize) -> bool {
        if !(self.allowed)(src.format) {
            self.tails.remove(&src.id);
            return false;
        }
        let Some(path) = transcript_path(src) else {
            return false;
        };
        let file = self.store.load(&src.id);
        let shown = path.to_string_lossy();
        let fresh = self.tails.get(&src.id).is_none_or(|t| {
            !t.is_for(&path) || (file.transcript == shown && file.offset > t.resume_offset())
        });
        if fresh {
            let resume = (file.transcript == shown).then_some(file.offset);
            self.tails.insert(
                src.id.clone(),
                Tailer::new(src.format, src.home.clone(), path.clone(), resume),
            );
        }
        let Some(tail) = self.tails.get_mut(&src.id) else {
            return false;
        };
        let turn = tail.poll(src.settled);
        let offset = tail.resume_offset();
        let classified = turn.map(|t| {
            let found = self.classify(src.format, &t, budget);
            (t, found)
        });
        if !(self.allowed)(src.format) {
            self.tails.remove(&src.id);
            return false;
        }
        let Ok(guard) = self.store.mutation_lock() else {
            self.tails.remove(&src.id);
            return false;
        };
        let mut file = self.store.load(&src.id);
        if !file.transcript.is_empty() && file.transcript != shown {
            self.tails.remove(&src.id);
            return false;
        }
        let marks = self.store.marks();
        let mut dirty = false;
        let mut added = false;
        if let Some((turn, found)) = classified {
            for (group, origin) in found {
                let text = group.label;
                let id = question_id(&src.id, turn.start, &text);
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
                    session: src.id.clone(),
                    text,
                    asked_s: now_s,
                    origin,
                    user: turn.user.clone(),
                    reply: turn.text.clone(),
                    item: group.item,
                    pos: u64::try_from(group.pos).unwrap_or(u64::MAX),
                    turn: turn.start,
                });
                dirty = true;
                added = true;
            }
        }
        if file.transcript.is_empty() {
            file.transcript = shown.into_owned();
            file.offset = offset;
            dirty = true;
        } else if file.transcript == shown && offset > file.offset {
            file.offset = offset;
            dirty = true;
        }
        if !(self.allowed)(src.format) {
            self.tails.remove(&src.id);
            return false;
        }
        if dirty
            && self
                .store
                .save_locked(&guard, &src.id, &file, now_s)
                .is_err()
        {
            self.tails.remove(&src.id);
            return false;
        }
        added
    }

    fn classify(
        &mut self,
        format: Format,
        turn: &Turn,
        budget: &mut usize,
    ) -> Vec<(Group, Origin)> {
        let mut out: Vec<(Group, Origin)> = turn
            .asked
            .iter()
            .map(|q| {
                let group = Group {
                    pos: 0,
                    label: q.clone(),
                    item: String::new(),
                };
                (group, Origin::Rule)
            })
            .collect();
        let rule = groups(&turn.text);
        if rule.is_empty() {
            return out;
        }
        let from_rule = |out: &mut Vec<(Group, Origin)>| {
            for g in &rule {
                if !out.iter().any(|(o, _)| o.label == g.label) {
                    out.push((g.clone(), Origin::Rule));
                }
            }
        };
        let usable = self.store.settings().haiku
            && *budget > 0
            && self.haiku_off_until.is_none_or(|t| Instant::now() >= t);
        let Some(bin) = self
            .claude
            .clone()
            .filter(|_| usable && (self.allowed)(format))
        else {
            from_rule(&mut out);
            return out;
        };
        *budget -= 1;
        let input = clip_tail(&turn.text, haiku::INPUT_CAP);
        match haiku::classify(&bin, &self.workdir, &input, self.timeout) {
            Ok(spans) => {
                for g in groups_for_spans(&turn.text, &spans) {
                    if !out.iter().any(|(o, _)| o.label == g.label) {
                        out.push((g, Origin::Haiku));
                    }
                }
            }
            Err(_) => {
                self.haiku_off_until = Some(Instant::now() + HAIKU_BACKOFF);
                from_rule(&mut out);
            }
        }
        out
    }
}

const UNSANDBOXED_SLACK_MS: u64 = 2000;

pub fn transcript_path(src: &SessionSrc) -> Option<PathBuf> {
    match src.format {
        Format::Claude if src.unsandboxed_ms.is_some() => {
            locate_unsandboxed_claude(&src.home, &src.cwd, src.pid, src.unsandboxed_ms?)
                .map(|(p, _)| p)
        }
        Format::Claude => {
            let source = Source {
                home: &src.home,
                format: src.format,
                cwd: &src.cwd,
                pid: src.pid,
                log_id: src.log_id.as_deref(),
            };
            locate(&source).map(|(p, _)| p)
        }
        Format::Codex if src.unsandboxed_ms.is_some() => {
            let min_ms = src.unsandboxed_ms?.saturating_sub(UNSANDBOXED_SLACK_MS);
            let fresh = |p: &PathBuf| {
                std::fs::symlink_metadata(p)
                    .ok()
                    .filter(|m| m.is_file())
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .is_some_and(|d| d.as_millis() as u64 >= min_ms)
            };
            #[cfg(target_os = "macos")]
            let from_pid =
                tail::locate_codex_rollout_for_pid(&src.home, src.pid, &src.cwd).filter(fresh);
            #[cfg(not(target_os = "macos"))]
            let from_pid: Option<PathBuf> = None;
            from_pid.or_else(|| {
                locate_codex_rollout(&src.home, src.log_id.as_deref(), &src.cwd).filter(fresh)
            })
        }
        Format::Codex => locate_codex_rollout(&src.home, src.log_id.as_deref(), &src.cwd),
    }
}

pub fn ago(now_s: u64, then_s: u64) -> String {
    let secs = now_s.saturating_sub(then_s);
    match secs {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86399 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86400),
    }
}

pub fn short_age(now_s: u64, then_s: u64) -> String {
    let secs = now_s.saturating_sub(then_s);
    match secs {
        0..=59 => "now".to_string(),
        60..=3599 => format!("{}m", secs / 60),
        3600..=86399 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86400),
    }
}

pub fn context_lines(reply: &str, question: &str) -> Vec<String> {
    let paras: Vec<&str> = reply
        .split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .collect();
    if paras.is_empty() {
        return Vec::new();
    }
    let probe: String = collapse(question)
        .chars()
        .take(30)
        .collect::<String>()
        .to_lowercase();
    let at = paras
        .iter()
        .position(|p| collapse(p).to_lowercase().contains(&probe))
        .unwrap_or(paras.len() - 1);
    let from = at.saturating_sub(1);
    let to = (at + 2).min(paras.len());
    let mut lines = Vec::new();
    for (i, p) in paras[from..to].iter().enumerate() {
        if i > 0 {
            lines.push(String::new());
        }
        lines.extend(p.lines().map(collapse));
    }
    lines
}

pub fn paste_text(q: &Question, now_s: u64) -> String {
    if !q.item.is_empty() {
        return format!(
            "> Earlier you asked ({}): \"{}\"\nAnswer: ",
            ago(now_s, q.asked_s),
            clip_head(&collapse(&q.item), 400)
        );
    }
    let question = collapse(&q.text);
    let context = context_lines(&q.reply, &q.text)
        .into_iter()
        .find(|l| {
            l.to_lowercase()
                .contains(&question.chars().take(30).collect::<String>().to_lowercase())
        })
        .map(|l| clip_head(&l, 160))
        .filter(|l| *l != question);
    let mut out = format!(
        "> Earlier you asked ({}): \"{}\"\n",
        ago(now_s, q.asked_s),
        question
    );
    if let Some(c) = context {
        out.push_str(&format!("> {c}\n"));
    }
    out.push_str("Answer: ");
    out
}

#[cfg(test)]
mod tests;
