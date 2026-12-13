use super::folder_pick::{
    self, Act, DrawCtx, Env, FolderData, FolderMark, PKey, Picker, RemoteFolderReply,
    RemoteFolderReq, PICK_H,
};
use super::mouse::MouseEvent;
use super::palette::{esc_key, next_char, query_tail, Key};
use super::render::{dim, put};
use super::theme::colors;
use super::view::{contains, modal_width, MouseOut, ViewState};
use crate::sanitize::sanitize_text;
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, BorderType, Clear, Widget};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    #[default]
    Right,
    Below,
    Replace,
    Tab,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpawnKind {
    Agent { profile: String },
    Shell,
    Custom { line: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindOpt {
    pub id: String,
    pub label: String,
    pub spawn: SpawnKind,
    pub bypass: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskOpt {
    pub key: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewRequest {
    pub kind: SpawnKind,
    pub folder: String,
    pub name: Option<String>,
    pub place: Place,
    pub task: Option<String>,
    pub worktree: bool,
    pub checkpoints: Option<bool>,
    pub permission_cards: bool,
    pub bypass: bool,
    pub no_sandbox: bool,
    pub host: Option<String>,
    pub pin: Option<FollowerPin>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct FollowerPin(String);

impl FollowerPin {
    pub fn new(pin: String) -> Option<Self> {
        (!pin.is_empty()).then_some(Self(pin))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for FollowerPin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FollowerPin(<redacted>)")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostScope {
    pub repos: Vec<String>,
    pub agents: Vec<String>,
    pub remote_control: Option<bool>,
    pub allow_bypass: Option<bool>,
    pub allow_no_sandbox: Option<bool>,
    pub supports_permission_cards: bool,
    pub supports_checkpoints: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivAsk {
    pub word: &'static str,
    pub prompt: String,
    pub warnings: Vec<&'static str>,
}

pub type PrivGate = fn(bool, bool) -> Result<PrivAsk, (String, Option<String>)>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remembered {
    pub agent: String,
    pub bypass: bool,
    pub no_sandbox: bool,
    pub worktree: Option<bool>,
    pub permission_cards: Option<bool>,
    pub checkpoints: Option<bool>,
}

#[derive(Clone)]
pub struct TypedPrompt {
    before: Vec<String>,
    ask: PrivAsk,
    typed: String,
    cleared: bool,
    mask: bool,
    empty: bool,
    seen: Cell<Option<Instant>>,
}

impl std::fmt::Debug for TypedPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypedPrompt")
            .field("before", &self.before)
            .field("ask", &self.ask)
            .field("typed", &"<redacted>")
            .field("mask", &self.mask)
            .finish()
    }
}

#[derive(Clone, Debug)]
struct PrivPrompt {
    req: NewRequest,
    prompt: TypedPrompt,
}

impl std::ops::Deref for PrivPrompt {
    type Target = TypedPrompt;

    fn deref(&self) -> &TypedPrompt {
        &self.prompt
    }
}

impl std::ops::DerefMut for PrivPrompt {
    fn deref_mut(&mut self) -> &mut TypedPrompt {
        &mut self.prompt
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptKey {
    Editing,
    Cancel,
    Enter(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PastEdit {
    Editing,
    Cancel,
    Confirmed,
    Mismatch,
}

impl TypedPrompt {
    pub fn new(before: Vec<String>, ask: PrivAsk) -> TypedPrompt {
        TypedPrompt {
            before: before
                .iter()
                .map(|l| strip_control(&sanitize_text(l)))
                .collect(),
            ask,
            typed: String::new(),
            cleared: false,
            mask: false,
            empty: false,
            seen: Cell::new(None),
        }
    }

    fn pin(host: &str) -> TypedPrompt {
        let mut p = TypedPrompt::new(
            Vec::new(),
            PrivAsk {
                word: "",
                prompt: format!("Follower PIN for {}:", strip_control(&sanitize_text(host))),
                warnings: Vec::new(),
            },
        );
        p.mask = true;
        p
    }

    fn shown(&self) -> String {
        if self.mask {
            "\u{2022}".repeat(self.typed.chars().count())
        } else {
            strip_control(&self.typed)
        }
    }

    fn edit_pin(&mut self, data: &[u8]) -> PromptKey {
        if data.first() == Some(&0x1b) {
            return PromptKey::Editing;
        }
        self.empty = false;
        for c in String::from_utf8_lossy(data).chars() {
            match c {
                '\r' | '\n' => return PromptKey::Enter(!self.typed.is_empty()),
                '\x7f' | '\x08' => {
                    self.typed.pop();
                }
                '\x15' => self.typed.clear(),
                c if !c.is_control() && self.typed.chars().count() < MAX_PIN => self.typed.push(c),
                _ => {}
            }
        }
        PromptKey::Editing
    }

    fn refuse_batch(&mut self) {
        self.typed.clear();
        self.cleared = true;
    }

    fn edit(&mut self, data: &[u8]) -> PromptKey {
        if !data.is_empty() && data.iter().all(|&b| b == 0x1b) {
            return PromptKey::Cancel;
        }
        if self.mask {
            return self.edit_pin(data);
        }
        if !self.seen.get().is_some_and(|t| t.elapsed() >= PROMPT_DELAY) {
            return PromptKey::Editing;
        }
        let (c, used) = next_char(data);
        if data.is_empty() || used != data.len() {
            self.refuse_batch();
            return PromptKey::Editing;
        }
        self.cleared = false;
        match data[0] {
            b'\r' | b'\n' => return PromptKey::Enter(self.typed == self.ask.word),
            0x7f | 0x08 => {
                self.typed.pop();
            }
            0x15 => self.typed.clear(),
            _ => {
                if let Some(c) = c.filter(|c| !c.is_control()) {
                    if self.typed.chars().count() < MAX_TYPED {
                        self.typed.push(c);
                    }
                }
            }
        }
        PromptKey::Editing
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewEdit {
    Editing,
    Submit(NewRequest),
    Approve,
    ResumePast,
    Pins(Vec<String>),
    Cancel,
}

const MAX_FOLDER: usize = 512;
const MAX_COMMAND: usize = 512;
const MAX_NAME: usize = 64;
const MAX_TASK: usize = 128;
const MAX_TASK_OPTS: usize = 200;
const MAX_ENTRIES: usize = 500;
const MAX_WIDTH: u16 = 72;
const LABEL_W: u16 = 12;
const MAX_TYPED: usize = 32;
const MAX_PIN: usize = 128;
const PROMPT_DELAY: Duration = Duration::from_millis(300);
const START_LABEL: &str = "[ Start ]";

impl Place {
    const ALL: [Place; 4] = [Place::Tab, Place::Right, Place::Below, Place::Replace];

    fn label(self) -> &'static str {
        match self {
            Place::Right => "Right",
            Place::Below => "Below",
            Place::Replace => "Replace",
            Place::Tab => "New tab",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewField {
    Host,
    Kind,
    Task,
    Command,
    Folder,
    Name,
    Worktree,
    PermissionCards,
    Bypass,
    NoSandbox,
    Where,
    Checkpoints,
    Start,
}

#[derive(Clone, Debug)]
pub struct NewSession {
    pub hosts: Vec<String>,
    pub host: usize,
    pub scopes: HashMap<String, HostScope>,
    all_kinds: Vec<KindOpt>,
    local_folder: String,
    local_folders: Option<FolderData>,
    folder_is_remote: bool,
    pub kinds: Vec<KindOpt>,
    pub kind: usize,
    pub folder: String,
    pub command: String,
    pub name: String,
    pub place: Place,
    pub worktree: bool,
    pub permission_cards: bool,
    pub bypass: bool,
    pub no_sandbox: bool,
    remembered: bool,
    pub priv_gate: Option<PrivGate>,
    pub priv_lock: Option<String>,
    priv_prompt: Option<PrivPrompt>,
    pub error: Option<String>,
    pub error_hint: Option<String>,
    pub focus: NewField,
    pub taken_names: Vec<String>,
    pub task: String,
    pub tasks: Vec<TaskOpt>,
    pub task_at: usize,
    pub task_note: Option<String>,
    pub checkpoints: bool,
    pub review: Option<Vec<String>>,
    pub home: PathBuf,
    pub list_dir: fn(&Path) -> Vec<String>,
    pub browse_dir: fn(&Path) -> Vec<String>,
    pub folders: Option<FolderData>,
    picker: Option<Picker>,
    marks: HashMap<String, Option<FolderMark>>,
    mark_reqs: Vec<String>,
    remote_reqs: Vec<(String, RemoteFolderReq)>,
    remote_pending: Vec<RemoteFolderReq>,
    remote_dirs: HashMap<String, Vec<String>>,
    remote_order: VecDeque<String>,
}

const MAX_REMOTE_DIRS: usize = 64;

thread_local! {
    static REMOTE_DIRS: RefCell<HashMap<String, Vec<String>>> = RefCell::new(HashMap::new());
}

fn remote_list(path: &Path) -> Vec<String> {
    REMOTE_DIRS.with(|c| {
        c.borrow()
            .get(path.to_string_lossy().as_ref())
            .cloned()
            .unwrap_or_default()
    })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn strip_control(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

fn list_dirs(path: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    rd.take(MAX_ENTRIES)
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .map(|e| strip_control(&e.file_name().to_string_lossy()))
        .collect()
}

fn is_follower_ref(s: &str) -> bool {
    let digits = |t: &str| !t.is_empty() && t.len() <= 18 && t.bytes().all(|b| b.is_ascii_digit());
    s.strip_prefix('w')
        .and_then(|r| r.split_once(':'))
        .is_some_and(|(ws, id)| digits(ws) && digits(id))
}

fn looks_like_ref(s: &str) -> bool {
    let digits =
        |t: &str, max: usize| (1..=max).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = s.strip_prefix('#') {
        return digits(rest, 9);
    }
    match s.split_once('-') {
        Some((code, seq)) => {
            code.len() <= 10
                && code.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
                && code
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && digits(seq, 7)
        }
        None => digits(s, 9),
    }
}

fn expand_home(s: &str, home: &Path) -> PathBuf {
    if s == "~" {
        home.to_path_buf()
    } else if let Some(rest) = s.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(s)
    }
}

fn is_reserved_shell_name(name: &str) -> bool {
    name.strip_prefix("sh-")
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

fn common_prefix(names: &[&String]) -> String {
    let Some((first, rest)) = names.split_first() else {
        return String::new();
    };
    let mut prefix: Vec<char> = first.chars().collect();
    for n in rest {
        let keep = prefix
            .iter()
            .zip(n.chars())
            .take_while(|(a, b)| **a == *b)
            .count();
        prefix.truncate(keep);
    }
    prefix.into_iter().collect()
}

impl NewSession {
    pub fn with_error(mut self, msg: impl Into<String>, hint: Option<String>) -> Self {
        self.error = Some(msg.into());
        self.error_hint = hint;
        self
    }

    pub fn remote(&self) -> Option<&str> {
        self.host
            .checked_sub(1)
            .and_then(|i| self.hosts.get(i))
            .map(String::as_str)
    }

    fn remote_kinds(&self, link: &str) -> Vec<KindOpt> {
        let mut kinds: Vec<KindOpt> = self
            .all_kinds
            .iter()
            .filter(|k| matches!(k.spawn, SpawnKind::Agent { .. }))
            .cloned()
            .collect();
        if let Some(scope) = self.scopes.get(link) {
            for a in &scope.agents {
                if !kinds.iter().any(|k| match &k.spawn {
                    SpawnKind::Agent { profile } => profile == a,
                    _ => false,
                }) {
                    kinds.push(KindOpt {
                        id: format!("agent:{a}"),
                        label: strip_control(a),
                        spawn: SpawnKind::Agent { profile: a.clone() },
                        bypass: false,
                    });
                }
            }
        }
        kinds
    }

    pub fn remote_agent_disallowed(&self) -> Option<String> {
        let link = self.remote()?;
        let scope = self.scopes.get(link)?;
        let selected = match self.kinds.get(self.kind).map(|k| &k.spawn) {
            Some(SpawnKind::Agent { profile }) => profile.as_str(),
            _ => return None,
        };
        let host = strip_control(&sanitize_text(link));
        if scope.agents.is_empty() {
            return Some(format!(
                "{host}'s link scope allows no agents — on {host} run: tmgr link scope <leader> --agents all"
            ));
        }
        if !scope.agents.iter().any(|a| a == selected) {
            let mut next = scope.agents.clone();
            next.push(selected.to_string());
            let list = strip_control(&next.join(","));
            return Some(format!(
                "{selected} is not in {host}'s link scope — on {host} run: tmgr link scope <leader> --agents {list}"
            ));
        }
        None
    }

    fn remote_folders(&self, link: &str) -> Option<FolderData> {
        self.with_scope_repos(link, None)
    }

    fn with_scope_repos(&self, link: &str, data: Option<FolderData>) -> Option<FolderData> {
        let repos = self.scopes.get(link).map_or(&[][..], |s| &s.repos[..]);
        if repos.is_empty() && data.is_none() {
            return None;
        }
        let mut data = data.unwrap_or_default();
        for p in repos {
            if !data.recents.iter().any(|r| &r.path == p) {
                data.recents.push(folder_pick::RecentDir {
                    path: p.clone(),
                    ..Default::default()
                });
            }
        }
        Some(data)
    }

    fn eff_home(&self) -> PathBuf {
        match self.remote() {
            Some(link) => self
                .scopes
                .get(link)
                .and_then(|s| s.repos.first())
                .map_or_else(|| PathBuf::from("/"), PathBuf::from),
            None => self.home.clone(),
        }
    }

    fn queue_remote(&mut self, req: RemoteFolderReq) {
        let Some(link) = self.remote().map(str::to_string) else {
            return;
        };
        if !self.remote_pending.contains(&req) {
            self.remote_pending.push(req.clone());
            self.remote_reqs.push((link, req));
        }
    }

    fn queue_remote_lists(&mut self) {
        self.queue_remote(RemoteFolderReq::Projects);
        self.queue_remote(RemoteFolderReq::Worktrees);
    }

    fn reset_remote(&mut self) {
        self.remote_reqs.clear();
        self.remote_pending.clear();
        self.remote_dirs.clear();
        self.remote_order.clear();
    }

    fn cache_dir(&mut self, dir: String, entries: Vec<String>) {
        if self.remote_dirs.insert(dir.clone(), entries).is_none() {
            self.remote_order.push_back(dir);
            while self.remote_order.len() > MAX_REMOTE_DIRS {
                if let Some(old) = self.remote_order.pop_front() {
                    self.remote_dirs.remove(&old);
                }
            }
        }
    }

    fn apply_remote(
        &mut self,
        link: &str,
        req: &RemoteFolderReq,
        reply: Result<RemoteFolderReply, String>,
    ) {
        if self.remote() != Some(link) {
            return;
        }
        self.remote_pending.retain(|r| r != req);
        let reply = match reply {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(strip_control(&sanitize_text(&e)));
                self.error_hint = None;
                return;
            }
        };
        let waiting = self.folders.is_none();
        match reply {
            RemoteFolderReply::Projects(d) => {
                let mut d = d.cleaned();
                if let Some(old) = self.folders.as_ref().filter(|o| !o.worktrees.is_empty()) {
                    d.worktrees = old.worktrees.clone();
                }
                self.folders = self.with_scope_repos(link, Some(d));
            }
            RemoteFolderReply::Worktrees(w) => {
                if w.is_empty() && self.folders.is_none() {
                    return;
                }
                let mut d = self.folders.take().unwrap_or_default();
                d.worktrees = w;
                self.folders = Some(d.cleaned());
            }
            RemoteFolderReply::Pins(p) => {
                let mut d = self.folders.take().unwrap_or_default();
                d.pins = p;
                self.folders = Some(d.cleaned());
            }
            RemoteFolderReply::Browse { dir, entries } => {
                let dir = folder_pick::norm(&dir);
                let entries = folder_pick::clean_entries(entries);
                let asked = match req {
                    RemoteFolderReq::Browse(a) if folder_pick::norm(a) != dir => {
                        Some(folder_pick::norm(a))
                    }
                    _ => None,
                };
                if let Some(a) = &asked {
                    self.cache_dir(a.clone(), entries.clone());
                }
                self.cache_dir(dir.clone(), entries.clone());
                if let (Some(p), Some(d)) = (self.picker.as_mut(), self.folders.as_ref()) {
                    if p.mode == folder_pick::Mode::Browse
                        && (p.dir == dir || asked.as_ref() == Some(&p.dir))
                    {
                        p.entries = entries;
                        let n = p.rows(d, now_ms()).len();
                        p.sel = p.sel.min(n.saturating_sub(1));
                    }
                }
                return;
            }
        }
        if let (true, Some(p)) = (waiting, self.picker.as_mut()) {
            if p.mode == folder_pick::Mode::Path && p.saved.is_empty() && self.folder.is_empty() {
                p.mode = folder_pick::Mode::Recent;
            }
        }
    }

    fn apply_host(&mut self) {
        let was_remote = self.folder_is_remote;
        let now = self.remote().map(str::to_string);
        let selected = self.kinds.get(self.kind).map(|k| k.id.clone());
        if !was_remote && now.is_some() {
            self.local_folder = std::mem::take(&mut self.folder);
            self.local_folders = self.folders.take();
        }
        match &now {
            Some(link) => {
                self.kinds = self.remote_kinds(link);
                self.folder = self
                    .scopes
                    .get(link)
                    .and_then(|s| s.repos.first().cloned())
                    .unwrap_or_default();
                self.folders = self.remote_folders(link);
                self.browse_dir = remote_list;
                self.list_dir = remote_list;
            }
            None => {
                self.kinds = self.all_kinds.clone();
                if was_remote {
                    self.folder = std::mem::take(&mut self.local_folder);
                    self.folders = self.local_folders.take();
                }
                self.browse_dir = folder_pick::browse_dirs;
                self.list_dir = list_dirs;
            }
        }
        self.folder_is_remote = now.is_some();
        self.kind = selected
            .and_then(|id| self.kinds.iter().position(|k| k.id == id))
            .unwrap_or(0);
        self.picker = None;
        self.marks.clear();
        self.mark_reqs.clear();
        self.reset_remote();
        if now.is_some() {
            self.queue_remote_lists();
        }
        self.clear_privileges();
        self.clear_error();
        if !self.fields().contains(&self.focus) {
            self.focus = NewField::Kind;
        }
    }

    pub fn set_host(&mut self, host: usize) {
        if host <= self.hosts.len() && host != self.host {
            self.host = host;
            self.apply_host();
        }
    }

    pub fn refresh_scopes(&mut self, scopes: HashMap<String, HostScope>) {
        self.scopes = scopes;
        let Some(link) = self.remote().map(str::to_string) else {
            return;
        };
        let selected = self.kinds.get(self.kind).map(|k| k.id.clone());
        self.kinds = self.remote_kinds(&link);
        self.kind = selected
            .and_then(|id| self.kinds.iter().position(|k| k.id == id))
            .unwrap_or(0);
        let old = self.folders.take();
        self.folders = self.with_scope_repos(&link, old);
        if self.folder.is_empty() {
            self.folder = self
                .scopes
                .get(&link)
                .and_then(|s| s.repos.first().cloned())
                .unwrap_or_default();
        }
    }

    fn is_custom(&self) -> bool {
        self.kinds
            .get(self.kind)
            .is_some_and(|k| matches!(k.spawn, SpawnKind::Custom { .. }))
    }

    fn is_agent(&self) -> bool {
        self.kinds
            .get(self.kind)
            .is_some_and(|k| matches!(k.spawn, SpawnKind::Agent { .. }))
    }

    fn kind_bypass(&self) -> bool {
        self.kinds.get(self.kind).is_some_and(|k| k.bypass)
    }

    fn lock_of(&self, f: NewField) -> Option<String> {
        if let Some(link) = self.remote() {
            let host = strip_control(&sanitize_text(link));
            let scope = self.scopes.get(link);
            match f {
                NewField::PermissionCards => {
                    if let Some(s) = scope {
                        if !s.supports_permission_cards {
                            return Some(format!("update tmgr on {host}"));
                        }
                        if s.remote_control == Some(false) {
                            return Some(format!("disabled on {host}"));
                        }
                    }
                    return None;
                }
                NewField::Checkpoints => {
                    if let Some(s) = scope {
                        if !s.supports_checkpoints {
                            return Some(format!("update tmgr on {host}"));
                        }
                    }
                    return None;
                }
                NewField::Bypass => {
                    if let Some(s) = scope {
                        if s.remote_control == Some(false) || s.allow_bypass == Some(false) {
                            return Some(format!("disabled on {host}"));
                        }
                    }
                }
                NewField::NoSandbox => {
                    if let Some(s) = scope {
                        if s.remote_control == Some(false) || s.allow_no_sandbox == Some(false) {
                            return Some(format!("disabled on {host}"));
                        }
                    }
                }
                _ => return None,
            }
        } else if !matches!(f, NewField::Bypass | NewField::NoSandbox) {
            return None;
        }
        if let Some(reason) = &self.priv_lock {
            return Some(reason.clone());
        }
        if self.priv_gate.is_none() {
            return Some("unavailable".into());
        }
        (f == NewField::Bypass && !self.kind_bypass()).then(|| "no bypass mode".into())
    }

    fn remembered_line(&self) -> Option<String> {
        if !self.remembered {
            return None;
        }
        let what = match (self.bypass, self.no_sandbox) {
            (true, true) => "Bypass and no sandbox are",
            (true, false) => "Bypass is",
            (false, true) => "No sandbox is",
            (false, false) => return None,
        };
        Some(format!("{what} on, remembered from your last session"))
    }

    pub fn clear_privileges(&mut self) {
        self.bypass = false;
        self.no_sandbox = false;
        self.remembered = false;
        self.priv_prompt = None;
    }

    pub fn priv_prompt_open(&self) -> bool {
        self.priv_prompt.is_some()
    }

    pub fn task_matches(&self) -> Vec<&TaskOpt> {
        let query = self.task.trim();
        if query.is_empty() {
            return Vec::new();
        }
        let mut hits = tmgr_fuzzy::rank(query, self.tasks.iter().collect(), |t| {
            format!("{} {}", t.key, t.title)
        });
        if let Some(at) = hits.iter().position(|t| t.key.eq_ignore_ascii_case(query)) {
            let exact = hits.remove(at);
            hits.insert(0, exact);
        }
        hits
    }

    fn chosen_task(&self) -> Result<Option<String>, String> {
        let query = self.task.trim();
        if query.is_empty() || !self.is_agent() {
            return Ok(None);
        }
        let hits = self.task_matches();
        let exact = hits
            .first()
            .is_some_and(|t| t.key.eq_ignore_ascii_case(query));
        if looks_like_ref(query) && !exact {
            return Ok(Some(query.to_string()));
        }
        if let Some(t) = hits.get(self.task_at.min(hits.len().saturating_sub(1))) {
            return Ok(Some(t.key.clone()));
        }
        if looks_like_ref(query) {
            return Ok(Some(query.to_string()));
        }
        Err("no such task, type a key like TM-12 or #12".into())
    }

    fn fields(&self) -> Vec<NewField> {
        let mut f = Vec::new();
        if !self.hosts.is_empty() {
            f.push(NewField::Host);
        }
        f.push(NewField::Kind);
        if self.remote().is_some() {
            f.extend([
                NewField::Folder,
                NewField::Task,
                NewField::Name,
                NewField::PermissionCards,
                NewField::Bypass,
                NewField::NoSandbox,
                NewField::Where,
                NewField::Checkpoints,
                NewField::Start,
            ]);
            return f;
        }
        if self.is_custom() {
            f.push(NewField::Command);
        }
        f.push(NewField::Folder);
        if self.is_agent() {
            f.push(NewField::Task);
        }
        f.push(NewField::Name);
        if self.is_agent() {
            f.push(NewField::Worktree);
            f.push(NewField::PermissionCards);
            f.push(NewField::Bypass);
            f.push(NewField::NoSandbox);
        }
        f.extend([NewField::Where, NewField::Checkpoints, NewField::Start]);
        f
    }

    fn open_picker(&mut self) {
        if self.picker.is_some() {
            return;
        }
        let mut p = Picker::new();
        if self.folders.is_none() {
            p.saved = self.folder.clone();
            p.mode = folder_pick::Mode::Path;
        }
        self.focus = NewField::Folder;
        self.picker = Some(p);
        if self.remote().is_some() {
            self.queue_remote_lists();
        }
    }

    fn close_picker(&mut self) {
        if let Some(p) = self.picker.take() {
            if p.mode == folder_pick::Mode::Path {
                self.folder = p.saved;
            }
        }
    }

    fn picked(&mut self) {
        self.picker = None;
        let fields = self.fields();
        let at = fields.iter().position(|f| *f == NewField::Folder);
        if let Some(next) = at.and_then(|i| fields.get(i + 1)) {
            self.focus = *next;
        }
    }

    fn picker_live(&self) -> bool {
        self.picker.as_ref().is_some_and(Picker::live)
    }

    fn pick(&mut self, k: PKey, pins: &mut Option<Vec<String>>) {
        if let Act::Pins(p) = self.pick_key(k) {
            *pins = Some(p);
        }
    }

    fn pick_key(&mut self, k: PKey) -> Act {
        let (Some(mut p), Some(mut data)) = (self.picker.take(), self.folders.take()) else {
            return Act::Done;
        };
        let home = self.eff_home();
        let remote = self.remote().is_some();
        let old_pins = data.pins.clone();
        if remote {
            let dirs = std::mem::take(&mut self.remote_dirs);
            REMOTE_DIRS.with(|c| *c.borrow_mut() = dirs);
        }
        let act = p.key(
            k,
            &mut Env {
                folder: &mut self.folder,
                data: &mut data,
                home: &home,
                list: self.browse_dir,
                now: now_ms(),
            },
        );
        if remote {
            self.remote_dirs = REMOTE_DIRS.with(|c| std::mem::take(&mut *c.borrow_mut()));
            p.want_marks.clear();
            if p.mode == folder_pick::Mode::Browse && !self.remote_dirs.contains_key(&p.dir) {
                self.queue_remote(RemoteFolderReq::Browse(p.dir.clone()));
            }
            if let Act::Pins(new) = &act {
                let link = self.remote().map(str::to_string).unwrap_or_default();
                for n in new.iter().filter(|n| !old_pins.contains(n)) {
                    self.remote_reqs
                        .push((link.clone(), RemoteFolderReq::Pin(n.clone())));
                }
                for o in old_pins.iter().filter(|o| !new.contains(o)) {
                    self.remote_reqs
                        .push((link.clone(), RemoteFolderReq::Unpin(o.clone())));
                }
            }
        }
        for path in std::mem::take(&mut p.want_marks) {
            if !self.marks.contains_key(&path) {
                self.marks.insert(path.clone(), None);
                self.mark_reqs.push(path);
            }
        }
        self.picker = Some(p);
        self.folders = Some(data);
        if !matches!(act, Act::Fall | Act::Cancel) {
            self.clear_error();
        }
        act
    }

    fn clear_error(&mut self) {
        self.task_at = 0;
        self.error = None;
        self.error_hint = None;
    }

    fn text_field(&mut self) -> Option<(&mut String, usize)> {
        match self.focus {
            NewField::Task => Some((&mut self.task, MAX_TASK)),
            NewField::Command => Some((&mut self.command, MAX_COMMAND)),
            NewField::Folder if self.picker.is_some() => Some((&mut self.folder, MAX_FOLDER)),
            NewField::Name => Some((&mut self.name, MAX_NAME)),
            _ => None,
        }
    }

    fn push_char(&mut self, c: char) {
        if let Some((s, cap)) = self.text_field() {
            if s.chars().count() < cap {
                s.push(c);
                self.clear_error();
            }
        }
    }

    fn step(&mut self, down: bool) {
        let fields = self.fields();
        let at = fields.iter().position(|f| *f == self.focus).unwrap_or(0);
        let n = fields.len();
        let next = if down { (at + 1) % n } else { (at + n - 1) % n };
        self.focus = fields[next];
    }

    fn cycle(&mut self, forward: bool) {
        match self.focus {
            NewField::Host => {
                let n = self.hosts.len() + 1;
                let next = if forward {
                    (self.host + 1) % n
                } else {
                    (self.host + n - 1) % n
                };
                self.set_host(next);
            }
            NewField::Kind => {
                let n = self.kinds.len();
                if n > 0 {
                    self.kind = if forward {
                        (self.kind + 1) % n
                    } else {
                        (self.kind + n - 1) % n
                    };
                    self.bypass = false;
                    self.no_sandbox = false;
                    self.remembered = false;
                    self.clear_error();
                }
            }
            NewField::Task => {
                let n = self.task_matches().len();
                if n > 0 {
                    let at = self.task_at.min(n - 1);
                    self.clear_error();
                    self.task_at = if forward {
                        (at + 1) % n
                    } else {
                        (at + n - 1) % n
                    };
                }
            }
            NewField::Worktree => {
                self.worktree = !self.worktree;
                self.clear_error();
            }
            NewField::Checkpoints if self.lock_of(NewField::Checkpoints).is_none() => {
                self.checkpoints = !self.checkpoints;
                self.clear_error();
            }
            NewField::PermissionCards if self.lock_of(NewField::PermissionCards).is_none() => {
                self.permission_cards = !self.permission_cards;
                self.clear_error();
            }
            NewField::Bypass if self.lock_of(NewField::Bypass).is_none() => {
                self.bypass = !self.bypass;
                self.remembered = false;
                self.clear_error();
            }
            NewField::NoSandbox if self.lock_of(NewField::NoSandbox).is_none() => {
                self.no_sandbox = !self.no_sandbox;
                self.remembered = false;
                self.clear_error();
            }
            NewField::Where => {
                let at = Place::ALL
                    .iter()
                    .position(|p| *p == self.place)
                    .unwrap_or(0);
                let n = Place::ALL.len();
                let next = if forward {
                    (at + 1) % n
                } else {
                    (at + n - 1) % n
                };
                self.place = Place::ALL[next];
                self.clear_error();
            }
            _ => {}
        }
    }

    fn complete_folder(&mut self) -> bool {
        let folder = self.folder.clone();
        let Some(slash) = folder.rfind('/') else {
            if folder == "~" {
                self.folder.push('/');
                return true;
            }
            return false;
        };
        let (dir_part, prefix) = folder.split_at(slash + 1);
        let dir = expand_home(dir_part, &self.eff_home());
        if !dir.is_absolute() {
            return false;
        }
        let listed = if self.remote().is_some() {
            let key = folder_pick::norm(&dir.to_string_lossy());
            match self.remote_dirs.get(&key) {
                Some(v) => v.clone(),
                None => {
                    self.queue_remote(RemoteFolderReq::Browse(key));
                    return false;
                }
            }
        } else {
            (self.list_dir)(&dir)
        };
        let names: Vec<String> = listed
            .iter()
            .map(|n| strip_control(n))
            .filter(|n| !n.is_empty() && n.starts_with(prefix))
            .filter(|n| prefix.starts_with('.') || !n.starts_with('.'))
            .collect();
        let refs: Vec<&String> = names.iter().collect();
        let done = match names.len() {
            0 => return false,
            1 => format!("{dir_part}{}/", names[0]),
            _ => format!("{dir_part}{}", common_prefix(&refs)),
        };
        if done.chars().count() <= MAX_FOLDER && done.len() > self.folder.len() {
            self.folder = done;
            self.clear_error();
            return true;
        }
        false
    }

    fn submit(&mut self) -> Result<NewRequest, ()> {
        match self.validate() {
            Ok(req) => Ok(req),
            Err((field, msg)) => {
                self.focus = field;
                self.error = Some(msg.to_string());
                self.error_hint = None;
                Err(())
            }
        }
    }

    fn try_submit(&mut self) -> Option<NewRequest> {
        let req = self.submit().ok()?;
        if !req.bypass && !req.no_sandbox {
            return Some(req);
        }
        let asked = match self.priv_gate {
            Some(gate) => gate(req.bypass, req.no_sandbox),
            None => Err(("bypass and no sandbox are unavailable here".into(), None)),
        };
        match asked {
            Ok(ask) => {
                self.error = None;
                self.error_hint = None;
                self.priv_prompt = Some(PrivPrompt {
                    req,
                    prompt: TypedPrompt::new(Vec::new(), ask),
                });
            }
            Err((msg, hint)) => {
                self.error = Some(msg);
                self.error_hint = hint;
            }
        }
        None
    }

    fn validate_remote(&self, link: &str) -> Result<NewRequest, (NewField, String)> {
        let folder = self.folder.trim();
        let mut folder = folder.to_string();
        if !folder.is_empty() {
            if !folder.starts_with('/') || folder.chars().any(char::is_control) {
                return Err((
                    NewField::Folder,
                    format!("folder must be an absolute path on {}", strip_control(link)),
                ));
            }
            while folder.len() > 1 && folder.ends_with('/') {
                folder.pop();
            }
        }
        let kind = self
            .kinds
            .get(self.kind)
            .filter(|k| matches!(k.spawn, SpawnKind::Agent { .. }))
            .ok_or((
                NewField::Kind,
                "no agent available on that machine".to_string(),
            ))?;
        if let Some(reason) = self.remote_agent_disallowed() {
            return Err((NewField::Kind, reason));
        }
        let name = self.name.trim();
        if name.chars().count() > MAX_NAME {
            return Err((
                NewField::Name,
                format!("name is longer than {MAX_NAME} characters"),
            ));
        }
        if name.chars().any(char::is_control) {
            return Err((NewField::Name, "name has control characters".into()));
        }
        let raw_task = self.task.trim();
        let task = if raw_task.is_empty() {
            None
        } else if is_follower_ref(raw_task) || looks_like_ref(raw_task) {
            Some(raw_task.to_string())
        } else {
            let hits = self.task_matches();
            match hits.get(self.task_at.min(hits.len().saturating_sub(1))) {
                Some(hit) => Some(hit.key.clone()),
                None => {
                    return Err((
                        NewField::Task,
                        "type w<ws>:<id> for a task on that machine, or a key like TM-12"
                            .to_string(),
                    ))
                }
            }
        };
        let bypass = self.bypass && self.lock_of(NewField::Bypass).is_none();
        let no_sandbox = self.no_sandbox && self.lock_of(NewField::NoSandbox).is_none();
        let permission_cards = self.permission_cards
            && task.is_none()
            && !bypass
            && self.lock_of(NewField::PermissionCards).is_none()
            && self
                .scopes
                .get(link)
                .is_some_and(|s| s.supports_permission_cards);
        let checkpoints = self
            .lock_of(NewField::Checkpoints)
            .is_none()
            .then_some(self.checkpoints);
        Ok(NewRequest {
            kind: kind.spawn.clone(),
            folder,
            name: (!name.is_empty()).then(|| name.to_string()),
            place: self.place,
            task,
            worktree: false,
            checkpoints,
            permission_cards,
            bypass,
            no_sandbox,
            host: Some(link.to_string()),
            pin: None,
        })
    }

    fn validate(&self) -> Result<NewRequest, (NewField, String)> {
        if let Some(link) = self.remote() {
            return self.validate_remote(link);
        }
        let folder = self.folder.trim();
        if folder.is_empty() {
            return Err((NewField::Folder, "folder is required".into()));
        }
        let path = expand_home(folder, &self.home);
        if !path.is_absolute() {
            return Err((
                NewField::Folder,
                "folder must be an absolute path or start with ~".into(),
            ));
        }
        if !path.is_dir() {
            return Err((NewField::Folder, "no such folder".into()));
        }
        let mut folder = path.to_string_lossy().into_owned();
        while folder.len() > 1 && folder.ends_with('/') {
            folder.pop();
        }
        let kind = self
            .kinds
            .get(self.kind)
            .ok_or((NewField::Kind, "no session kind available".to_string()))?;
        let name = self.name.trim();
        if name.chars().count() > MAX_NAME {
            return Err((
                NewField::Name,
                format!("name is longer than {MAX_NAME} characters"),
            ));
        }
        if name.chars().any(char::is_control) {
            return Err((NewField::Name, "name has control characters".into()));
        }
        if !name.is_empty() {
            if self.taken_names.iter().any(|n| n == name) {
                return Err((
                    NewField::Name,
                    format!("a session is already named \"{name}\""),
                ));
            }
            if is_reserved_shell_name(name) && !matches!(kind.spawn, SpawnKind::Shell) {
                return Err((NewField::Name, "sh-N names are reserved for shells".into()));
            }
        }
        let task = self.chosen_task().map_err(|m| (NewField::Task, m))?;
        let spawn = match &kind.spawn {
            SpawnKind::Custom { .. } => {
                let line = self.command.trim();
                if line.is_empty() {
                    return Err((NewField::Command, "command is required".into()));
                }
                match shell_words::split(line) {
                    Ok(words) if !words.is_empty() => SpawnKind::Custom {
                        line: line.to_string(),
                    },
                    _ => return Err((NewField::Command, "command has unbalanced quotes".into())),
                }
            }
            other => other.clone(),
        };
        let bypass = self.is_agent() && self.bypass && self.lock_of(NewField::Bypass).is_none();
        let no_sandbox =
            self.is_agent() && self.no_sandbox && self.lock_of(NewField::NoSandbox).is_none();
        if task.is_some() && (bypass || no_sandbox) {
            return Err((
                NewField::Task,
                "a task start cannot use bypass or no sandbox; turn them off".into(),
            ));
        }
        Ok(NewRequest {
            kind: spawn,
            folder,
            name: (!name.is_empty()).then(|| name.to_string()),
            place: self.place,
            worktree: self.worktree && self.is_agent() && task.is_none(),
            permission_cards: self.permission_cards && self.is_agent() && task.is_none() && !bypass,
            bypass,
            no_sandbox,
            task,
            checkpoints: Some(self.checkpoints),
            host: None,
            pin: None,
        })
    }
}

struct Notes {
    remembered: Vec<String>,
    error: Vec<String>,
    hint: Vec<String>,
    help: Vec<String>,
}

impl Notes {
    fn help_h(&self) -> usize {
        self.help.len().max(1)
    }

    fn error_h(&self) -> usize {
        self.error.len().max(1)
    }

    fn hint_h(&self) -> usize {
        self.hint.len().max(1)
    }
}

fn wrap(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cw = 0usize;
    for word in text.split(' ') {
        let ww = word.width();
        if cw + usize::from(!cur.is_empty()) + ww <= width {
            if !cur.is_empty() {
                cur.push(' ');
                cw += 1;
            }
            cur.push_str(word);
            cw += ww;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        cw = 0;
        for c in word.chars() {
            let w = c.width().unwrap_or(0);
            if cw + w > width {
                lines.push(std::mem::take(&mut cur));
                cw = 0;
            }
            cur.push(c);
            cw += w;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            while last.width() + 1 > width {
                last.pop();
            }
            last.push('\u{2026}');
        }
    }
    lines
}

fn footer(ns: &NewSession) -> &'static str {
    if ns.task.trim().is_empty() || ns.remote().is_some() {
        "Enter starts, ^O folder, Ctrl+R resumes a past session, Esc cancels, Tab/Shift+Tab next/prev field"
    } else {
        "Enter shows the run to confirm, ^O folder, Esc cancels, Tab/Shift+Tab next/prev field"
    }
}

fn notes(ns: &NewSession, area_width: u16) -> Notes {
    let width = usize::from(modal_width(area_width, MAX_WIDTH))
        .saturating_sub(4)
        .max(1);
    let clean = |s: &Option<String>, max| {
        s.as_deref()
            .map(|t| wrap(&strip_control(&sanitize_text(t)), width, max))
            .unwrap_or_default()
    };
    let scope_hint = ns
        .error_hint
        .is_none()
        .then(|| ns.remote_agent_disallowed())
        .flatten();
    Notes {
        remembered: ns
            .remembered_line()
            .map(|t| wrap(&t, width, 2))
            .unwrap_or_default(),
        error: clean(&ns.error, 2),
        hint: clean(
            if ns.error_hint.is_some() {
                &ns.error_hint
            } else {
                &scope_hint
            },
            3,
        ),
        help: wrap(footer(ns), width, 4),
    }
}

fn prompt_lines(p: &TypedPrompt, area_width: u16) -> Vec<String> {
    let width = usize::from(modal_width(area_width, MAX_WIDTH))
        .saturating_sub(4)
        .max(1);
    let mut out: Vec<String> = p
        .before
        .iter()
        .flat_map(|l| wrap(l, width, 3))
        .chain(
            p.ask
                .warnings
                .iter()
                .flat_map(|w| wrap(w, width, usize::MAX)),
        )
        .collect();
    out.push(String::new());
    out.extend(wrap(&p.ask.prompt, width, 3));
    out
}

fn review_wrapped(lines: &[String], width: u16) -> Vec<String> {
    let width = usize::from(modal_width(width, MAX_WIDTH))
        .saturating_sub(4)
        .max(1);
    lines
        .iter()
        .flat_map(|l| wrap(&strip_control(&sanitize_text(l)), width, 3))
        .collect()
}

pub(crate) fn new_session_rect(area: Rect, ns: &NewSession) -> Rect {
    let n = notes(ns, area.width);
    let body = match (&ns.review, &ns.priv_prompt) {
        (Some(lines), _) => review_wrapped(lines, area.width).len() + 4,
        (None, Some(p)) => prompt_lines(p, area.width).len() + 4,
        (None, None) => {
            ns.fields().len() + n.remembered.len() + n.error_h() + n.hint_h() + n.help_h() + 5
        }
    };
    dialog_rect(area, body)
}

fn dialog_rect(area: Rect, body: usize) -> Rect {
    let w = modal_width(area.width, MAX_WIDTH);
    let h = u16::try_from(body).unwrap_or(u16::MAX).min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn inner(rect: Rect) -> Rect {
    rect.inner(Margin::new(2, 1))
}

fn field_rows(ns: &NewSession, inner: Rect) -> Vec<(NewField, Rect)> {
    if ns.review.is_some() || ns.priv_prompt.is_some() {
        return Vec::new();
    }
    ns.fields()
        .into_iter()
        .zip(0u16..)
        .map(|(f, k)| {
            (
                f,
                Rect::new(inner.x, inner.y.saturating_add(k), inner.width, 1),
            )
        })
        .filter(|(_, r)| r.y < inner.bottom())
        .collect()
}

fn value_x(row: Rect) -> u16 {
    row.x.saturating_add(LABEL_W)
}

fn value_avail(row: Rect) -> usize {
    usize::from(row.width.saturating_sub(LABEL_W))
}

fn option_spans(labels: &[String], sel: usize, avail: usize) -> Vec<(usize, u16, u16)> {
    let widths: Vec<usize> = labels.iter().map(|l| l.width() + 2).collect();
    let mut start = sel.min(labels.len().saturating_sub(1));
    while start > 0 && widths[start - 1..=sel].iter().sum::<usize>() + (sel - start + 1) <= avail {
        start -= 1;
    }
    let mut out = Vec::new();
    let mut x = 0usize;
    for (i, w) in widths.iter().enumerate().skip(start) {
        if x + w > avail {
            break;
        }
        out.push((i, x as u16, *w as u16));
        x += w + 1;
    }
    out
}

fn option_labels(ns: &NewSession, field: NewField) -> (Vec<String>, usize) {
    match field {
        NewField::Host => (
            std::iter::once("this machine".to_string())
                .chain(ns.hosts.iter().map(|h| strip_control(&sanitize_text(h))))
                .collect(),
            ns.host,
        ),
        NewField::Kind => (
            ns.kinds.iter().map(|k| strip_control(&k.label)).collect(),
            ns.kind,
        ),
        NewField::Worktree => (
            vec!["Off".to_string(), "On".to_string()],
            usize::from(ns.worktree),
        ),
        NewField::Checkpoints => (
            vec!["Off".to_string(), "On".to_string()],
            usize::from(ns.checkpoints),
        ),
        NewField::PermissionCards => (
            vec!["Off".to_string(), "On".to_string()],
            usize::from(ns.permission_cards && ns.lock_of(NewField::PermissionCards).is_none()),
        ),
        NewField::Bypass => (
            vec!["Off".to_string(), "On".to_string()],
            usize::from(ns.bypass),
        ),
        NewField::NoSandbox => (
            vec!["Off".to_string(), "On".to_string()],
            usize::from(ns.no_sandbox),
        ),
        _ => (
            Place::ALL.iter().map(|p| p.label().to_string()).collect(),
            Place::ALL.iter().position(|p| *p == ns.place).unwrap_or(0),
        ),
    }
}

fn field_label(f: NewField) -> &'static str {
    match f {
        NewField::Host => "Run on",
        NewField::Kind => "Kind",
        NewField::Task => "Task",
        NewField::Command => "Command",
        NewField::Folder => "Folder",
        NewField::Name => "Name",
        NewField::Where => "Where",
        NewField::Worktree => "Worktree",
        NewField::Checkpoints => "Rewind",
        NewField::PermissionCards => "Approvals",
        NewField::Bypass => "Bypass",
        NewField::NoSandbox => "No sandbox",
        NewField::Start => "",
    }
}

fn field_text(ns: &NewSession, f: NewField) -> Option<&str> {
    match f {
        NewField::Task => Some(&ns.task),
        NewField::Command => Some(&ns.command),
        NewField::Folder => Some(&ns.folder),
        NewField::Name => Some(&ns.name),
        _ => None,
    }
}

fn task_hint(ns: &NewSession) -> String {
    let hits = ns.task_matches();
    if ns.remote().is_some() {
        let q = ns.task.trim();
        if q.is_empty() {
            return "optional, w<ws>:<id> there or a key like TM-12".into();
        }
        if is_follower_ref(q) {
            return String::new();
        }
    }
    if ns.task.trim().is_empty() {
        return match &ns.task_note {
            Some(n) => strip_control(&sanitize_text(n)),
            None => "optional, type a key or words".into(),
        };
    }
    match hits.get(ns.task_at.min(hits.len().saturating_sub(1))) {
        Some(t) => format!(
            "  -> {} {} ({}/{})",
            strip_control(&sanitize_text(&t.key)),
            strip_control(&sanitize_text(&t.title)),
            ns.task_at.min(hits.len() - 1) + 1,
            hits.len()
        ),
        None => "  (no match)".into(),
    }
}

pub(crate) fn draw_new_session(buf: &mut Buffer, area: Rect, st: &ViewState) {
    let Some(ns) = &st.new_session else {
        return;
    };
    let rect = new_session_rect(area, ns);
    if rect.is_empty() {
        return;
    }
    Clear.render(rect, buf);
    Block::bordered()
        .border_type(BorderType::Rounded)
        .title(if ns.review.is_some() {
            " Start this run? "
        } else if ns.priv_prompt.is_some() {
            " Confirm "
        } else {
            " New session "
        })
        .render(rect, buf);
    let inner = inner(rect);
    if inner.is_empty() {
        return;
    }
    if let Some(lines) = &ns.review {
        let lines = review_wrapped(lines, area.width);
        for (i, text) in lines.iter().enumerate() {
            let y = inner.y.saturating_add(u16::try_from(i).unwrap_or(u16::MAX));
            if y < inner.bottom() {
                put(buf, inner.x, y, text, Style::new(), inner.width);
            }
        }
        let y = inner
            .y
            .saturating_add(u16::try_from(lines.len() + 1).unwrap_or(u16::MAX));
        if y < inner.bottom() {
            put(
                buf,
                inner.x,
                y,
                "y starts the run, Esc goes back",
                dim(),
                inner.width,
            );
        }
        return;
    }
    if let Some(p) = &ns.priv_prompt {
        let hint = if p.mask {
            "Enter sends, Esc goes back"
        } else {
            "Enter confirms, Esc goes back"
        };
        draw_typed(buf, inner, p, area.width, hint);
        return;
    }
    let rows = field_rows(ns, inner);
    for (f, row) in &rows {
        let focused = *f == ns.focus;
        let marker = if focused { "> " } else { "  " };
        let label_style = if focused {
            Style::new().add_modifier(Modifier::BOLD)
        } else {
            dim()
        };
        put(buf, row.x, row.y, marker, label_style, row.width);
        put(
            buf,
            row.x + 2,
            row.y,
            field_label(*f),
            label_style,
            row.width.saturating_sub(2),
        );
        let x = value_x(*row);
        let avail = value_avail(*row);
        match f {
            NewField::Bypass
            | NewField::NoSandbox
            | NewField::PermissionCards
            | NewField::Checkpoints
                if ns.lock_of(*f).is_some() =>
            {
                let reason = ns.lock_of(*f).unwrap_or_default();
                put(
                    buf,
                    x,
                    row.y,
                    &format!(" locked: {}", strip_control(&sanitize_text(&reason))),
                    dim(),
                    row.right().saturating_sub(x),
                );
            }
            NewField::Host
            | NewField::Kind
            | NewField::Where
            | NewField::Worktree
            | NewField::Checkpoints
            | NewField::PermissionCards
            | NewField::Bypass
            | NewField::NoSandbox => {
                let (labels, sel) = option_labels(ns, *f);
                for (i, off, w) in option_spans(&labels, sel, avail) {
                    let style = if i == sel {
                        let on = Style::new().add_modifier(Modifier::REVERSED);
                        if sel == 1 && matches!(f, NewField::Bypass | NewField::NoSandbox) {
                            on.fg(colors().bad)
                        } else {
                            on
                        }
                    } else {
                        Style::new()
                    };
                    put(buf, x + off, row.y, &format!(" {} ", labels[i]), style, w);
                }
            }
            NewField::Start => {
                let style = if focused {
                    Style::new().add_modifier(Modifier::REVERSED)
                } else {
                    Style::new()
                };
                put(
                    buf,
                    x,
                    row.y,
                    START_LABEL,
                    style,
                    row.right().saturating_sub(x),
                );
            }
            _ => {
                let text = strip_control(field_text(ns, *f).unwrap_or(""));
                let tail = query_tail(&text, avail.saturating_sub(1));
                put(
                    buf,
                    x,
                    row.y,
                    tail,
                    Style::new(),
                    row.right().saturating_sub(x),
                );
                if *f == NewField::Task {
                    let used = tail.width() as u16;
                    let hx = x.saturating_add(used);
                    put(
                        buf,
                        hx,
                        row.y,
                        &task_hint(ns),
                        dim(),
                        row.right().saturating_sub(hx),
                    );
                }
            }
        }
    }
    let base = u16::try_from(ns.fields().len()).unwrap_or(u16::MAX);
    let line = |k: usize| {
        inner
            .y
            .saturating_add(base)
            .saturating_add(u16::try_from(k).unwrap_or(u16::MAX))
    };
    let bottom = inner.bottom();
    let n = notes(ns, area.width);
    for (i, text) in n.remembered.iter().enumerate() {
        if line(1 + i) < bottom {
            put(
                buf,
                inner.x,
                line(1 + i),
                text,
                Style::new().fg(colors().bad),
                inner.width,
            );
        }
    }
    let error_at = 1 + n.remembered.len();
    for (i, text) in n.error.iter().enumerate() {
        if line(error_at + i) < bottom {
            put(
                buf,
                inner.x,
                line(error_at + i),
                text,
                Style::new().fg(colors().bad),
                inner.width,
            );
        }
    }
    let hint_at = error_at + n.error_h();
    for (i, text) in n.hint.iter().enumerate() {
        if line(hint_at + i) < bottom {
            put(buf, inner.x, line(hint_at + i), text, dim(), inner.width);
        }
    }
    let help_at = hint_at + n.hint_h();
    for (i, text) in n.help.iter().enumerate() {
        if line(help_at + i) < bottom {
            put(buf, inner.x, line(help_at + i), text, dim(), inner.width);
        }
    }
    draw_modal(buf, area, ns);
}

fn modal_rect(area: Rect) -> Rect {
    Rect::new(area.x, area.y, area.width, (PICK_H + 2).min(area.height))
}

fn modal_compact(rect: Rect) -> bool {
    rect.height < PICK_H + 2 || rect.width < 24
}

fn compact_field(ns: &NewSession, p: &Picker) -> (&'static str, String) {
    match p.mode {
        folder_pick::Mode::Search => ("Find> ", strip_control(&p.query)),
        folder_pick::Mode::Path => ("Path> ", strip_control(&ns.folder)),
        _ => ("Folder: ", strip_control(&ns.folder)),
    }
}

fn draw_modal_compact(buf: &mut Buffer, area: Rect, ns: &NewSession, p: &Picker) {
    if area.is_empty() {
        return;
    }
    let row = Rect::new(area.x, area.y, area.width, 1);
    Clear.render(row, buf);
    let (label, text) = compact_field(ns, p);
    let tail = query_tail(
        &text,
        usize::from(row.width).saturating_sub(label.len() + 1),
    );
    put(
        buf,
        row.x,
        row.y,
        &format!("{label}{tail}"),
        Style::new().add_modifier(Modifier::BOLD),
        row.width,
    );
}

fn draw_modal(buf: &mut Buffer, area: Rect, ns: &NewSession) {
    let Some(p) = ns.picker.as_ref() else {
        return;
    };
    let rect = modal_rect(area);
    if modal_compact(rect) {
        draw_modal_compact(buf, area, ns, p);
        return;
    }
    Clear.render(rect, buf);
    Block::bordered()
        .border_type(BorderType::Rounded)
        .title(" Folder ")
        .render(rect, buf);
    let inner = rect.inner(Margin::new(1, 1));
    if let (true, Some(data)) = (p.live(), ns.folders.as_ref()) {
        folder_pick::draw(
            buf,
            inner,
            p,
            &DrawCtx {
                data,
                marks: &ns.marks,
                home: &ns.eff_home(),
                now: now_ms(),
            },
        );
        return;
    }
    put(
        buf,
        inner.x,
        inner.y,
        "Path",
        Style::new().add_modifier(Modifier::BOLD),
        inner.width,
    );
    let text = strip_control(&ns.folder);
    let tail = query_tail(&text, usize::from(inner.width).saturating_sub(3));
    put(
        buf,
        inner.x,
        inner.y + 1,
        &format!("> {tail}"),
        Style::new(),
        inner.width,
    );
    put(
        buf,
        inner.x,
        inner.y + PICK_H - 1,
        "Tab completes  Enter picks  Esc back",
        dim(),
        inner.width,
    );
}

fn draw_typed(buf: &mut Buffer, inner: Rect, p: &TypedPrompt, area_width: u16, hint: &str) {
    if p.seen.get().is_none() {
        p.seen.set(Some(Instant::now()));
    }
    let lines = prompt_lines(p, area_width);
    for (i, text) in lines.iter().enumerate() {
        let y = inner.y.saturating_add(u16::try_from(i).unwrap_or(u16::MAX));
        if y < inner.bottom() {
            put(buf, inner.x, y, text, Style::new(), inner.width);
        }
    }
    let y = inner
        .y
        .saturating_add(u16::try_from(lines.len()).unwrap_or(u16::MAX));
    if y < inner.bottom() {
        put(
            buf,
            inner.x,
            y,
            &format!("> {}", p.shown()),
            Style::new(),
            inner.width,
        );
    }
    if y.saturating_add(1) < inner.bottom() {
        let (text, style) = if p.empty {
            ("The PIN cannot be empty.", Style::new().fg(colors().bad))
        } else if p.cleared {
            (
                "Type one key at a time; input was cleared.",
                Style::new().fg(colors().bad),
            )
        } else {
            (hint, dim())
        };
        put(buf, inner.x, y + 1, text, style, inner.width);
    }
}

fn typed_cursor(p: &TypedPrompt, inner: Rect, area_width: u16) -> (u16, u16) {
    let y = inner
        .y
        .saturating_add(u16::try_from(prompt_lines(p, area_width).len()).unwrap_or(u16::MAX));
    let x = inner.x.saturating_add(2 + p.shown().width() as u16);
    (
        x.min(inner.right().saturating_sub(1)),
        y.min(inner.bottom().saturating_sub(1)),
    )
}

pub(crate) fn draw_past_prompt(buf: &mut Buffer, area: Rect, st: &ViewState) {
    let Some(p) = &st.past_prompt else {
        return;
    };
    let rect = past_prompt_rect(area, p);
    if rect.is_empty() {
        return;
    }
    Clear.render(rect, buf);
    Block::bordered()
        .border_type(BorderType::Rounded)
        .title(" Confirm ")
        .render(rect, buf);
    let inner = inner(rect);
    if !inner.is_empty() {
        draw_typed(buf, inner, p, area.width, "Enter confirms, Esc cancels");
    }
}

pub(crate) fn past_prompt_cursor(p: &TypedPrompt, area: Rect) -> Option<(u16, u16)> {
    let inner = inner(past_prompt_rect(area, p));
    (!inner.is_empty()).then(|| typed_cursor(p, inner, area.width))
}

fn past_prompt_rect(area: Rect, p: &TypedPrompt) -> Rect {
    dialog_rect(area, prompt_lines(p, area.width).len() + 4)
}

pub(crate) fn new_session_cursor(ns: &NewSession, area: Rect) -> Option<(u16, u16)> {
    let rect = new_session_rect(area, ns);
    let inner = inner(rect);
    if rect.is_empty() || inner.is_empty() || ns.review.is_some() {
        return None;
    }
    if let Some(p) = &ns.priv_prompt {
        return Some(typed_cursor(p, inner, area.width));
    }
    if let Some(p) = ns.picker.as_ref() {
        if modal_compact(modal_rect(area)) {
            if area.is_empty() {
                return None;
            }
            let (label, text) = compact_field(ns, p);
            let w = query_tail(
                &text,
                usize::from(area.width).saturating_sub(label.len() + 1),
            )
            .width();
            let x = area.x.saturating_add((label.len() + w) as u16);
            return Some((x.min(area.right().saturating_sub(1)), area.y));
        }
        let m = modal_rect(area).inner(Margin::new(1, 1));
        if m.is_empty() {
            return None;
        }
        let max_x = m.right().saturating_sub(1);
        return match p.mode {
            folder_pick::Mode::Search => {
                let x = m.x + 8 + strip_control(&p.query).width() as u16;
                Some((x.min(max_x), m.y))
            }
            folder_pick::Mode::Path => {
                let x = m.x + 2 + strip_control(&ns.folder).width() as u16;
                Some((x.min(max_x), m.y + 1))
            }
            _ => None,
        };
    }
    let (_, row) = field_rows(ns, inner)
        .into_iter()
        .find(|(f, _)| *f == ns.focus)?;
    let text = strip_control(field_text(ns, ns.focus)?);
    let avail = value_avail(row);
    let w = query_tail(&text, avail.saturating_sub(1)).width();
    let x = value_x(row).saturating_add(w as u16);
    Some((x.min(row.right().saturating_sub(1)), row.y))
}

impl ViewState {
    pub fn open_new_session(&mut self, folder: String, kinds: Vec<KindOpt>, home: PathBuf) {
        let kind = self
            .new_kind
            .as_ref()
            .and_then(|id| kinds.iter().position(|k| &k.id == id))
            .unwrap_or(0);
        self.palette = None;
        self.help = false;
        self.confirm = None;
        self.rename = None;
        self.sidebar_focus = None;
        self.new_session = Some(NewSession {
            hosts: self.machines.iter().map(|m| m.name.clone()).collect(),
            host: 0,
            scopes: self.host_scopes.clone(),
            all_kinds: kinds.clone(),
            local_folder: String::new(),
            local_folders: None,
            folder_is_remote: false,
            kinds,
            kind,
            folder,
            command: String::new(),
            name: String::new(),
            place: self.new_place.unwrap_or_default(),
            worktree: self.worktree_default,
            permission_cards: self.permission_cards_default,
            bypass: false,
            no_sandbox: false,
            remembered: false,
            priv_gate: self.priv_gate,
            priv_lock: self.privileged_lock.clone(),
            priv_prompt: None,
            error: None,
            error_hint: None,
            focus: NewField::Kind,
            taken_names: self.sessions.iter().map(|s| s.name.clone()).collect(),
            task: String::new(),
            tasks: self.new_tasks.clone(),
            task_at: 0,
            task_note: self.new_tasks_note.clone(),
            checkpoints: self.cp.form_default,
            review: None,
            home,
            list_dir: list_dirs,
            browse_dir: folder_pick::browse_dirs,
            folders: self.new_folders.clone(),
            picker: None,
            marks: HashMap::new(),
            mark_reqs: Vec::new(),
            remote_reqs: Vec::new(),
            remote_pending: Vec::new(),
            remote_dirs: HashMap::new(),
            remote_order: VecDeque::new(),
        });
        if let Some(ns) = self.new_session.as_mut().filter(|n| n.folder.is_empty()) {
            ns.open_picker();
        }
    }

    pub fn apply_remembered(&mut self, r: &Remembered) {
        let Some(ns) = self.new_session.as_mut().filter(|n| n.remote().is_none()) else {
            return;
        };
        if let Some(v) = r.worktree {
            ns.worktree = v;
        }
        if let Some(v) = r.permission_cards {
            ns.permission_cards = v;
        }
        if let Some(v) = r.checkpoints {
            ns.checkpoints = v;
        }
        if !r.bypass && !r.no_sandbox {
            return;
        }
        let clean = |t: &str| strip_control(&sanitize_text(t));
        let agent = clean(&r.agent);
        let selected = ns
            .kinds
            .get(ns.kind)
            .filter(|_| ns.is_agent())
            .map(|k| k.id.as_str());
        let mut off = Vec::new();
        let mut reason = String::new();
        let wrong_agent = selected != Some(r.agent.as_str());
        if wrong_agent {
            off.extend([
                r.bypass.then_some("bypass"),
                r.no_sandbox.then_some("no sandbox"),
            ]);
        } else {
            for (wanted, field, name) in [
                (r.bypass, NewField::Bypass, "bypass"),
                (r.no_sandbox, NewField::NoSandbox, "no sandbox"),
            ] {
                if !wanted {
                    continue;
                }
                match ns.lock_of(field) {
                    None => {
                        if field == NewField::Bypass {
                            ns.bypass = true;
                        } else {
                            ns.no_sandbox = true;
                        }
                        ns.remembered = true;
                    }
                    Some(lock) => {
                        off.push(Some(name));
                        reason = if lock == "no bypass mode" {
                            "this agent has no bypass mode".into()
                        } else {
                            format!("locked: {}", clean(&lock))
                        };
                    }
                }
            }
        }
        let off: Vec<&str> = off.into_iter().flatten().collect();
        if off.is_empty() {
            return;
        }
        let (names, verb, pronoun) = match off.as_slice() {
            [one] => (one.to_string(), "is", "it was"),
            _ => (off.join(" and "), "are", "they were"),
        };
        if wrong_agent {
            reason = if agent.is_empty() {
                format!("{pronoun} set for a different agent")
            } else {
                format!("{pronoun} set for {agent}")
            };
        }
        ns.error_hint = Some(format!("Remembered {names} {verb} off: {reason}"));
    }

    pub fn set_new_tasks(&mut self, mut tasks: Vec<TaskOpt>, note: Option<String>) {
        tasks.truncate(MAX_TASK_OPTS);
        self.new_tasks = tasks;
        self.new_tasks_note = note;
        if let Some(ns) = self.new_session.as_mut() {
            ns.tasks = self.new_tasks.clone();
            ns.task_note = self.new_tasks_note.clone();
        }
    }

    pub fn review_fits(&self, area: Rect) -> bool {
        self.new_session
            .as_ref()
            .and_then(|ns| ns.review.as_ref())
            .is_some_and(|lines| {
                review_wrapped(lines, area.width).len() + 4 <= usize::from(area.height)
            })
    }

    pub fn refuse_priv_batch(&mut self, forwards: usize) -> bool {
        let Some(p) = self
            .new_session
            .as_mut()
            .and_then(|n| n.priv_prompt.as_mut().map(|p| &mut p.prompt))
            .or(self.past_prompt.as_mut())
            .filter(|p| forwards > 1 && !p.mask)
        else {
            return false;
        };
        p.refuse_batch();
        true
    }

    pub fn priv_prompt_fits(&self, area: Rect) -> bool {
        self.new_session
            .as_ref()
            .and_then(|ns| ns.priv_prompt.as_ref())
            .is_some_and(|p| prompt_lines(p, area.width).len() + 4 <= usize::from(area.height))
    }

    pub fn review_new_session(&mut self, mut ns: NewSession, lines: Vec<String>) {
        ns.picker = None;
        ns.review = Some(lines);
        self.new_session = Some(ns);
    }

    pub fn reopen_new_session(&mut self, mut ns: NewSession) {
        ns.picker = None;
        self.new_session = Some(ns);
    }

    pub fn take_remote_folder_reqs(&mut self) -> Vec<(String, folder_pick::RemoteFolderReq)> {
        self.new_session
            .as_mut()
            .map(|ns| std::mem::take(&mut ns.remote_reqs))
            .unwrap_or_default()
    }

    pub fn apply_remote_folders(
        &mut self,
        link: &str,
        req: &folder_pick::RemoteFolderReq,
        reply: Result<folder_pick::RemoteFolderReply, String>,
    ) {
        if let Some(ns) = self.new_session.as_mut() {
            ns.apply_remote(link, req, reply);
        }
    }

    pub fn set_new_folders(&mut self, data: FolderData) {
        let mut data = data.cleaned();
        if let Some(old) = &self.new_folders {
            data.pins = old.pins.clone();
        }
        self.new_folders = Some(data.clone());
        if let Some(ns) = self.new_session.as_mut().filter(|n| n.remote().is_some()) {
            ns.local_folders = Some(data);
            return;
        }
        if let Some(ns) = self.new_session.as_mut() {
            let waiting = ns.folders.is_none();
            ns.folders = Some(data);
            if let Some(p) = ns.picker.as_mut().filter(|_| waiting) {
                if p.mode == folder_pick::Mode::Path && p.saved.is_empty() && ns.folder.is_empty() {
                    p.mode = folder_pick::Mode::Recent;
                }
            }
        }
    }

    pub fn take_folder_mark_requests(&mut self) -> Vec<String> {
        self.new_session
            .as_mut()
            .map(|ns| std::mem::take(&mut ns.mark_reqs))
            .filter(|_| {
                self.new_session
                    .as_ref()
                    .is_some_and(|n| n.remote().is_none())
            })
            .unwrap_or_default()
    }

    pub fn set_folder_mark(&mut self, path: String, mark: Option<FolderMark>) {
        if let Some(ns) = self.new_session.as_mut() {
            ns.marks.insert(path, mark);
        }
    }

    pub fn remember_new_session(&mut self, req: &NewRequest, kind_id: &str) {
        self.new_kind = Some(kind_id.to_string());
        self.new_place = Some(req.place);
        self.new_host = req.host.clone();
    }

    pub fn restore_new_host(&mut self) {
        let Some(ns) = self.new_session.as_mut() else {
            return;
        };
        if let Some(at) = self
            .new_host
            .as_ref()
            .and_then(|h| ns.hosts.iter().position(|x| x == h))
        {
            ns.set_host(at + 1);
        }
    }

    pub fn set_host_scopes(&mut self, scopes: HashMap<String, HostScope>) {
        if self.host_scopes == scopes {
            return;
        }
        self.host_scopes = scopes.clone();
        if let Some(ns) = self.new_session.as_mut() {
            ns.refresh_scopes(scopes);
        }
    }

    pub fn edit_new_session(&mut self, data: &[u8]) -> NewEdit {
        let Some(ns) = self.new_session.as_mut() else {
            return NewEdit::Cancel;
        };
        if ns.review.is_some() {
            if !data.is_empty() && data.iter().all(|&b| b == 0x1b) {
                ns.review = None;
            } else if matches!(data, b"y" | b"Y") {
                return NewEdit::Approve;
            }
            return NewEdit::Editing;
        }
        if ns.priv_prompt.is_some() {
            return self.edit_priv_prompt(data);
        }
        if !data.is_empty() && data.iter().all(|&b| b == 0x1b) {
            if let Some(p) = ns.picker.as_ref() {
                if p.mode != folder_pick::Mode::Recent && ns.folders.is_some() {
                    ns.pick_key(PKey::Esc);
                } else {
                    ns.close_picker();
                }
                return NewEdit::Editing;
            }
            self.new_session = None;
            return NewEdit::Cancel;
        }
        let mut pins: Option<Vec<String>> = None;
        let mut i = 0;
        while i < data.len() {
            let Some(ns) = self.new_session.as_mut() else {
                break;
            };
            match data[i] {
                0x1b => {
                    let (key, used) = esc_key(&data[i..]);
                    let seq = &data[i..i + used];
                    i += used;
                    match key {
                        Key::Up if ns.picker_live() => ns.pick(PKey::Up, &mut pins),
                        Key::Down if ns.picker_live() => ns.pick(PKey::Down, &mut pins),
                        Key::Up | Key::Down if ns.picker.is_some() => {}
                        Key::Up => ns.step(false),
                        Key::Down => ns.step(true),
                        Key::Other if ns.picker.is_some() => match seq {
                            b"\x1b[C" | b"\x1bOC" if ns.picker_live() => {
                                ns.pick(PKey::Right, &mut pins)
                            }
                            b"\x1b[D" | b"\x1bOD" if ns.picker_live() => {
                                ns.pick(PKey::Left, &mut pins)
                            }
                            b"\x1b" if ns.folders.is_some() => ns.pick(PKey::Esc, &mut pins),
                            b"\x1b" => ns.close_picker(),
                            _ => {}
                        },
                        Key::Other => match seq {
                            b"\x1b[C" | b"\x1bOC" => ns.cycle(true),
                            b"\x1b[D" | b"\x1bOD" => ns.cycle(false),
                            b"\x1b[Z" => ns.step(false),
                            _ => {}
                        },
                    }
                }
                b'\t' => {
                    i += 1;
                    match ns.picker.as_ref().map(|p| p.mode) {
                        Some(folder_pick::Mode::Path) => {
                            ns.complete_folder();
                        }
                        Some(_) => ns.pick(PKey::Tab, &mut pins),
                        None => ns.step(true),
                    }
                }
                b'\r' | b'\n' => {
                    i += 1;
                    if ns.picker.is_some() {
                        let act = if ns.folders.is_some() {
                            ns.pick_key(PKey::Enter)
                        } else {
                            Act::Submit
                        };
                        if act == Act::Submit {
                            ns.picked();
                        }
                        continue;
                    }
                    if ns.focus == NewField::Folder {
                        ns.open_picker();
                        continue;
                    }
                    if let Some(req) = ns.try_submit() {
                        self.new_session = None;
                        return NewEdit::Submit(req);
                    }
                    if ns.priv_prompt.is_some() {
                        break;
                    }
                }
                0x7f | 0x08 => {
                    i += 1;
                    if ns.picker_live() {
                        ns.pick(PKey::Back, &mut pins);
                    } else if let Some((s, _)) = ns.text_field() {
                        s.pop();
                        ns.clear_error();
                    }
                }
                0x10 => {
                    i += 1;
                    if ns.picker_live() {
                        ns.pick(PKey::Pin, &mut pins);
                    }
                }
                0x15 => {
                    i += 1;
                    if ns.picker_live() {
                        ns.pick(PKey::Clear, &mut pins);
                    } else if let Some((s, _)) = ns.text_field() {
                        s.clear();
                        ns.clear_error();
                    }
                }
                0x0f => {
                    i += 1;
                    ns.open_picker();
                }
                0x12 => return NewEdit::ResumePast,
                _ => {
                    let (c, used) = next_char(&data[i..]);
                    i += used;
                    if let Some(c) = c.filter(|c| !c.is_control()) {
                        if ns.picker_live() {
                            ns.pick(PKey::Char(c), &mut pins);
                        } else {
                            ns.push_char(c);
                        }
                    }
                }
            }
        }
        let local = self
            .new_session
            .as_ref()
            .is_some_and(|n| n.remote().is_none());
        if self.new_session.is_some() {
            if let Some(p) = pins.filter(|_| local) {
                if let Some(d) = self.new_folders.as_mut() {
                    d.pins = p.clone();
                }
                return NewEdit::Pins(p);
            }
            NewEdit::Editing
        } else {
            NewEdit::Cancel
        }
    }

    fn edit_priv_prompt(&mut self, data: &[u8]) -> NewEdit {
        let Some(ns) = self.new_session.as_mut() else {
            return NewEdit::Cancel;
        };
        let Some(p) = ns.priv_prompt.as_mut() else {
            return NewEdit::Editing;
        };
        match p.edit(data) {
            PromptKey::Editing => {}
            PromptKey::Cancel => ns.priv_prompt = None,
            PromptKey::Enter(ok) if p.mask => {
                if !ok {
                    p.empty = true;
                    return NewEdit::Editing;
                }
                let Some(mut p) = ns.priv_prompt.take() else {
                    return NewEdit::Editing;
                };
                p.req.pin = FollowerPin::new(std::mem::take(&mut p.prompt.typed));
                self.new_session = None;
                return NewEdit::Submit(p.req);
            }
            PromptKey::Enter(true) if p.req.host.is_some() => {
                let host = p.req.host.clone().unwrap_or_default();
                p.prompt = TypedPrompt::pin(&host);
            }
            PromptKey::Enter(matched) => {
                let Some(p) = ns.priv_prompt.take() else {
                    return NewEdit::Editing;
                };
                if matched {
                    self.new_session = None;
                    return NewEdit::Submit(p.req);
                }
                ns.bypass = false;
                ns.no_sandbox = false;
                ns.error = Some("confirmation did not match, nothing was started".into());
                ns.error_hint = None;
            }
        }
        NewEdit::Editing
    }

    pub fn open_past_prompt(&mut self, p: TypedPrompt) {
        self.past_prompt = Some(p);
    }

    pub fn past_prompt_open(&self) -> bool {
        self.past_prompt.is_some()
    }

    pub fn past_prompt_fits(&self, area: Rect) -> bool {
        self.past_prompt
            .as_ref()
            .is_some_and(|p| prompt_lines(p, area.width).len() + 4 <= usize::from(area.height))
    }

    pub fn edit_past_prompt(&mut self, data: &[u8]) -> PastEdit {
        let Some(p) = self.past_prompt.as_mut() else {
            return PastEdit::Cancel;
        };
        match p.edit(data) {
            PromptKey::Editing => PastEdit::Editing,
            PromptKey::Cancel => {
                self.past_prompt = None;
                PastEdit::Cancel
            }
            PromptKey::Enter(matched) => {
                self.past_prompt = None;
                if matched {
                    PastEdit::Confirmed
                } else {
                    PastEdit::Mismatch
                }
            }
        }
    }

    pub fn insert_new_session_text(&mut self, data: &[u8]) {
        let Some(ns) = self
            .new_session
            .as_mut()
            .filter(|n| n.review.is_none() && n.priv_prompt.is_none())
        else {
            return;
        };
        let text = String::from_utf8_lossy(data)
            .replace("\x1b[200~", "")
            .replace("\x1b[201~", "");
        if ns.picker_live() && text.starts_with(['/', '~']) {
            if let Some(p) = ns.picker.as_mut() {
                p.saved = ns.folder.clone();
                p.mode = folder_pick::Mode::Path;
                ns.folder.clear();
            }
        }
        for c in text.chars().filter(|c| !c.is_control()) {
            if ns.picker_live() {
                ns.pick_key(PKey::Char(c));
            } else {
                ns.push_char(c);
            }
        }
    }

    pub(crate) fn new_session_mouse(
        &mut self,
        area: Rect,
        ev: MouseEvent,
        mut out: MouseOut,
    ) -> MouseOut {
        let Some(ns) = self.new_session.as_mut() else {
            return out;
        };
        if !ev.is_left_press() {
            return out;
        }
        out.redraw = true;
        if ns.picker.is_some() {
            return out;
        }
        let rect = new_session_rect(area, ns);
        if !contains(rect, ev.col, ev.row) {
            self.new_session = None;
            out.new_edit = Some(NewEdit::Cancel);
            return out;
        }
        if ns.review.is_some() || ns.priv_prompt.is_some() {
            return out;
        }
        let Some((field, row)) = field_rows(ns, inner(rect))
            .into_iter()
            .find(|(_, r)| r.y == ev.row)
        else {
            return out;
        };
        ns.focus = field;
        let x = value_x(row);
        let avail = value_avail(row);
        match field {
            NewField::Host
            | NewField::Kind
            | NewField::Where
            | NewField::Worktree
            | NewField::Checkpoints
            | NewField::PermissionCards
            | NewField::Bypass
            | NewField::NoSandbox => {
                let (labels, sel) = option_labels(ns, field);
                let hit = option_spans(&labels, sel, avail)
                    .into_iter()
                    .find(|(_, off, w)| ev.col >= x + off && ev.col < x + off + w);
                if let Some((i, _, _)) = hit {
                    if field == NewField::Host {
                        ns.set_host(i);
                    } else if field == NewField::Kind {
                        ns.kind = i;
                        ns.bypass = false;
                        ns.no_sandbox = false;
                        ns.remembered = false;
                    } else if field == NewField::Bypass {
                        ns.remembered = false;
                        ns.bypass = i == 1 && ns.lock_of(field).is_none();
                    } else if field == NewField::NoSandbox {
                        ns.remembered = false;
                        ns.no_sandbox = i == 1 && ns.lock_of(field).is_none();
                    } else if field == NewField::Worktree {
                        ns.worktree = i == 1;
                    } else if field == NewField::Checkpoints {
                        ns.checkpoints = i == 1 && ns.lock_of(field).is_none();
                    } else if field == NewField::PermissionCards {
                        ns.permission_cards = i == 1 && ns.lock_of(field).is_none();
                    } else {
                        ns.place = Place::ALL[i];
                    }
                    ns.clear_error();
                }
            }
            NewField::Start => {
                let w = START_LABEL.width() as u16;
                if ev.col >= x && ev.col < x + w {
                    out.new_edit = Some(match ns.try_submit() {
                        Some(req) => {
                            self.new_session = None;
                            NewEdit::Submit(req)
                        }
                        None => NewEdit::Editing,
                    });
                }
            }
            NewField::Folder => ns.open_picker(),
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::view::SessionRow;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use tmgr_ipc::api::{State, StateKind};

    fn kinds() -> Vec<KindOpt> {
        let k = |id: &str, spawn| KindOpt {
            id: id.into(),
            label: id.into(),
            spawn,
            bypass: id == "claude",
        };
        vec![
            k(
                "claude",
                SpawnKind::Agent {
                    profile: "claude".into(),
                },
            ),
            k(
                "codex",
                SpawnKind::Agent {
                    profile: "codex".into(),
                },
            ),
            k("shell", SpawnKind::Shell),
            k(
                "custom",
                SpawnKind::Custom {
                    line: String::new(),
                },
            ),
        ]
    }

    fn test_gate(bypass: bool, no_sandbox: bool) -> Result<PrivAsk, (String, Option<String>)> {
        let word = if no_sandbox { "no-sandbox" } else { "bypass" };
        let mut warnings = Vec::new();
        if bypass {
            warnings.push(
                "warning: bypass mode: the agent runs every command and edit without asking.",
            );
        }
        if no_sandbox {
            warnings.push("warning: no sandbox: the agent runs with your real home folder, your SSH keys, credentials and environment, with no sandbox and no network limits. Only the runner's control files are protected (macOS).");
        }
        Ok(PrivAsk {
            word,
            prompt: format!("Type {word} to continue:"),
            warnings,
        })
    }

    fn open(folder: &str, home: &Path) -> ViewState {
        let mut v = ViewState::new(Vec::new(), "r");
        v.priv_gate = Some(test_gate);
        v.open_new_session(folder.into(), kinds(), home.to_path_buf());
        v
    }

    fn ns(v: &mut ViewState) -> &mut NewSession {
        v.new_session.as_mut().unwrap()
    }

    fn submit_err(v: &mut ViewState) -> String {
        ns(v).focus = NewField::Start;
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        v.new_session.as_ref().unwrap().error.clone().unwrap()
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn press(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            cb: 0,
            col,
            row,
            release: false,
        }
    }

    const AREA: Rect = Rect {
        x: 0,
        y: 0,
        width: 100,
        height: 30,
    };

    fn click(v: &mut ViewState, col: u16, row: u16) -> MouseOut {
        v.on_mouse(AREA, press(col, row), &|_| Default::default())
    }

    fn row_of(v: &mut ViewState, f: NewField) -> Rect {
        let ns = v.new_session.as_ref().unwrap();
        let rect = new_session_rect(AREA, ns);
        field_rows(ns, inner(rect))
            .into_iter()
            .find(|(g, _)| *g == f)
            .unwrap()
            .1
    }

    fn draw(v: &ViewState, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| {
            let area = f.area();
            draw_new_session(f.buffer_mut(), area, v)
        })
        .unwrap();
        let buf = t.backend().buffer().clone();
        (0..h)
            .map(|y| {
                (0..w)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn defaults_and_remembered_choices() {
        let h = tmp();
        let mut v = open("~/x", h.path());
        assert_eq!(ns(&mut v).kind, 0);
        assert_eq!(ns(&mut v).place, Place::Right);
        assert_eq!(ns(&mut v).folder, "~/x");
        let req = NewRequest {
            kind: SpawnKind::Shell,
            folder: "/".into(),
            name: None,
            place: Place::Below,
            task: None,
            worktree: false,
            checkpoints: None,
            permission_cards: false,
            bypass: false,
            no_sandbox: false,
            host: None,
            pin: None,
        };
        v.remember_new_session(&req, "shell");
        let p = v.prefs();
        assert_eq!(p.new_kind.as_deref(), Some("shell"));
        let mut w = ViewState::new(Vec::new(), "r");
        w.apply_prefs(&p);
        w.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        assert_eq!(ns(&mut w).kind, 2);
        assert_eq!(ns(&mut w).place, Place::Below);
        w.new_kind = Some("gone".into());
        w.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        assert_eq!(ns(&mut w).kind, 0);
    }

    #[test]
    fn taken_names_come_from_sessions_and_dialog_clears_other_modals() {
        let mut v = ViewState::new(
            vec![SessionRow {
                id: "a".into(),
                name: "alpha".into(),
                state: State {
                    kind: StateKind::Working,
                    since_ms: 0,
                    detail: None,
                    exit_code: None,
                },
                age: String::new(),
                you: None,
                esc: false,
                resumed_from: None,
            }],
            "r",
        );
        v.help = true;
        v.palette = Some(Default::default());
        v.open_new_session("/".into(), kinds(), PathBuf::from("/"));
        assert!(!v.help && v.palette.is_none());
        assert_eq!(ns(&mut v).taken_names, vec!["alpha".to_string()]);
    }

    #[test]
    fn kind_cycling_shows_command_only_for_custom() {
        let h = tmp();
        let mut v = open("/", h.path());
        assert!(!ns(&mut v).fields().contains(&NewField::Command));
        v.edit_new_session(b"\x1b[D");
        assert_eq!(ns(&mut v).kind, 3);
        assert!(ns(&mut v).fields().contains(&NewField::Command));
        v.edit_new_session(b"\x1b[B");
        assert_eq!(ns(&mut v).focus, NewField::Command);
        v.edit_new_session(b"\x1b[A\x1b[C");
        assert_eq!(ns(&mut v).kind, 0);
        v.edit_new_session(b"\x1b[B");
        assert_eq!(ns(&mut v).focus, NewField::Folder);
    }

    #[test]
    fn where_cycles_and_tab_moves_between_fields() {
        let h = tmp();
        let mut v = open("/", h.path());
        v.edit_new_session(b"\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B");
        assert_eq!(ns(&mut v).focus, NewField::Where);
        v.edit_new_session(b"\x1b[C");
        assert_eq!(ns(&mut v).place, Place::Below);
        v.edit_new_session(b"\x1b[D\x1b[D");
        assert_eq!(ns(&mut v).place, Place::Tab);
        v.edit_new_session(b"\x1b[D");
        assert_eq!(ns(&mut v).place, Place::Replace);
        v.edit_new_session(b"\t");
        assert_eq!(ns(&mut v).focus, NewField::Checkpoints);
        v.edit_new_session(b"\t");
        assert_eq!(ns(&mut v).focus, NewField::Start);
        v.edit_new_session(b"\x1b[Z\x1b[Z");
        assert_eq!(ns(&mut v).focus, NewField::Where);
    }

    #[test]
    fn folder_validation() {
        let h = tmp();
        let file = h.path().join("f");
        std::fs::write(&file, "x").unwrap();
        let mut v = open("", h.path());
        v.edit_new_session(b"\x1b");
        assert_eq!(submit_err(&mut v), "folder is required");
        assert_eq!(ns(&mut v).focus, NewField::Folder);
        ns(&mut v).folder = "relative/dir".into();
        assert_eq!(
            submit_err(&mut v),
            "folder must be an absolute path or start with ~"
        );
        ns(&mut v).folder = h.path().join("absent").to_string_lossy().into_owned();
        assert_eq!(submit_err(&mut v), "no such folder");
        ns(&mut v).folder = file.to_string_lossy().into_owned();
        assert_eq!(submit_err(&mut v), "no such folder");
    }

    #[test]
    fn tilde_expands_with_injected_home_and_submit_closes() {
        let h = tmp();
        std::fs::create_dir(h.path().join("proj")).unwrap();
        let mut v = open("~/proj/", h.path());
        ns(&mut v).name = "  work ".into();
        v.edit_new_session(b"\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[C");
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert_eq!(req.folder, h.path().join("proj").to_string_lossy());
        assert_eq!(req.name.as_deref(), Some("work"));
        assert_eq!(req.place, Place::Below);
        assert_eq!(
            req.kind,
            SpawnKind::Agent {
                profile: "claude".into()
            }
        );
        assert!(v.new_session.is_none());
        let mut v = open("~", h.path());
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert_eq!(req.folder, h.path().to_string_lossy());
        assert_eq!(req.name, None);
    }

    #[test]
    fn the_worktree_row_is_off_by_default_and_for_agents_only() {
        let h = tmp();
        let mut v = open("/", h.path());
        assert!(ns(&mut v).fields().contains(&NewField::Worktree));
        assert!(!ns(&mut v).worktree);
        v.edit_new_session(b"\x1b[B\x1b[B\x1b[B\x1b[B");
        assert_eq!(ns(&mut v).focus, NewField::Worktree);
        v.edit_new_session(b"\x1b[C");
        assert!(ns(&mut v).worktree);
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert!(req.worktree);
        let mut v = open("/", h.path());
        v.edit_new_session(b"\x1b[B\x1b[B\x1b[B\x1b[B\x1b[C");
        v.edit_new_session(b"\x1b[A\x1b[A\x1b[A\x1b[A\x1b[D");
        assert_eq!(ns(&mut v).kind, 3);
        assert!(!ns(&mut v).fields().contains(&NewField::Worktree));
        ns(&mut v).command = "echo".into();
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert!(!req.worktree);
    }

    #[test]
    fn the_worktree_row_starts_from_the_configured_default() {
        let h = tmp();
        let mut v = ViewState::new(Vec::new(), "r");
        v.worktree_default = true;
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        assert!(ns(&mut v).worktree);
        v.edit_new_session(b"\x1b[B\x1b[B\x1b[B\x1b[B\x1b[D");
        assert!(!ns(&mut v).worktree);
    }

    #[test]
    fn the_permission_cards_row_is_off_by_default_and_for_agents_only() {
        let h = tmp();
        let mut v = open("/", h.path());
        assert!(ns(&mut v).fields().contains(&NewField::PermissionCards));
        assert!(!ns(&mut v).permission_cards);
        v.edit_new_session(b"\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B");
        assert_eq!(ns(&mut v).focus, NewField::PermissionCards);
        v.edit_new_session(b"\x1b[C");
        assert!(ns(&mut v).permission_cards);
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert!(req.permission_cards);
        let mut v = open("/", h.path());
        ns(&mut v).permission_cards = true;
        v.edit_new_session(b"\x1b[C\x1b[C\x1b[C");
        assert!(!ns(&mut v).fields().contains(&NewField::PermissionCards));
        ns(&mut v).command = "echo".into();
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert!(!req.permission_cards);
    }

    #[test]
    fn a_bypass_request_never_carries_permission_cards() {
        let h = tmp();
        let mut v = ViewState::new(Vec::new(), "r");
        v.priv_gate = Some(test_gate);
        v.permission_cards_default = true;
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        assert!(ns(&mut v).validate().unwrap().permission_cards);
        ns(&mut v).bypass = true;
        let req = ns(&mut v).validate().unwrap();
        assert!(req.bypass && !req.permission_cards);
    }

    #[test]
    fn the_permission_cards_row_starts_from_the_configured_default() {
        let h = tmp();
        let mut v = ViewState::new(Vec::new(), "r");
        v.permission_cards_default = true;
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        assert!(ns(&mut v).permission_cards);
    }

    #[test]
    fn a_task_start_makes_its_own_clone_so_the_worktree_flag_is_dropped() {
        let h = tmp();
        let mut v = open("/", h.path());
        with_tasks(&mut v);
        ns(&mut v).worktree = true;
        ns(&mut v).task = "TM-12".into();
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert!(req.task.is_some() && !req.worktree);
    }

    #[test]
    fn name_validation() {
        let h = tmp();
        let mut v = open("~", h.path());
        ns(&mut v).taken_names = vec!["dup".into()];
        ns(&mut v).name = "x".repeat(65);
        assert!(submit_err(&mut v).contains("longer than 64"));
        ns(&mut v).name = "dup".into();
        assert_eq!(submit_err(&mut v), "a session is already named \"dup\"");
        ns(&mut v).name = "sh-12".into();
        assert_eq!(submit_err(&mut v), "sh-N names are reserved for shells");
        ns(&mut v).name = "sh-x".into();
        assert!(matches!(v.edit_new_session(b"\r"), NewEdit::Submit(_)));
        let mut v = open("~", h.path());
        ns(&mut v).kind = 2;
        ns(&mut v).name = "sh-12".into();
        assert!(matches!(v.edit_new_session(b"\r"), NewEdit::Submit(_)));
    }

    #[test]
    fn custom_command_validation() {
        let h = tmp();
        let mut v = open("~", h.path());
        ns(&mut v).kind = 3;
        assert_eq!(submit_err(&mut v), "command is required");
        assert_eq!(ns(&mut v).focus, NewField::Command);
        ns(&mut v).command = "echo 'oops".into();
        assert_eq!(submit_err(&mut v), "command has unbalanced quotes");
        ns(&mut v).command = " htop -d 5 ".into();
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert_eq!(
            req.kind,
            SpawnKind::Custom {
                line: "htop -d 5".into()
            }
        );
    }

    #[test]
    fn typing_editing_caps_and_error_reset() {
        let h = tmp();
        let mut v = open("", h.path());
        ns(&mut v).error = Some("x".into());
        v.edit_new_session("é\u{7f}ab".as_bytes());
        assert_eq!(ns(&mut v).folder, "ab");
        assert!(ns(&mut v).error.is_none());
        v.edit_new_session(b"\x15");
        assert_eq!(ns(&mut v).folder, "");
        v.edit_new_session("я\u{8}я\x07".as_bytes());
        assert_eq!(ns(&mut v).folder, "я");
        v.edit_new_session("z".repeat(600).as_bytes());
        assert_eq!(ns(&mut v).folder.chars().count(), MAX_FOLDER);
        ns(&mut v).focus = NewField::Name;
        v.edit_new_session("n".repeat(100).as_bytes());
        assert_eq!(ns(&mut v).name.chars().count(), MAX_NAME);
        ns(&mut v).focus = NewField::Kind;
        v.edit_new_session(b"qq");
        assert_eq!(ns(&mut v).kind, 0);
    }

    #[test]
    fn several_keys_in_one_chunk_and_escape_handling() {
        let h = tmp();
        let mut v = open("~", h.path());
        let out = v.edit_new_session(b"\x1b[B\x1b[B\x1b[B\x1b[B\r");
        assert!(matches!(out, NewEdit::Submit(_)));
        let mut v = open("~", h.path());
        v.edit_new_session(b"\x1b[B\x1b[B\x1bOAx");
        assert_eq!(ns(&mut v).focus, NewField::Folder);
        assert_eq!(ns(&mut v).folder, "~");
        let mut v = open("~", h.path());
        v.edit_new_session(b"\x1bOA");
        assert_eq!(ns(&mut v).folder, "~");
        assert_eq!(v.edit_new_session(b"\x1b"), NewEdit::Cancel);
        assert!(v.new_session.is_none());
        let mut v = open("~", h.path());
        assert_eq!(v.edit_new_session(b"\x1b\x1b"), NewEdit::Cancel);
    }

    #[test]
    fn paste_never_submits_and_strips_controls() {
        let h = tmp();
        let mut v = open("", h.path());
        ns(&mut v).focus = NewField::Folder;
        v.insert_new_session_text(b"\x1b[200~/a/b\r\nc\x07d\x1b[201~");
        assert_eq!(ns(&mut v).folder, "/a/bcd");
        assert!(v.new_session.is_some());
        ns(&mut v).focus = NewField::Where;
        v.insert_new_session_text(b"zzz");
        assert_eq!(ns(&mut v).folder, "/a/bcd");
    }

    fn fake_dirs(_: &Path) -> Vec<String> {
        vec![
            "alpha".into(),
            "alps".into(),
            "beta".into(),
            ".hidden".into(),
            "x\u{7}y".into(),
        ]
    }

    fn path_modal(v: &mut ViewState, folder: &str) {
        ns(v).folder = folder.into();
        ns(v).focus = NewField::Folder;
        let mut p = Picker::new();
        p.mode = folder_pick::Mode::Path;
        ns(v).picker = Some(p);
        v.edit_new_session(b"\t");
    }

    #[test]
    fn tab_completion_single_multiple_none() {
        let h = tmp();
        let mut v = open("/r/b", h.path());
        ns(&mut v).list_dir = fake_dirs;
        path_modal(&mut v, "/r/b");
        assert_eq!(ns(&mut v).folder, "/r/beta/");
        assert_eq!(ns(&mut v).focus, NewField::Folder);
        path_modal(&mut v, "/r/a");
        assert_eq!(ns(&mut v).folder, "/r/alp");
        path_modal(&mut v, "/r/.h");
        assert_eq!(ns(&mut v).folder, "/r/.hidden/");
        path_modal(&mut v, "/r/x");
        assert_eq!(ns(&mut v).folder, "/r/xy/");
        path_modal(&mut v, "~");
        assert_eq!(ns(&mut v).folder, "~/");
        assert_eq!(ns(&mut v).focus, NewField::Folder);
        assert!(ns(&mut v).picker.is_some());
    }

    #[test]
    fn tab_in_path_mode_with_nothing_to_complete_stays_put() {
        let h = tmp();
        let mut v = open("/r", h.path());
        ns(&mut v).list_dir = fake_dirs;
        for f in ["/r/zz", "/r/alp", "relative", ""] {
            path_modal(&mut v, f);
            assert_eq!(ns(&mut v).folder, f);
            assert_eq!(ns(&mut v).focus, NewField::Folder);
            assert!(ns(&mut v).picker.is_some());
        }
    }

    #[test]
    fn tab_completion_expands_home_and_lists_real_dirs() {
        let h = tmp();
        std::fs::create_dir(h.path().join("projects")).unwrap();
        std::fs::write(h.path().join("pfile"), "x").unwrap();
        let mut v = open("~/p", h.path());
        path_modal(&mut v, "~/p");
        assert_eq!(ns(&mut v).folder, "~/projects/");
    }

    #[test]
    fn mouse_focus_select_start_and_outside() {
        let h = tmp();
        let mut v = open("~", h.path());
        let kind = row_of(&mut v, NewField::Kind);
        let (labels, sel) = option_labels(v.new_session.as_ref().unwrap(), NewField::Kind);
        let spans = option_spans(&labels, sel, value_avail(kind));
        let (_, off, _) = spans[2];
        let out = click(&mut v, value_x(kind) + off + 1, kind.y);
        assert!(out.redraw && out.new_edit.is_none());
        assert_eq!(ns(&mut v).kind, 2);
        assert_eq!(ns(&mut v).focus, NewField::Kind);
        let folder = row_of(&mut v, NewField::Folder);
        click(&mut v, folder.x + 15, folder.y);
        assert_eq!(ns(&mut v).focus, NewField::Folder);
        assert!(ns(&mut v).picker.is_some());
        v.edit_new_session(b"\x1b");
        assert!(ns(&mut v).picker.is_none());
        let wh = row_of(&mut v, NewField::Where);
        let (labels, sel) = option_labels(v.new_session.as_ref().unwrap(), NewField::Where);
        let (_, off, _) = option_spans(&labels, sel, value_avail(wh))[2];
        click(&mut v, value_x(wh) + off + 1, wh.y);
        assert_eq!(ns(&mut v).place, Place::Below);
        let start = row_of(&mut v, NewField::Start);
        let out = click(&mut v, value_x(start) + 2, start.y);
        let Some(NewEdit::Submit(req)) = out.new_edit else {
            panic!("expected submit");
        };
        assert_eq!(req.kind, SpawnKind::Shell);
        assert_eq!(req.place, Place::Below);
        assert!(v.new_session.is_none());
    }

    #[test]
    fn mouse_start_with_error_stays_and_outside_cancels() {
        let h = tmp();
        let mut v = open("", h.path());
        v.edit_new_session(b"\x1b");
        let start = row_of(&mut v, NewField::Start);
        let out = click(&mut v, value_x(start) + 1, start.y);
        assert_eq!(out.new_edit, Some(NewEdit::Editing));
        assert!(ns(&mut v).error.is_some());
        let rect = new_session_rect(AREA, v.new_session.as_ref().unwrap());
        let out = click(&mut v, rect.x + 1, rect.y + 1);
        assert!(out.new_edit.is_none() && out.forward.is_none() && out.control.is_none());
        assert!(v.new_session.is_some());
        let wheel = MouseEvent {
            cb: 64,
            col: 0,
            row: 0,
            release: false,
        };
        let out = v.on_mouse(AREA, wheel, &|_| Default::default());
        assert!(out.new_edit.is_none() && v.new_session.is_some());
        let out = click(&mut v, 0, 0);
        assert_eq!(out.new_edit, Some(NewEdit::Cancel));
        assert!(v.new_session.is_none());
    }

    #[test]
    fn render_shows_fields_error_and_hint() {
        let h = tmp();
        let mut v = open("~/code", h.path());
        let s = draw(&v, 100, 30);
        for want in [
            "New session",
            "Kind",
            "claude",
            "Folder",
            "~/code",
            "Name",
            "Where",
            "Right",
            "[ Start ]",
            "Ctrl+R resumes a past session, Esc cancels",
        ] {
            assert!(s.contains(want), "missing {want}\n{s}");
        }
        assert!(!s.contains("Command"));
        ns(&mut v).kind = 3;
        let s = draw(&v, 100, 30);
        assert!(s.contains("Command"));
        let ns0 = v.new_session.take().unwrap();
        v.reopen_new_session(ns0.with_error("boom", Some("Run it yourself: tmgr run x".into())));
        let s = draw(&v, 100, 30);
        assert!(s.contains("boom") && s.contains("Run it yourself: tmgr run x"));
        let s = draw(&v, 30, 8);
        assert!(s.contains("New session"));
    }

    #[test]
    fn picker_on_small_terminal_shows_compact_path_field() {
        let h = tmp();
        let mut v = open("/r/b", h.path());
        path_modal(&mut v, "/r/b");
        let s = draw(&v, 40, 8);
        assert!(s.contains("Path> /r/b"), "{s}");
        let cur = new_session_cursor(v.new_session.as_ref().unwrap(), Rect::new(0, 0, 40, 8));
        assert_eq!(cur, Some((10, 0)));
        let s = draw(&v, 20, 30);
        assert!(s.contains("Path> /r/b"), "{s}");
    }

    #[test]
    fn cursor_follows_the_active_text_field() {
        let h = tmp();
        let mut v = open("~/ab", h.path());
        assert_eq!(
            new_session_cursor(v.new_session.as_ref().unwrap(), AREA),
            None
        );
        ns(&mut v).focus = NewField::Folder;
        let row = row_of(&mut v, NewField::Folder);
        assert_eq!(
            new_session_cursor(v.new_session.as_ref().unwrap(), AREA),
            Some((value_x(row) + 4, row.y))
        );
        ns(&mut v).folder = "x".repeat(300);
        let (x, _) = new_session_cursor(v.new_session.as_ref().unwrap(), AREA).unwrap();
        assert!(x < row.right());
    }

    fn long_hint() -> String {
        "tmgr run --agent-cmd 'some-tool --flag value' --cwd '/very/long/path/to/some/project/folder' --name 'my agent'".into()
    }

    #[test]
    fn wrap_breaks_at_spaces_hard_splits_and_truncates() {
        assert_eq!(wrap("aa bb cc", 5, 3), ["aa bb", "cc"]);
        assert_eq!(wrap("abcdefgh", 3, 5), ["abc", "def", "gh"]);
        let cut = wrap("aaaa bbbb cccc dddd", 4, 2);
        assert_eq!(cut.len(), 2);
        assert!(cut[1].ends_with('\u{2026}') && cut[1].width() <= 4);
        assert!(wrap("", 4, 2).is_empty());
        for l in wrap(&long_hint(), 68, 3) {
            assert!(l.width() <= 68);
        }
    }

    #[test]
    fn a_long_hint_wraps_over_lines_and_stays_exact() {
        let h = tmp();
        let mut v = open("~/code", h.path());
        let ns0 = v.new_session.take().unwrap();
        v.reopen_new_session(ns0.with_error("boom", Some(long_hint())));
        let n = notes(v.new_session.as_ref().unwrap(), 100);
        assert!(n.hint.len() >= 2 && n.hint.len() <= 3);
        assert_eq!(n.hint.join(" "), long_hint());
        let s = draw(&v, 100, 30);
        assert!(s.contains("Ctrl+R resumes a past session, Esc cancels"));
        for l in &n.hint {
            assert!(s.contains(l.as_str()), "missing {l}\n{s}");
        }
    }

    #[test]
    fn field_rows_and_mouse_hits_stay_put_with_a_long_hint() {
        let h = tmp();
        let mut v = open("~/code", h.path());
        let (before_rect, before) = {
            let ns = v.new_session.as_ref().unwrap();
            let rect = new_session_rect(AREA, ns);
            (rect, field_rows(ns, inner(rect)))
        };
        let ns0 = v.new_session.take().unwrap();
        v.reopen_new_session(ns0.with_error("e ".repeat(80), Some(long_hint())));
        let ns = v.new_session.as_ref().unwrap();
        let rect = new_session_rect(AREA, ns);
        let after = field_rows(ns, inner(rect));
        assert_eq!(after.len(), before.len());
        assert!(rect.height > 12);
        for ((f, a), (g, b)) in after.iter().zip(&before) {
            assert_eq!(f, g);
            assert_eq!(a.width, b.width);
            assert_eq!(a.y - rect.y, b.y - before_rect.y);
        }
        let folder = row_of(&mut v, NewField::Folder);
        click(&mut v, folder.x + 15, folder.y);
        assert_eq!(ns_of(&v).focus, NewField::Folder);
        v.edit_new_session(b"\x1b");
        let start = row_of(&mut v, NewField::Start);
        let out = click(&mut v, value_x(start) + 2, start.y);
        assert!(matches!(out.new_edit, Some(NewEdit::Submit(_))) || v.new_session.is_some());
        let below = rect.bottom() - 2;
        let out = click(&mut v, rect.x + 5, below);
        assert!(out.new_edit.is_none() && v.new_session.is_some());
    }

    fn ns_of(v: &ViewState) -> &NewSession {
        v.new_session.as_ref().unwrap()
    }

    #[test]
    fn tiny_sizes_never_panic() {
        let h = tmp();
        let mut v = open("~/code", h.path());
        let ns0 = v.new_session.take().unwrap();
        v.reopen_new_session(ns0.with_error("boom\x1b[31m", Some(long_hint())));
        for (w, hh) in [(1u16, 1u16), (10, 3), (12, 4), (30, 5)] {
            let area = Rect::new(0, 0, w, hh);
            draw(&v, w, hh);
            let _ = new_session_cursor(ns_of(&v), area);
            for (c, r) in [
                (0, 0),
                (w / 2, hh / 2),
                (w.saturating_sub(1), hh.saturating_sub(1)),
            ] {
                let mut vv = v.clone();
                vv.on_mouse(area, press(c, r), &|_| Default::default());
            }
        }
    }

    fn task(key: &str, title: &str) -> TaskOpt {
        TaskOpt {
            key: key.into(),
            title: title.into(),
        }
    }

    fn with_tasks(v: &mut ViewState) {
        v.set_new_tasks(
            vec![
                task("TM-12", "Fix the login redirect"),
                task("TM-30", "Login page copy"),
                task("TM-7", "Rename the exporter"),
            ],
            None,
        );
    }

    fn snapshot(name: &str, actual: &str) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/attach/snapshots")
            .join(format!("{name}.txt"));
        if std::env::var_os("TMGR_UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, format!("{actual}\n")).unwrap();
        }
        let expected = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(expected.trim_end_matches('\n'), actual, "snapshot {name}");
    }

    #[test]
    fn the_task_row_exists_for_agents_only() {
        let h = tmp();
        let mut v = open("/", h.path());
        assert!(ns(&mut v).fields().contains(&NewField::Task));
        v.edit_new_session(b"\x1b[D");
        assert_eq!(ns(&mut v).kind, 3);
        assert!(!ns(&mut v).fields().contains(&NewField::Task));
        v.edit_new_session(b"\x1b[D");
        assert_eq!(ns(&mut v).kind, 2);
        assert!(!ns(&mut v).fields().contains(&NewField::Task));
    }

    #[test]
    fn typing_words_picks_a_task_and_arrows_cycle_the_matches() {
        let h = tmp();
        let mut v = open("/", h.path());
        with_tasks(&mut v);
        v.edit_new_session(b"\x1b[B\x1b[B");
        assert_eq!(ns(&mut v).focus, NewField::Task);
        v.edit_new_session(b"login");
        let hits: Vec<String> = ns(&mut v)
            .task_matches()
            .iter()
            .map(|t| t.key.clone())
            .collect();
        assert_eq!(hits.len(), 2);
        assert!(hits.contains(&"TM-12".to_string()) && hits.contains(&"TM-30".to_string()));
        let first = hits[0].clone();
        v.edit_new_session(b"\x1b[C");
        assert_eq!(ns(&mut v).task_at, 1);
        v.edit_new_session(b"\x1b[C");
        assert_eq!(ns(&mut v).task_at, 0);
        v.edit_new_session(b"\x1b[D");
        let last = hits[1].clone();
        assert_eq!(ns(&mut v).task_at, 1);
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected a submit");
        };
        assert_eq!(req.task.as_deref(), Some(last.as_str()));
        assert_ne!(last, first);
    }

    #[test]
    fn an_exact_key_wins_over_fuzzy_neighbours() {
        let h = tmp();
        let mut v = open("/", h.path());
        with_tasks(&mut v);
        v.edit_new_session(b"\x1b[B\x1b[B");
        v.edit_new_session(b"tm-7");
        let hits = ns(&mut v).task_matches();
        assert_eq!(hits[0].key, "TM-7");
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected a submit");
        };
        assert_eq!(req.task.as_deref(), Some("TM-7"));
    }

    #[test]
    fn a_typed_reference_outside_the_list_is_kept_and_junk_is_refused() {
        let h = tmp();
        let mut v = open("/", h.path());
        with_tasks(&mut v);
        v.edit_new_session(b"\x1b[B\x1b[B");
        v.edit_new_session(b"ZZ-99");
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected a submit");
        };
        assert_eq!(req.task.as_deref(), Some("ZZ-99"));

        let mut v = open("/", h.path());
        v.edit_new_session(b"\x1b[B\x1b[B");
        v.edit_new_session(b"nothing like it");
        assert!(submit_err(&mut v).contains("no such task"));
        assert_eq!(ns(&mut v).focus, NewField::Task);
        v.edit_new_session(b"\x15");
        assert!(matches!(v.edit_new_session(b"\r"), NewEdit::Submit(r) if r.task.is_none()));
    }

    #[test]
    fn a_task_is_dropped_when_the_kind_is_not_an_agent() {
        let h = tmp();
        let mut v = open("/", h.path());
        with_tasks(&mut v);
        v.edit_new_session(b"\x1b[B\x1b[B");
        v.edit_new_session(b"TM-7");
        v.edit_new_session(b"\x1b[A\x1b[A\x1b[D\x1b[D");
        assert_eq!(ns(&mut v).kind, 2);
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected a submit");
        };
        assert_eq!(req.task, None);
    }

    #[test]
    fn late_tasks_reach_the_open_form_and_the_next_one() {
        let h = tmp();
        let mut v = open("/", h.path());
        assert!(ns(&mut v).tasks.is_empty());
        with_tasks(&mut v);
        assert_eq!(ns(&mut v).tasks.len(), 3);
        v.set_new_tasks(Vec::new(), Some("local workspaces only".into()));
        assert_eq!(
            ns(&mut v).task_note.as_deref(),
            Some("local workspaces only")
        );
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        assert_eq!(
            ns(&mut v).task_note.as_deref(),
            Some("local workspaces only")
        );
    }

    #[test]
    fn the_review_waits_for_y_and_esc_goes_back_to_the_form() {
        let h = tmp();
        let mut v = open("/", h.path());
        let dialog = v.new_session.take().unwrap();
        v.review_new_session(dialog, vec!["Task:    TM-7 x".into()]);
        assert_eq!(v.edit_new_session(b"abc\x1b[B"), NewEdit::Editing);
        assert!(ns(&mut v).review.is_some() && ns(&mut v).name.is_empty());
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert_eq!(v.edit_new_session(b"y"), NewEdit::Approve);
        assert_eq!(v.edit_new_session(b"\x1b"), NewEdit::Editing);
        assert!(ns(&mut v).review.is_none());
        assert_eq!(v.edit_new_session(b"\x1b"), NewEdit::Cancel);
    }

    #[test]
    fn a_click_inside_the_review_does_nothing_and_outside_cancels() {
        let h = tmp();
        let mut v = open("/", h.path());
        let dialog = v.new_session.take().unwrap();
        v.review_new_session(dialog, vec!["Task:    TM-7 x".into()]);
        let rect = new_session_rect(AREA, ns_of(&v));
        let out = click(&mut v, rect.x + 3, rect.y + 1);
        assert!(out.new_edit.is_none() && ns_of(&v).review.is_some());
        let out = click(&mut v, 0, 0);
        assert_eq!(out.new_edit, Some(NewEdit::Cancel));
    }

    #[test]
    fn hostile_task_text_cannot_reach_the_screen_as_control_bytes() {
        let h = tmp();
        let mut v = open("/", h.path());
        v.set_new_tasks(vec![task("TM-1", "evil\x1b[2Jtitle\x07")], None);
        v.edit_new_session(b"\x1b[B\x1b[B");
        v.edit_new_session(b"evil");
        let shown = draw(&v, 100, 20);
        assert!(!shown.contains('\x1b') && !shown.contains('\x07'));
        let dialog = v.new_session.take().unwrap();
        v.review_new_session(dialog, vec!["Task:    TM-1 evil\x1b[2J".into()]);
        let shown = draw(&v, 100, 20);
        assert!(!shown.contains('\x1b'));
    }

    #[test]
    fn snapshot_task_row() {
        let h = tmp();
        let mut v = open("~/code", h.path());
        with_tasks(&mut v);
        v.edit_new_session(b"\x1b[B\x1b[B");
        v.edit_new_session(b"login");
        snapshot("new_session_task", &draw(&v, 80, 14));
    }

    #[test]
    fn snapshot_task_row_without_tasks() {
        let h = tmp();
        let mut v = open("~/code", h.path());
        v.set_new_tasks(
            Vec::new(),
            Some("local workspaces only, see `tmgr run`".into()),
        );
        snapshot("new_session_task_note", &draw(&v, 80, 14));
    }

    #[test]
    fn snapshot_review() {
        let h = tmp();
        let mut v = open("~/code", h.path());
        let dialog = v.new_session.take().unwrap();
        v.review_new_session(
            dialog,
            vec![
                "Task:    TM-12 Fix the login redirect".into(),
                "Author:  you".into(),
                "Repo:    ~/code/app".into(),
                "Clone:   ~/code/app-worktrees/run/tm-12".into(),
                "Branch:  tm-12-fix-the-login-redirect".into(),
                "Agent:   claude-code in ask mode".into(),
            ],
        );
        snapshot("new_session_review", &draw(&v, 80, 16));
    }

    #[test]
    fn a_literal_key_beats_a_fuzzy_neighbour() {
        let h = tmp();
        let mut v = open("/", h.path());
        v.set_new_tasks(vec![task("TM-170", "other"), task("TM-7", "seven")], None);
        v.edit_new_session(b"\x1b[B\x1b[B");
        v.edit_new_session(b"TM-70");
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected a submit");
        };
        assert_eq!(req.task.as_deref(), Some("TM-70"));
    }

    #[test]
    fn paste_during_the_review_is_ignored_and_a_short_screen_cannot_approve() {
        let h = tmp();
        let mut v = open("/", h.path());
        let dialog = v.new_session.take().unwrap();
        v.review_new_session(dialog, vec!["Clone:   ".to_string() + &"x".repeat(150)]);
        v.insert_new_session_text(b"junk");
        assert!(ns(&mut v).task.is_empty() && ns(&mut v).folder == "/");
        assert!(v.review_fits(Rect::new(0, 0, 80, 20)));
        assert!(!v.review_fits(Rect::new(0, 0, 80, 5)));
    }

    #[test]
    fn a_long_review_line_wraps_instead_of_being_cut() {
        let h = tmp();
        let mut v = open("/", h.path());
        let dialog = v.new_session.take().unwrap();
        v.review_new_session(
            dialog,
            vec!["Clone:   /a/b/c/".to_string() + &"z".repeat(120)],
        );
        let shown = draw(&v, 80, 20);
        assert!(shown.matches('z').count() >= 120);
    }

    fn ready(v: &ViewState) {
        if let Some(p) = v.new_session.as_ref().and_then(|n| n.priv_prompt.as_ref()) {
            p.seen
                .set(Instant::now().checked_sub(Duration::from_secs(1)));
        }
    }

    fn keys(v: &mut ViewState, text: &str) -> NewEdit {
        ready(v);
        let mut last = NewEdit::Editing;
        for c in text.chars() {
            let mut b = [0u8; 4];
            last = v.edit_new_session(c.encode_utf8(&mut b).as_bytes());
            if last != NewEdit::Editing {
                return last;
            }
        }
        last
    }

    fn flip(v: &mut ViewState, f: NewField) {
        ns(v).focus = f;
        v.edit_new_session(b"\x1b[C");
    }

    fn privileged(v: &mut ViewState, bypass: bool, no_sandbox: bool) {
        if bypass {
            flip(v, NewField::Bypass);
        }
        if no_sandbox {
            flip(v, NewField::NoSandbox);
        }
    }

    #[test]
    fn the_privilege_rows_start_off_for_agents_only() {
        let h = tmp();
        let mut v = open("/", h.path());
        assert!(!ns(&mut v).bypass && !ns(&mut v).no_sandbox);
        let fields = ns(&mut v).fields();
        assert!(fields.contains(&NewField::Bypass) && fields.contains(&NewField::NoSandbox));
        ns(&mut v).kind = 2;
        let fields = ns(&mut v).fields();
        assert!(!fields.contains(&NewField::Bypass) && !fields.contains(&NewField::NoSandbox));
        let req = ns(&mut v).validate().unwrap();
        assert!(!req.bypass && !req.no_sandbox);
    }

    #[test]
    fn an_unprivileged_submit_never_asks_anything() {
        let h = tmp();
        let mut v = open("/", h.path());
        let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
            panic!("expected submit");
        };
        assert!(!req.bypass && !req.no_sandbox);
    }

    #[test]
    fn a_privileged_submit_keeps_the_form_open_until_the_word_is_typed() {
        let h = tmp();
        let mut v = open("/", h.path());
        privileged(&mut v, true, false);
        assert!(ns(&mut v).bypass);
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
        assert_eq!(keys(&mut v, "bypas"), NewEdit::Editing);
        let NewEdit::Submit(req) = keys(&mut v, "s\r") else {
            panic!("expected submit");
        };
        assert!(req.bypass && !req.no_sandbox);
        assert!(v.new_session.is_none());
    }

    #[test]
    fn no_sandbox_asks_for_its_own_word_even_with_bypass() {
        let h = tmp();
        let mut v = open("/", h.path());
        privileged(&mut v, true, true);
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert_eq!(keys(&mut v, "bypass\r"), NewEdit::Editing);
        assert!(v.new_session.is_some() && !ns(&mut v).priv_prompt_open());
        privileged(&mut v, true, true);
        v.edit_new_session(b"\r");
        let NewEdit::Submit(req) = keys(&mut v, "no-sandbox\r") else {
            panic!("expected submit");
        };
        assert!(req.bypass && req.no_sandbox);
    }

    #[test]
    fn a_wrong_word_cancels_keeps_the_form_and_turns_the_toggles_off() {
        let h = tmp();
        let mut v = open("/", h.path());
        privileged(&mut v, true, true);
        v.edit_new_session(b"\r");
        assert_eq!(keys(&mut v, "yes\r"), NewEdit::Editing);
        let n = ns(&mut v);
        assert!(!n.priv_prompt_open() && !n.bypass && !n.no_sandbox);
        assert!(n.error.as_deref().unwrap().contains("nothing was started"));
    }

    #[test]
    fn the_word_must_match_exactly() {
        let h = tmp();
        for typed in ["Bypass\r", " bypass\r", "bypass \r", "bypas\r", "\r"] {
            let mut v = open("/", h.path());
            privileged(&mut v, true, false);
            v.edit_new_session(b"\r");
            assert_eq!(keys(&mut v, typed), NewEdit::Editing, "{typed:?}");
            assert!(v.new_session.is_some());
        }
    }

    #[test]
    fn escape_in_the_prompt_goes_back_to_the_form() {
        let h = tmp();
        let mut v = open("/", h.path());
        privileged(&mut v, true, false);
        v.edit_new_session(b"\r");
        assert_eq!(v.edit_new_session(b"\x1b"), NewEdit::Editing);
        assert!(v.new_session.is_some() && !ns(&mut v).priv_prompt_open());
    }

    #[test]
    fn paste_arrows_and_trailing_bytes_cannot_confirm() {
        let h = tmp();
        let mut v = open("/", h.path());
        privileged(&mut v, true, false);
        v.edit_new_session(b"\r");
        ready(&v);
        v.insert_new_session_text(b"bypass");
        assert_eq!(v.edit_new_session(b"\x1b[A\x1b[C"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert!(v.new_session.is_some());
    }

    #[test]
    fn bytes_after_the_enter_that_opens_the_prompt_are_dropped() {
        let h = tmp();
        let mut v = open("/", h.path());
        privileged(&mut v, true, false);
        assert_eq!(v.edit_new_session(b"\rbypass\r"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
        ready(&v);
        assert_eq!(v.edit_new_session(b"bypass\r"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
    }

    #[test]
    fn a_whole_word_with_enter_in_one_chunk_never_confirms_and_clears_the_line() {
        let h = tmp();
        for raw in ["no-sandbox\r", "\x1b[201~no-sandbox\r", "no-sandbox\n"] {
            let mut v = prompt_view(h.path(), 0, true);
            ready(&v);
            assert_eq!(v.edit_new_session(b"no-"), NewEdit::Editing);
            assert_eq!(
                v.edit_new_session(raw.as_bytes()),
                NewEdit::Editing,
                "{raw:?}"
            );
            assert!(v.new_session.is_some() && ns(&mut v).priv_prompt_open());
            assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
            assert!(!ns(&mut v).priv_prompt_open() && v.new_session.is_some());
        }
    }

    #[test]
    fn utf8_characters_and_backspace_still_edit_the_line() {
        let h = tmp();
        let mut v = prompt_view(h.path(), 0, true);
        keys(&mut v, "\u{e9}x");
        v.edit_new_session(b"\x7f");
        assert!(draw(&v, 76, 14).contains("> \u{e9}"));
        assert!(!draw(&v, 76, 14).contains("> \u{e9}x"));
    }

    #[test]
    fn nothing_typed_before_the_prompt_was_shown_for_a_moment_counts() {
        let h = tmp();
        let mut v = prompt_view(h.path(), 0, true);
        for c in "no-sandbox".chars() {
            let mut b = [0u8; 4];
            v.edit_new_session(c.encode_utf8(&mut b).as_bytes());
        }
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
        let mut v = prompt_view(h.path(), 0, true);
        draw(&v, 76, 14);
        for c in "no-sandbox".chars() {
            let mut b = [0u8; 4];
            v.edit_new_session(c.encode_utf8(&mut b).as_bytes());
        }
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
    }

    fn replay(v: &mut ViewState, reads: &[&[u8]]) -> Vec<NewEdit> {
        let mut split = crate::attach::InputSplitter::new();
        let mut out = Vec::new();
        for read in reads {
            let actions = split.feed(read);
            let forwards = actions
                .iter()
                .filter(|a| matches!(a, crate::attach::Action::Forward(_)))
                .count();
            if v.refuse_priv_batch(forwards) {
                continue;
            }
            for action in actions {
                if let crate::attach::Action::Forward(d) = action {
                    if v.new_session.is_some() {
                        out.push(v.edit_new_session(&d));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn after_the_delay_one_read_split_by_events_is_refused_and_says_so() {
        let h = tmp();
        let one_read: &[u8] =
            b"n\x1b[Io\x1b[I-\x1b[Is\x1b[Ia\x1b[In\x1b[Id\x1b[Ib\x1b[Io\x1b[Ix\x1b[I\r";
        let mut v = prompt_view(h.path(), 0, true);
        ready(&v);
        let out = replay(&mut v, &[b"n", one_read]);
        assert!(out.iter().all(|e| !matches!(e, NewEdit::Submit(_))));
        assert!(ns(&mut v).priv_prompt_open());
        let shown = draw(&v, 76, 14);
        assert!(shown.contains("input was cleared"));
        assert!(!shown.contains("> n"));
        let out = replay(&mut v, &[b"x"]);
        assert!(out.iter().all(|e| !matches!(e, NewEdit::Submit(_))));
        assert!(!draw(&v, 76, 14).contains("input was cleared"));
    }

    #[test]
    fn a_coalesced_chunk_clears_the_line_with_a_visible_note() {
        let h = tmp();
        let mut v = prompt_view(h.path(), 0, false);
        keys(&mut v, "byp");
        assert_eq!(v.edit_new_session(b"s\r"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open() && ns(&mut v).bypass);
        assert!(draw(&v, 76, 14).contains("Type one key at a time; input was cleared."));
    }

    #[test]
    fn queued_input_split_by_events_or_reads_cannot_confirm() {
        let h = tmp();
        let cases: [&[&[u8]]; 5] = [
            &[b"\r\x1b[Ibypass\r"],
            &[b"\r\x1b[<35;5;5Mbypass\r"],
            &[b"\r", b"bypass\r"],
            &[b"\r\x1b[Ib\x1b[Iy\x1b[Ip\x1b[Ia\x1b[Is\x1b[Is\x1b[I\r"],
            &[b"\r\x1b[Ib", b"y", b"p", b"a", b"s", b"s", b"\r"],
        ];
        for reads in cases {
            let mut v = open("/", h.path());
            privileged(&mut v, true, false);
            let out = replay(&mut v, reads);
            assert!(
                out.iter().all(|e| !matches!(e, NewEdit::Submit(_))),
                "{reads:?}"
            );
            assert!(v.new_session.is_some());
        }
    }

    #[test]
    fn a_click_on_start_followed_by_queued_bytes_cannot_confirm() {
        let h = tmp();
        let mut v = open("/", h.path());
        privileged(&mut v, false, true);
        let row = row_of(&mut v, NewField::Start);
        click(&mut v, row.x + LABEL_W + 2, row.y);
        assert!(ns(&mut v).priv_prompt_open());
        let out = replay(&mut v, &[b"n", b"o", b"-", b"\r"]);
        assert!(out.iter().all(|e| !matches!(e, NewEdit::Submit(_))));
    }

    #[test]
    fn the_start_button_goes_through_the_same_prompt() {
        let h = tmp();
        let mut v = open("/", h.path());
        privileged(&mut v, false, true);
        let row = row_of(&mut v, NewField::Start);
        let out = click(&mut v, row.x + LABEL_W + 2, row.y);
        assert_eq!(out.new_edit, Some(NewEdit::Editing));
        assert!(ns(&mut v).priv_prompt_open());
        let out = click(&mut v, 50, 15);
        assert!(out.new_edit.is_none() && ns(&mut v).priv_prompt_open());
        let out = click(&mut v, 0, 0);
        assert_eq!(out.new_edit, Some(NewEdit::Cancel));
        assert!(v.new_session.is_none());
    }

    #[test]
    fn clicking_the_toggles_flips_them_and_changing_the_kind_clears_them() {
        let h = tmp();
        let mut v = open("/", h.path());
        let row = row_of(&mut v, NewField::Bypass);
        click(&mut v, row.x + LABEL_W + 6, row.y);
        assert!(ns(&mut v).bypass);
        let row = row_of(&mut v, NewField::NoSandbox);
        click(&mut v, row.x + LABEL_W + 6, row.y);
        assert!(ns(&mut v).no_sandbox);
        ns(&mut v).focus = NewField::Kind;
        v.edit_new_session(b"\x1b[C");
        assert!(!ns(&mut v).bypass && !ns(&mut v).no_sandbox);
        flip(&mut v, NewField::NoSandbox);
        let row = row_of(&mut v, NewField::Kind);
        click(&mut v, row.x + LABEL_W + 2, row.y);
        assert!(!ns(&mut v).no_sandbox);
    }

    #[test]
    fn a_profile_without_a_bypass_mode_locks_only_that_toggle() {
        let h = tmp();
        let mut v = open("/", h.path());
        ns(&mut v).kind = 1;
        flip(&mut v, NewField::Bypass);
        assert!(!ns(&mut v).bypass);
        assert!(ns(&mut v)
            .lock_of(NewField::Bypass)
            .unwrap()
            .contains("no bypass"));
        flip(&mut v, NewField::NoSandbox);
        assert!(ns(&mut v).no_sandbox);
        let shown = draw(&v, 100, 30);
        assert!(shown.contains("locked: no bypass mode"));
    }

    #[test]
    fn a_lock_from_the_caller_blocks_both_toggles_and_the_request() {
        let h = tmp();
        let mut v = open("/", h.path());
        v.new_session = None;
        v.privileged_lock = Some("agent session".into());
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        privileged(&mut v, true, true);
        assert!(!ns(&mut v).bypass && !ns(&mut v).no_sandbox);
        ns(&mut v).bypass = true;
        ns(&mut v).no_sandbox = true;
        let req = ns(&mut v).validate().unwrap();
        assert!(!req.bypass && !req.no_sandbox);
        let shown = draw(&v, 100, 30);
        assert_eq!(shown.matches("locked: agent session").count(), 2);
    }

    #[test]
    fn without_a_gate_the_toggles_are_locked() {
        let h = tmp();
        let mut v = ViewState::new(Vec::new(), "r");
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        flip(&mut v, NewField::NoSandbox);
        assert!(!ns(&mut v).no_sandbox);
    }

    #[test]
    fn a_refusing_gate_shows_its_error_and_never_prompts() {
        fn refuse(_: bool, _: bool) -> Result<PrivAsk, (String, Option<String>)> {
            Err(("refused here".into(), Some("run it yourself".into())))
        }
        let h = tmp();
        let mut v = open("/", h.path());
        v.priv_gate = None;
        v.new_session = None;
        v.priv_gate = Some(refuse);
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        privileged(&mut v, true, false);
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        let n = ns(&mut v);
        assert!(!n.priv_prompt_open());
        assert_eq!(n.error.as_deref(), Some("refused here"));
        assert_eq!(n.error_hint.as_deref(), Some("run it yourself"));
    }

    #[test]
    fn a_task_cannot_be_combined_with_the_toggles() {
        let h = tmp();
        let mut v = open("/", h.path());
        with_tasks(&mut v);
        ns(&mut v).task = "TM-12".into();
        privileged(&mut v, true, false);
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        let n = ns(&mut v);
        assert!(!n.priv_prompt_open());
        assert!(n.error.as_deref().unwrap().contains("task"));
        assert_eq!(n.focus, NewField::Task);
    }

    fn prompt_view(h: &Path, kind: usize, both: bool) -> ViewState {
        let mut v = open("/", h);
        ns(&mut v).kind = kind;
        privileged(&mut v, kind == 0 && !both, both);
        if both {
            flip(&mut v, NewField::Bypass);
        }
        v.edit_new_session(b"\r");
        v
    }

    #[test]
    fn the_prompt_wraps_the_whole_warning_at_narrow_widths_and_needs_room() {
        let h = tmp();
        let mut v = prompt_view(h.path(), 0, true);
        let shown = draw(&v, 30, 40);
        assert!(!shown.contains('\u{2026}'));
        for part in ["asking.", "SSH", "network", "(macOS).", "Type no-sandbox"] {
            assert!(shown.contains(part), "{part}");
        }
        assert!(v.priv_prompt_fits(Rect::new(0, 0, 30, 40)));
        assert!(!v.priv_prompt_fits(Rect::new(0, 0, 30, 6)));
        keys(&mut v, "no-sa");
        assert!(draw(&v, 30, 40).contains("> no-sa"));
    }

    #[test]
    fn hostile_bytes_in_the_prompt_cannot_reach_the_screen() {
        let h = tmp();
        let mut v = prompt_view(h.path(), 0, false);
        keys(&mut v, "a\x07b\x1b]0;x\x07c");
        let shown = draw(&v, 60, 20);
        assert!(!shown.chars().any(|c| c.is_control() && c != '\n'));
    }

    #[test]
    fn snapshot_privilege_prompt() {
        let h = tmp();
        let mut v = prompt_view(h.path(), 0, true);
        keys(&mut v, "no-s");
        snapshot("new_session_privileged", &draw(&v, 76, 14));
    }

    #[test]
    fn snapshot_privilege_prompt_narrow() {
        let h = tmp();
        let v = prompt_view(h.path(), 0, true);
        snapshot("new_session_privileged_narrow", &draw(&v, 34, 20));
    }

    #[test]
    fn snapshot_locked_privilege_rows_narrow() {
        let h = tmp();
        let mut v = open("/", h.path());
        ns(&mut v).kind = 1;
        v.new_session.as_mut().unwrap().priv_lock = None;
        snapshot("new_session_locked_narrow", &draw(&v, 40, 16));
    }

    #[test]
    fn snapshot_privilege_toggles_off() {
        let h = tmp();
        let v = open("/", h.path());
        snapshot("new_session_privileged_off", &draw(&v, 60, 16));
    }

    fn rem(agent: &str, bypass: bool, no_sandbox: bool) -> Remembered {
        Remembered {
            agent: agent.into(),
            bypass,
            no_sandbox,
            ..Remembered::default()
        }
    }

    fn open_remembered(kind: &str, r: &Remembered, h: &Path) -> ViewState {
        let mut v = ViewState::new(Vec::new(), "r");
        v.priv_gate = Some(test_gate);
        v.new_kind = Some(kind.into());
        v.open_new_session("/".into(), kinds(), h.to_path_buf());
        v.apply_remembered(r);
        v
    }

    fn hint(v: &ViewState) -> String {
        v.new_session
            .as_ref()
            .unwrap()
            .error_hint
            .clone()
            .unwrap_or_default()
    }

    fn on_cells_in_alert(v: &ViewState, f: NewField) -> bool {
        let ns = v.new_session.as_ref().unwrap();
        let rect = new_session_rect(AREA, ns);
        let row = field_rows(ns, inner(rect))
            .into_iter()
            .find(|(g, _)| *g == f)
            .unwrap()
            .1;
        let mut t = Terminal::new(TestBackend::new(AREA.width, AREA.height)).unwrap();
        t.draw(|fr| {
            let area = fr.area();
            draw_new_session(fr.buffer_mut(), area, v)
        })
        .unwrap();
        let buf = t.backend().buffer();
        (row.x..row.right()).any(|x| {
            buf[(x, row.y)].symbol() == "O"
                && buf[(x + 1, row.y)].symbol() == "n"
                && buf[(x, row.y)].fg == colors().bad
        })
    }

    #[test]
    fn remembered_flags_for_the_selected_agent_are_on_visible_and_still_ask() {
        let h = tmp();
        let mut v = open_remembered("claude", &rem("claude", true, true), h.path());
        assert!(ns(&mut v).bypass && ns(&mut v).no_sandbox);
        assert_eq!(hint(&v), "");
        let shown = draw(&v, 100, 30);
        assert!(shown.contains("Bypass and no sandbox are on, remembered from your last session"));
        assert!(on_cells_in_alert(&v, NewField::Bypass));
        assert!(on_cells_in_alert(&v, NewField::NoSandbox));
        assert!(!on_cells_in_alert(&v, NewField::Worktree));
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
    }

    #[test]
    fn the_remembered_line_counts_in_the_dialog_height_and_keeps_errors_visible() {
        let h = tmp();
        let plain = open("/", h.path());
        let v = open_remembered("claude", &rem("claude", true, false), h.path());
        let a = new_session_rect(AREA, plain.new_session.as_ref().unwrap());
        let b = new_session_rect(AREA, v.new_session.as_ref().unwrap());
        assert_eq!(b.height, a.height + 1);
        let mut v = v;
        ns(&mut v).error = Some("folder is required".into());
        let shown = draw(&v, 100, 30);
        assert!(shown.contains("Bypass is on, remembered from your last session"));
        assert!(shown.contains("folder is required"));
        assert!(shown.contains("Ctrl+R resumes a past session, Esc cancels"));
    }

    #[test]
    fn remembered_flags_for_another_agent_stay_off_with_a_note() {
        let h = tmp();
        let mut v = open_remembered("codex", &rem("claude", true, true), h.path());
        assert!(!ns(&mut v).bypass && !ns(&mut v).no_sandbox);
        assert_eq!(
            hint(&v),
            "Remembered bypass and no sandbox are off: they were set for claude"
        );
        let shown = draw(&v, 100, 30);
        assert!(shown.contains("were set for claude"));
        assert!(!shown.contains("remembered from your last session"));
        let mut v = open_remembered("codex", &rem("claude", false, true), h.path());
        assert!(!ns(&mut v).no_sandbox);
        assert_eq!(
            hint(&v),
            "Remembered no sandbox is off: it was set for claude"
        );
    }

    #[test]
    fn a_kind_without_a_bypass_mode_drops_only_the_bypass() {
        let h = tmp();
        let mut v = open_remembered("codex", &rem("codex", true, true), h.path());
        assert!(!ns(&mut v).bypass && ns(&mut v).no_sandbox);
        assert_eq!(
            hint(&v),
            "Remembered bypass is off: this agent has no bypass mode"
        );
        let shown = draw(&v, 100, 30);
        assert!(shown.contains("No sandbox is on, remembered from your last session"));
        assert!(on_cells_in_alert(&v, NewField::NoSandbox));
    }

    #[test]
    fn a_caller_lock_or_a_missing_gate_keeps_both_off_with_a_note() {
        let h = tmp();
        let mut v = ViewState::new(Vec::new(), "r");
        v.priv_gate = Some(test_gate);
        v.privileged_lock = Some("agent session".into());
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        v.apply_remembered(&rem("claude", true, true));
        assert!(!ns(&mut v).bypass && !ns(&mut v).no_sandbox);
        assert_eq!(
            hint(&v),
            "Remembered bypass and no sandbox are off: locked: agent session"
        );
        let mut v = ViewState::new(Vec::new(), "r");
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        v.apply_remembered(&rem("claude", true, false));
        assert!(!ns(&mut v).bypass);
        assert_eq!(hint(&v), "Remembered bypass is off: locked: unavailable");
    }

    #[test]
    fn nothing_remembered_means_no_note() {
        let h = tmp();
        for r in [rem("", false, false), rem("gone", false, false)] {
            let mut v = open_remembered("claude", &r, h.path());
            assert_eq!(hint(&v), "");
            assert!(!ns(&mut v).bypass && !ns(&mut v).no_sandbox);
            assert!(!draw(&v, 100, 30).contains("emembered"));
        }
    }

    #[test]
    fn changing_the_kind_or_a_toggle_clears_the_flags_and_the_remembered_line() {
        let h = tmp();
        let line = "remembered from your last session";
        let mut v = open_remembered("claude", &rem("claude", true, true), h.path());
        ns(&mut v).focus = NewField::Kind;
        v.edit_new_session(b"\x1b[C");
        assert!(!ns(&mut v).bypass && !ns(&mut v).no_sandbox);
        assert!(!draw(&v, 100, 30).contains(line));
        v.edit_new_session(b"\x1b[D");
        assert!(!draw(&v, 100, 30).contains(line));
        flip(&mut v, NewField::Bypass);
        assert!(!draw(&v, 100, 30).contains(line));

        let mut v = open_remembered("claude", &rem("claude", true, true), h.path());
        flip(&mut v, NewField::Bypass);
        assert!(!ns(&mut v).bypass && ns(&mut v).no_sandbox);
        assert!(!draw(&v, 100, 30).contains(line));
        assert!(!on_cells_in_alert(&v, NewField::NoSandbox) || ns(&mut v).no_sandbox);

        let mut v = open_remembered("claude", &rem("claude", true, true), h.path());
        let row = row_of(&mut v, NewField::Kind);
        click(&mut v, row.x + LABEL_W + 2, row.y);
        assert!(!ns(&mut v).bypass && !draw(&v, 100, 30).contains(line));

        let mut v = open_remembered("claude", &rem("claude", true, false), h.path());
        let row = row_of(&mut v, NewField::Bypass);
        click(&mut v, row.x + LABEL_W + 2, row.y);
        assert!(!ns(&mut v).bypass && !draw(&v, 100, 30).contains(line));
    }

    #[test]
    fn the_note_goes_away_with_the_next_edit() {
        let h = tmp();
        let mut v = open_remembered("codex", &rem("claude", true, false), h.path());
        assert!(!hint(&v).is_empty());
        flip(&mut v, NewField::Worktree);
        assert_eq!(hint(&v), "");
    }

    #[test]
    fn remembered_worktree_cards_and_rewind_are_applied_only_when_set() {
        let h = tmp();
        let r = Remembered {
            worktree: Some(true),
            permission_cards: Some(true),
            checkpoints: Some(false),
            ..Remembered::default()
        };
        let mut v = ViewState::new(Vec::new(), "r");
        v.priv_gate = Some(test_gate);
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        v.apply_remembered(&r);
        assert!(ns(&mut v).worktree && ns(&mut v).permission_cards && !ns(&mut v).checkpoints);

        let mut v = ViewState::new(Vec::new(), "r");
        v.worktree_default = true;
        v.permission_cards_default = true;
        v.cp.form_default = true;
        v.open_new_session("/".into(), kinds(), h.path().to_path_buf());
        v.apply_remembered(&Remembered::default());
        assert!(ns(&mut v).worktree && ns(&mut v).permission_cards && ns(&mut v).checkpoints);
        v.apply_remembered(&Remembered {
            worktree: Some(false),
            permission_cards: Some(false),
            checkpoints: Some(false),
            ..Remembered::default()
        });
        assert!(!ns(&mut v).worktree && !ns(&mut v).permission_cards && !ns(&mut v).checkpoints);
    }

    #[test]
    fn a_hostile_agent_id_in_the_note_is_cleaned() {
        let h = tmp();
        let v = open_remembered("codex", &rem("cla\x1b[31mude\u{7}", true, false), h.path());
        let note = hint(&v);
        assert!(!note.chars().any(|c| c.is_control()), "{note:?}");
        assert!(note.starts_with("Remembered bypass is off: it was set for"));
        let shown = draw(&v, 100, 30);
        assert!(!shown.contains('\x1b'));
    }

    #[test]
    fn a_failed_start_reopens_with_the_flags_off_and_no_remembered_line() {
        let h = tmp();
        let v = open_remembered("claude", &rem("claude", true, true), h.path());
        let mut saved = v.new_session.clone().unwrap();
        saved.clear_privileges();
        let mut v = v;
        v.reopen_new_session(saved);
        assert!(!ns(&mut v).bypass && !ns(&mut v).no_sandbox);
        assert!(!draw(&v, 100, 30).contains("remembered from your last session"));
    }

    #[test]
    fn ctrl_r_in_the_form_asks_to_resume_a_past_session_and_keeps_the_form() {
        let h = tmp();
        let mut v = open("/", h.path());
        assert_eq!(v.edit_new_session(b"\x12"), NewEdit::ResumePast);
        assert!(v.new_session.is_some());
        let mut v = open("/", h.path());
        ns(&mut v).focus = NewField::Name;
        assert_eq!(v.edit_new_session(b"ab\x12"), NewEdit::ResumePast);
        assert_eq!(ns(&mut v).name, "ab");
    }

    #[test]
    fn ctrl_r_is_ignored_during_the_review_and_the_typed_prompt() {
        let h = tmp();
        let mut v = prompt_view(h.path(), 0, true);
        assert_eq!(v.edit_new_session(b"\x12"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
        ready(&v);
        assert_eq!(v.edit_new_session(b"\x12"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
        let mut v = open("/", h.path());
        let dialog = ns(&mut v).clone();
        v.review_new_session(dialog, vec!["x".into()]);
        assert_eq!(v.edit_new_session(b"\x12"), NewEdit::Editing);
    }

    #[test]
    fn the_form_footer_names_ctrl_r() {
        let h = tmp();
        let v = open("/", h.path());
        let shown = draw(&v, 100, 30);
        assert!(
            shown.contains("Ctrl+R resumes a past session, Esc cancels"),
            "{shown}"
        );
    }

    fn past_draw(v: &ViewState, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| {
            let area = f.area();
            draw_past_prompt(f.buffer_mut(), area, v)
        })
        .unwrap();
        let buf = t.backend().buffer().clone();
        (0..h)
            .map(|y| {
                (0..w)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn past_ask() -> PrivAsk {
        test_gate(false, true).unwrap()
    }

    fn past_view(before: Vec<String>) -> ViewState {
        let mut v = ViewState::new(Vec::new(), "r");
        v.open_past_prompt(TypedPrompt::new(before, past_ask()));
        v
    }

    fn past_ready(v: &ViewState) {
        if let Some(p) = &v.past_prompt {
            p.seen
                .set(Instant::now().checked_sub(Duration::from_secs(1)));
        }
    }

    fn past_keys(v: &mut ViewState, text: &str) -> PastEdit {
        past_ready(v);
        let mut last = PastEdit::Editing;
        for c in text.chars() {
            let mut b = [0u8; 4];
            last = v.edit_past_prompt(c.encode_utf8(&mut b).as_bytes());
            if last != PastEdit::Editing {
                return last;
            }
        }
        last
    }

    #[test]
    fn the_past_prompt_confirms_only_the_exact_word() {
        let mut v = past_view(Vec::new());
        assert_eq!(past_keys(&mut v, "no-sandbox\r"), PastEdit::Confirmed);
        assert!(!v.past_prompt_open());
        for typed in ["No-sandbox\r", "no-sandbox \r", "no-sandbo\r", "\r"] {
            let mut v = past_view(Vec::new());
            assert_eq!(past_keys(&mut v, typed), PastEdit::Mismatch, "{typed:?}");
            assert!(!v.past_prompt_open());
        }
    }

    #[test]
    fn escape_cancels_the_past_prompt() {
        let mut v = past_view(Vec::new());
        assert_eq!(v.edit_past_prompt(b"\x1b"), PastEdit::Cancel);
        assert!(!v.past_prompt_open());
    }

    #[test]
    fn nothing_typed_before_the_past_prompt_was_shown_for_a_moment_counts() {
        let mut v = past_view(Vec::new());
        for c in "no-sandbox".chars() {
            let mut b = [0u8; 4];
            assert_eq!(
                v.edit_past_prompt(c.encode_utf8(&mut b).as_bytes()),
                PastEdit::Editing
            );
        }
        assert_eq!(v.edit_past_prompt(b"\r"), PastEdit::Editing);
        assert!(v.past_prompt_open());
    }

    #[test]
    fn a_whole_word_in_one_chunk_never_confirms_the_past_prompt() {
        for raw in ["no-sandbox\r", "\x1b[201~no-sandbox\r", "no-sandbox\n"] {
            let mut v = past_view(Vec::new());
            past_ready(&v);
            assert_eq!(v.edit_past_prompt(raw.as_bytes()), PastEdit::Editing);
            assert!(v.past_prompt_open());
            assert_eq!(v.edit_past_prompt(b"\r"), PastEdit::Mismatch);
        }
    }

    #[test]
    fn a_batch_of_forwards_clears_the_past_prompt_line() {
        let mut v = past_view(Vec::new());
        past_keys(&mut v, "no-san");
        assert!(!v.refuse_priv_batch(1));
        assert!(v.refuse_priv_batch(2));
        assert_eq!(past_keys(&mut v, "\r"), PastEdit::Mismatch);
        let mut v = past_view(Vec::new());
        past_keys(&mut v, "no-");
        v.refuse_priv_batch(3);
        assert!(past_draw(&v, 80, 20).contains("input was cleared"));
    }

    #[test]
    fn the_past_prompt_shows_the_details_the_warnings_and_the_word_in_order() {
        let before = vec![
            "warning: it may still be running".to_string(),
            "Resume this conversation?".to_string(),
            "  folder   /work/\x1b[2Jx".to_string(),
        ];
        let v = past_view(before);
        let shown = past_draw(&v, 100, 30);
        assert!(!shown.contains('\x1b'));
        let at = |needle: &str| {
            shown
                .find(needle)
                .unwrap_or_else(|| panic!("{needle}\n{shown}"))
        };
        assert!(at("may still be running") < at("Resume this conversation?"));
        assert!(at("Resume this conversation?") < at("/work/"));
        assert!(at("/work/") < at("warning: no sandbox"));
        assert!(at("warning: no sandbox") < at("Type no-sandbox"));
        assert!(shown.contains("Esc cancels"));
    }

    #[test]
    fn the_past_prompt_needs_room_and_its_cursor_follows_the_line() {
        let mut v = past_view(vec!["Resume this conversation?".into()]);
        assert!(v.past_prompt_fits(Rect::new(0, 0, 80, 30)));
        assert!(!v.past_prompt_fits(Rect::new(0, 0, 30, 5)));
        let area = Rect::new(0, 0, 80, 30);
        let before = super::past_prompt_cursor(v.past_prompt.as_ref().unwrap(), area).unwrap();
        past_keys(&mut v, "no");
        let after = super::past_prompt_cursor(v.past_prompt.as_ref().unwrap(), area).unwrap();
        assert_eq!(after.1, before.1);
        assert_eq!(after.0, before.0 + 2);
    }

    #[test]
    fn the_footer_names_the_field_keys() {
        let h = tmp();
        let v = open("/", h.path());
        assert!(draw(&v, 120, 40).contains("Tab/Shift+Tab next/prev field"));
        let narrow = draw(&v, 40, 40);
        assert!(narrow.contains("Tab/Shift+Tab"), "{narrow}");
        assert!(narrow.contains("next/prev"), "{narrow}");
        assert!(narrow.contains("field"), "{narrow}");
    }

    #[test]
    fn the_footer_wraps_at_narrow_widths_and_the_dialog_height_follows() {
        let h = tmp();
        let v = open("/", h.path());
        let ns = v.new_session.as_ref().unwrap();
        let height = |w| new_session_rect(Rect::new(0, 0, w, 40), ns).height;
        let wide = height(100);
        assert!(draw(&v, 100, 40).contains("Ctrl+R resumes a past session, Esc cancels"));
        assert_eq!(height(50), wide + 1);
        assert_eq!(height(40), wide + 2);
        for w in [50, 40] {
            let shown = draw(&v, w, 40);
            assert!(shown.contains("Enter starts,"), "{w}\n{shown}");
            assert!(shown.contains("cancels"), "{w}\n{shown}");
        }
    }

    fn fake_browse(_: &Path) -> Vec<String> {
        vec!["api".into(), ".cache".into(), "web".into()]
    }

    fn rec(path: &str, count: u32, live: bool) -> folder_pick::RecentDir {
        folder_pick::RecentDir {
            path: path.into(),
            last_ms: 0,
            count,
            live,
        }
    }

    fn at(h: &Path, name: &str) -> String {
        h.join(name).to_string_lossy().into_owned()
    }

    fn form(h: &Path) -> ViewState {
        for n in ["alpha", "beta", "gamma"] {
            std::fs::create_dir(h.join(n)).unwrap();
        }
        let mut v = open(&h.to_string_lossy(), h);
        ns(&mut v).browse_dir = fake_browse;
        v.set_new_folders(FolderData {
            recents: vec![
                rec(&at(h, "beta"), 5, false),
                rec(&at(h, "alpha"), 1, false),
                rec(&at(h, "gamma"), 1, false),
            ],
            pins: Vec::new(),
            worktrees: Vec::new(),
        });
        v
    }

    fn picking(h: &Path) -> ViewState {
        let mut v = form(h);
        v.edit_new_session(b"\x0f");
        v
    }

    fn picker_of(v: &ViewState) -> &Picker {
        ns_of(v).picker.as_ref().unwrap()
    }

    fn picker_rows(v: &ViewState) -> Vec<folder_pick::PickRow> {
        let n = ns_of(v);
        picker_of(v).rows(n.folders.as_ref().unwrap(), 0)
    }

    #[test]
    fn ctrl_o_opens_the_modal_from_any_field() {
        let h = tmp();
        let mut v = form(h.path());
        assert!(ns_of(&v).picker.is_none());
        for f in [
            NewField::Kind,
            NewField::Name,
            NewField::Where,
            NewField::Start,
        ] {
            ns(&mut v).focus = f;
            assert_eq!(v.edit_new_session(b"\x0f"), NewEdit::Editing);
            assert_eq!(picker_of(&v).mode, folder_pick::Mode::Recent);
            ns(&mut v).picker = None;
        }
    }

    #[test]
    fn enter_on_the_folder_field_opens_the_modal_instead_of_submitting() {
        let h = tmp();
        let mut v = form(h.path());
        ns(&mut v).focus = NewField::Folder;
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert!(ns_of(&v).picker.is_some());
        assert!(v.new_session.is_some());
    }

    #[test]
    fn enter_on_another_field_still_submits() {
        let h = tmp();
        let mut v = form(h.path());
        ns(&mut v).focus = NewField::Name;
        assert!(matches!(v.edit_new_session(b"\r"), NewEdit::Submit(_)));
    }

    #[test]
    fn enter_picks_closes_and_moves_focus_to_the_task_field() {
        let h = tmp();
        let mut v = picking(h.path());
        assert_eq!(v.edit_new_session(b"\x1b[B"), NewEdit::Editing);
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert!(ns_of(&v).picker.is_none());
        assert_eq!(ns_of(&v).folder, at(h.path(), "alpha"));
        assert_eq!(ns_of(&v).focus, NewField::Task);
    }

    #[test]
    fn enter_for_a_shell_moves_focus_to_the_name_field() {
        let h = tmp();
        let mut v = form(h.path());
        ns(&mut v).kind = 2;
        v.edit_new_session(b"\x0f\r");
        assert_eq!(ns_of(&v).focus, NewField::Name);
    }

    #[test]
    fn enter_without_moving_keeps_the_default_folder() {
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"\r");
        assert_eq!(ns_of(&v).folder, h.path().to_string_lossy());
        assert_eq!(ns_of(&v).focus, NewField::Task);
    }

    #[test]
    fn esc_closes_the_modal_and_keeps_the_old_folder() {
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"\x1b[B");
        assert_eq!(v.edit_new_session(b"\x1b"), NewEdit::Editing);
        assert!(ns_of(&v).picker.is_none());
        assert!(v.new_session.is_some());
        assert_eq!(ns_of(&v).folder, h.path().to_string_lossy());
        assert_eq!(v.edit_new_session(b"\x1b"), NewEdit::Cancel);
    }

    #[test]
    fn tab_on_the_form_never_changes_the_folder() {
        let h = tmp();
        let mut v = form(h.path());
        ns(&mut v).list_dir = fake_dirs;
        ns(&mut v).folder = "/r/b".into();
        ns(&mut v).focus = NewField::Folder;
        v.edit_new_session(b"\t");
        assert_eq!(ns_of(&v).folder, "/r/b");
        assert_eq!(ns_of(&v).focus, NewField::Task);
        v.edit_new_session(b"\x1b[Z");
        assert_eq!(ns_of(&v).focus, NewField::Folder);
        v.edit_new_session(b"\x1b[B");
        v.edit_new_session(b"\x1b[A");
        assert_eq!(ns_of(&v).folder, "/r/b");
    }

    #[test]
    fn typing_in_the_folder_field_without_the_modal_changes_nothing() {
        let h = tmp();
        let mut v = form(h.path());
        ns(&mut v).focus = NewField::Folder;
        let before = ns_of(&v).folder.clone();
        v.edit_new_session(b"xyz\x7f\x15");
        assert_eq!(ns_of(&v).folder, before);
        assert!(ns_of(&v).picker.is_none());
    }

    #[test]
    fn arrows_on_the_form_move_between_fields_only() {
        let h = tmp();
        let mut v = form(h.path());
        ns(&mut v).focus = NewField::Folder;
        v.edit_new_session(b"\x1b[B");
        assert_eq!(ns_of(&v).focus, NewField::Task);
        assert!(ns_of(&v).picker.is_none());
        v.edit_new_session(b"\x1b[A");
        assert_eq!(ns_of(&v).focus, NewField::Folder);
        assert!(ns_of(&v).picker.is_none());
    }

    #[test]
    fn up_and_down_stay_inside_the_modal_at_the_edges() {
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"\x1b[A");
        assert_eq!(ns_of(&v).focus, NewField::Folder);
        v.edit_new_session(&b"\x1b[B".repeat(5));
        assert_eq!(ns_of(&v).focus, NewField::Folder);
        assert!(ns_of(&v).picker.is_some());
    }

    #[test]
    fn tab_in_the_modal_never_leaves_it_and_only_completes_in_path_mode() {
        let h = tmp();
        let mut v = picking(h.path());
        ns(&mut v).list_dir = fake_dirs;
        let before = ns_of(&v).folder.clone();
        v.edit_new_session(b"\t");
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Browse);
        v.edit_new_session(b"\t");
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Worktrees);
        v.edit_new_session(b"\t\x1b[Z");
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Recent);
        assert!(ns_of(&v).picker.is_some());
        assert_eq!(ns_of(&v).folder, before);
        v.edit_new_session(b"/");
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Path);
        assert_eq!(ns_of(&v).folder, "/");
        v.edit_new_session(b"r/b");
        assert_eq!(ns_of(&v).folder, "/r/b");
        v.edit_new_session(b"\t");
        assert_eq!(ns_of(&v).folder, "/r/beta/");
        assert!(ns_of(&v).picker.is_some());
        assert_eq!(ns_of(&v).focus, NewField::Folder);
    }

    #[test]
    fn esc_in_path_mode_restores_the_folder_then_esc_closes() {
        let h = tmp();
        let mut v = picking(h.path());
        let before = ns_of(&v).folder.clone();
        v.edit_new_session(b"/abc");
        v.edit_new_session(b"\x1b");
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Recent);
        assert_eq!(ns_of(&v).folder, before);
        v.edit_new_session(b"\x1b");
        assert!(ns_of(&v).picker.is_none());
        assert_eq!(ns_of(&v).folder, before);
    }

    #[test]
    fn enter_in_path_mode_keeps_the_typed_path_and_moves_on() {
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"/tmp");
        v.edit_new_session(b"\r");
        assert!(ns_of(&v).picker.is_none());
        assert_eq!(ns_of(&v).folder, "/tmp");
        assert_eq!(ns_of(&v).focus, NewField::Task);
    }

    #[test]
    fn typing_letters_searches_and_enter_picks_the_top_match() {
        let h = tmp();
        let mut v = picking(h.path());
        assert_eq!(v.edit_new_session(b"g"), NewEdit::Editing);
        assert_eq!(v.edit_new_session(b"am"), NewEdit::Editing);
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Search);
        assert_eq!(picker_of(&v).query, "gam");
        v.edit_new_session(b"\r");
        assert_eq!(ns_of(&v).folder, at(h.path(), "gamma"));
        assert_eq!(ns_of(&v).focus, NewField::Task);
    }

    #[test]
    fn right_browses_left_goes_up_and_dot_shows_hidden_entries() {
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"\x1b[B");
        v.edit_new_session(b"\x1b[C");
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Browse);
        assert_eq!(picker_of(&v).dir, at(h.path(), "alpha"));
        assert_eq!(picker_rows(&v).len(), 3);
        v.edit_new_session(b".");
        assert!(picker_of(&v).hidden);
        assert_eq!(picker_rows(&v).len(), 4);
        v.edit_new_session(b"\x1b[D");
        assert_eq!(picker_of(&v).dir, h.path().to_string_lossy());
    }

    #[test]
    fn ctrl_p_pins_the_highlighted_folder_and_returns_the_list() {
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"\x1b[B");
        let pins = vec![at(h.path(), "alpha")];
        assert_eq!(v.edit_new_session(b"\x10"), NewEdit::Pins(pins.clone()));
        assert_eq!(v.new_folders.as_ref().unwrap().pins, pins);
        assert_eq!(picker_rows(&v)[0].path, pins[0]);
        assert!(picker_rows(&v)[0].pinned);
    }

    #[test]
    fn reopen_closes_the_modal() {
        let h = tmp();
        let mut v = picking(h.path());
        let dialog = v.new_session.take().unwrap();
        v.reopen_new_session(dialog);
        assert!(ns_of(&v).picker.is_none());
    }

    #[test]
    fn the_modal_opens_by_itself_when_there_is_no_default_folder() {
        let h = tmp();
        let v = open("", h.path());
        assert!(ns_of(&v).picker.is_some());
        assert_eq!(ns_of(&v).focus, NewField::Folder);
        let h = tmp();
        let v = form(h.path());
        assert!(ns_of(&v).picker.is_none());
    }

    #[test]
    fn the_auto_opened_modal_shows_recent_once_the_data_arrives() {
        let h = tmp();
        std::fs::create_dir(h.path().join("alpha")).unwrap();
        let mut v = open("", h.path());
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Path);
        v.set_new_folders(FolderData {
            recents: vec![rec(&at(h.path(), "alpha"), 1, false)],
            pins: Vec::new(),
            worktrees: Vec::new(),
        });
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Recent);
        v.edit_new_session(b"\x1b[B");
        v.edit_new_session(b"\x1b");
        assert!(ns_of(&v).picker.is_none());
        assert_eq!(ns_of(&v).folder, "");
        assert_eq!(v.edit_new_session(b"\x1b"), NewEdit::Cancel);
    }

    #[test]
    fn a_bypass_request_still_asks_for_the_word_after_the_modal() {
        let h = tmp();
        let mut v = form(h.path());
        flip(&mut v, NewField::Bypass);
        v.edit_new_session(b"\x0f\x1b[B\r");
        assert_eq!(ns_of(&v).focus, NewField::Task);
        ns(&mut v).focus = NewField::Start;
        assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
        assert!(ns(&mut v).priv_prompt_open());
        let NewEdit::Submit(req) = keys(&mut v, "bypass\r") else {
            panic!("expected submit");
        };
        assert!(req.bypass);
        assert_eq!(req.folder, at(h.path(), "alpha"));
    }

    #[test]
    fn ctrl_o_is_ignored_during_the_review_and_the_privilege_prompt() {
        let h = tmp();
        let mut v = form(h.path());
        ns(&mut v).review = Some(vec!["x".into()]);
        v.edit_new_session(b"\x0f");
        assert!(ns_of(&v).picker.is_none());
        ns(&mut v).review = None;
        flip(&mut v, NewField::Bypass);
        ns(&mut v).focus = NewField::Start;
        v.edit_new_session(b"\r");
        assert!(ns(&mut v).priv_prompt_open());
        v.edit_new_session(b"\x0f");
        assert!(ns_of(&v).picker.is_none());
    }

    #[test]
    fn paste_into_the_modal_searches_and_enter_picks_the_match() {
        let h = tmp();
        let mut v = picking(h.path());
        v.insert_new_session_text(b"gam");
        assert_eq!(picker_of(&v).mode, folder_pick::Mode::Search);
        v.edit_new_session(b"\r");
        assert_eq!(ns_of(&v).folder, at(h.path(), "gamma"));
    }

    #[test]
    fn paste_on_the_form_does_not_touch_the_folder() {
        let h = tmp();
        let mut v = form(h.path());
        ns(&mut v).focus = NewField::Folder;
        v.insert_new_session_text(b"/etc");
        assert_eq!(ns_of(&v).folder, h.path().to_string_lossy());
    }

    #[test]
    fn a_click_on_the_folder_row_opens_the_modal() {
        let h = tmp();
        let mut v = form(h.path());
        let row = row_of(&mut v, NewField::Folder);
        click(&mut v, row.x + 20, row.y);
        assert!(ns_of(&v).picker.is_some());
    }

    #[test]
    fn a_click_while_the_modal_is_open_keeps_the_dialog() {
        let h = tmp();
        let mut v = picking(h.path());
        click(&mut v, 0, AREA.height - 1);
        assert!(v.new_session.is_some());
        assert!(ns_of(&v).picker.is_some());
    }

    #[test]
    fn the_form_footer_names_ctrl_o() {
        let h = tmp();
        let v = form(h.path());
        assert!(draw(&v, 120, 40).contains("^O folder"));
        assert!(draw(&v, 40, 40).contains("^O folder"));
    }

    #[test]
    fn the_form_shows_only_the_chosen_path_while_the_modal_is_closed() {
        let h = tmp();
        let v = form(h.path());
        let shown = draw(&v, AREA.width, AREA.height);
        assert!(shown.contains("Folder"));
        assert!(!shown.contains("Recent"), "{shown}");
        assert!(!shown.contains("type to search"), "{shown}");
    }

    #[test]
    fn browsing_requests_child_marks_and_set_folder_mark_renders_them() {
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"\x1b[B\x1b[C");
        assert_eq!(
            v.take_folder_mark_requests(),
            vec![
                at(&h.path().join("alpha"), "api"),
                at(&h.path().join("alpha"), "web")
            ]
        );
        assert!(v.take_folder_mark_requests().is_empty());
        v.set_folder_mark(
            at(&h.path().join("alpha"), "api"),
            Some(FolderMark {
                branch: "feat/x".into(),
                dirty: true,
                merged: false,
            }),
        );
        let shown = draw(&v, AREA.width, AREA.height);
        assert!(shown.contains("git:feat/x ●dirty"), "{shown}");
    }

    #[test]
    fn the_modal_cursor_follows_search_and_path_input() {
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"ab");
        let ns = ns_of(&v);
        let (x, y) = new_session_cursor(ns, AREA).unwrap();
        assert_eq!(y, AREA.y + 1);
        assert_eq!(x, AREA.x + 1 + 8 + 2);
        let h = tmp();
        let mut v = picking(h.path());
        v.edit_new_session(b"/ab");
        let (x, y) = new_session_cursor(ns_of(&v), AREA).unwrap();
        assert_eq!(y, AREA.y + 2);
        assert_eq!(x, AREA.x + 1 + 2 + 3);
    }

    #[test]
    fn a_tiny_screen_with_the_modal_never_panics() {
        let h = tmp();
        let v = picking(h.path());
        for (w, hh) in [(1, 1), (10, 5), (25, 8), (30, 9), (60, 3)] {
            draw(&v, w, hh);
            new_session_cursor(ns_of(&v), Rect::new(0, 0, w, hh));
        }
    }

    fn picker_view(folder: &str) -> ViewState {
        let mut v = open(folder, Path::new("/work/home"));
        ns(&mut v).browse_dir = fake_browse;
        v.set_new_folders(FolderData {
            recents: vec![
                rec("/work/app", 9, false),
                rec("/work/app/web", 2, true),
                rec("/work/home/notes", 2, false),
                rec("/work/api", 3, false),
            ],
            pins: vec!["/work/infra".into()],
            worktrees: Vec::new(),
        });
        v.edit_new_session(b"\x0f");
        v
    }

    #[test]
    fn snapshot_picker_recent() {
        let v = picker_view("/work/app");
        snapshot(
            "new_session_picker_recent",
            &draw(&v, AREA.width, AREA.height),
        );
    }

    #[test]
    fn snapshot_picker_browse() {
        let mut v = picker_view("/work/app");
        v.edit_new_session(b"\x1b[B\x1b[B\x1b[C");
        v.set_folder_mark(
            "/work/app/api".into(),
            Some(FolderMark {
                branch: "feat/x".into(),
                dirty: true,
                merged: false,
            }),
        );
        snapshot(
            "new_session_picker_browse",
            &draw(&v, AREA.width, AREA.height),
        );
    }

    #[test]
    fn snapshot_picker_search() {
        let mut v = picker_view("/work/app");
        v.edit_new_session(b"ap");
        snapshot(
            "new_session_picker_search",
            &draw(&v, AREA.width, AREA.height),
        );
    }

    #[test]
    fn snapshot_picker_path() {
        let mut v = picker_view("/work/app");
        v.edit_new_session(b"~/co");
        snapshot(
            "new_session_picker_path",
            &draw(&v, AREA.width, AREA.height),
        );
    }

    mod remote_host {
        use super::*;
        use crate::attach::view::{Machine, MachineState};

        fn machine(name: &str) -> Machine {
            Machine {
                name: name.into(),
                state: MachineState::Online { latency_ms: 1 },
            }
        }

        fn scope(repos: &[&str], agents: &[&str]) -> HostScope {
            HostScope {
                repos: repos.iter().map(|s| s.to_string()).collect(),
                agents: agents.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            }
        }

        fn open_with(
            links: &[&str],
            scopes: &[(&str, HostScope)],
        ) -> (ViewState, tempfile::TempDir) {
            let h = tmp();
            let mut v = ViewState::new(Vec::new(), "r");
            v.priv_gate = Some(test_gate);
            v.machines = links.iter().map(|l| machine(l)).collect();
            v.host_scopes = scopes
                .iter()
                .map(|(l, s)| (l.to_string(), s.clone()))
                .collect();
            v.open_new_session("/home/x".into(), kinds(), h.path().to_path_buf());
            (v, h)
        }

        fn fields_of(v: &mut ViewState) -> Vec<NewField> {
            ns(v).fields()
        }

        #[test]
        fn without_followers_there_is_no_host_field() {
            let h = tmp();
            let mut v = open("/x", h.path());
            assert!(!fields_of(&mut v).contains(&NewField::Host));
            assert_eq!(fields_of(&mut v)[0], NewField::Kind);
        }

        #[test]
        fn the_host_field_comes_first_and_cycles_with_the_arrows() {
            let (mut v, _h) = open_with(&["spark", "lab"], &[]);
            assert_eq!(fields_of(&mut v)[0], NewField::Host);
            ns(&mut v).focus = NewField::Host;
            assert_eq!(ns(&mut v).remote(), None);
            v.edit_new_session(b"\x1b[C");
            assert_eq!(ns(&mut v).remote(), Some("spark"));
            v.edit_new_session(b"\x1b[C");
            assert_eq!(ns(&mut v).remote(), Some("lab"));
            v.edit_new_session(b"\x1b[C");
            assert_eq!(ns(&mut v).remote(), None);
            v.edit_new_session(b"\x1b[D");
            assert_eq!(ns(&mut v).remote(), Some("lab"));
            let (labels, sel) = option_labels(ns(&mut v), NewField::Host);
            assert_eq!(labels, ["this machine", "spark", "lab"]);
            assert_eq!(sel, 2);
        }

        #[test]
        fn a_follower_hides_local_only_fields_and_non_agent_kinds() {
            let (mut v, _h) = open_with(&["spark"], &[]);
            ns(&mut v).set_host(1);
            let f = fields_of(&mut v);
            for gone in [NewField::Worktree, NewField::Command] {
                assert!(!f.contains(&gone), "{gone:?}");
            }
            for kept in [
                NewField::Host,
                NewField::Kind,
                NewField::Folder,
                NewField::Task,
                NewField::Name,
                NewField::PermissionCards,
                NewField::Bypass,
                NewField::NoSandbox,
                NewField::Where,
                NewField::Checkpoints,
                NewField::Start,
            ] {
                assert!(f.contains(&kept), "{kept:?}");
            }
            let ids: Vec<&str> = ns(&mut v).kinds.iter().map(|k| k.id.as_str()).collect();
            assert_eq!(ids, ["claude", "codex"]);
        }

        #[test]
        fn the_hello_scope_flags_disallowed_agents_and_the_picker_lists_its_repos() {
            let (mut v, _h) = open_with(
                &["spark"],
                &[(
                    "spark",
                    scope(&["/srv/app", "/srv/lib"], &["codex", "aider"]),
                )],
            );
            ns(&mut v).set_host(1);
            let n = ns(&mut v);
            let ids: Vec<&str> = n.kinds.iter().map(|k| k.id.as_str()).collect();
            assert_eq!(ids, ["claude", "codex", "agent:aider"]);
            assert!(n
                .remote_agent_disallowed()
                .is_some_and(|m| m.contains("claude") && m.contains("tmgr link scope")));
            n.kind = 1;
            assert_eq!(n.remote_agent_disallowed(), None);
            assert_eq!(n.folder, "/srv/app");
            let paths: Vec<String> = n
                .folders
                .as_ref()
                .unwrap()
                .recents
                .iter()
                .map(|r| r.path.clone())
                .collect();
            assert_eq!(paths, ["/srv/app", "/srv/lib"]);
            assert!((n.browse_dir)(Path::new("/")).is_empty());
            n.set_host(0);
            assert_eq!(n.folder, "/home/x");
            assert!(n.folders.is_none());
            assert_eq!(n.kinds.len(), 4);
        }

        fn remote_form() -> (ViewState, tempfile::TempDir) {
            let (mut v, h) = open_with(
                &["spark", "mini"],
                &[("spark", scope(&["/srv/app", "/srv/lib"], &["codex"]))],
            );
            ns(&mut v).set_host(1);
            (v, h)
        }

        fn browse_reply(dir: &str, names: &[&str]) -> folder_pick::RemoteFolderReply {
            folder_pick::RemoteFolderReply::Browse {
                dir: dir.into(),
                entries: names.iter().map(|s| s.to_string()).collect(),
            }
        }

        fn reqs(v: &mut ViewState) -> Vec<(String, folder_pick::RemoteFolderReq)> {
            v.take_remote_folder_reqs()
        }

        #[test]
        fn switching_to_a_remote_host_queues_projects_and_worktrees_once() {
            let (mut v, _h) = remote_form();
            ns(&mut v).open_picker();
            assert_eq!(
                reqs(&mut v),
                [
                    ("spark".to_string(), folder_pick::RemoteFolderReq::Projects),
                    ("spark".to_string(), folder_pick::RemoteFolderReq::Worktrees),
                ]
            );
            assert!(reqs(&mut v).is_empty());
            assert!((ns(&mut v).browse_dir)(Path::new("/")).is_empty());
            ns(&mut v).set_host(0);
            assert!(reqs(&mut v).is_empty());
        }

        #[test]
        fn browse_on_a_remote_host_queues_the_dir_and_the_reply_fills_it() {
            let (mut v, _h) = remote_form();
            reqs(&mut v);
            ns(&mut v).open_picker();
            v.edit_new_session(b"\t");
            assert_eq!(
                reqs(&mut v),
                [(
                    "spark".to_string(),
                    folder_pick::RemoteFolderReq::Browse("/srv/app".into())
                )]
            );
            assert!(ns(&mut v).picker.as_ref().unwrap().entries.is_empty());
            assert!(ns(&mut v).mark_reqs.is_empty());
            v.apply_remote_folders(
                "spark",
                &folder_pick::RemoteFolderReq::Browse("/srv/app".into()),
                Ok(browse_reply("/srv/app", &["src", ".git", "docs"])),
            );
            assert_eq!(
                ns(&mut v).picker.as_ref().unwrap().entries,
                [".git", "docs", "src"]
            );
            v.edit_new_session(b"\x1b[B");
            v.edit_new_session(b"\x1b[C");
            assert_eq!(
                reqs(&mut v),
                [(
                    "spark".to_string(),
                    folder_pick::RemoteFolderReq::Browse("/srv/app/docs".into())
                )]
            );
            v.edit_new_session(b"\x1b[D");
            assert_eq!(ns(&mut v).picker.as_ref().unwrap().dir, "/srv/app");
            assert_eq!(ns(&mut v).picker.as_ref().unwrap().entries.len(), 3);
            assert!(reqs(&mut v).is_empty());
        }

        #[test]
        fn path_completion_on_a_remote_host_uses_the_cache_or_asks() {
            let (mut v, _h) = remote_form();
            reqs(&mut v);
            path_modal(&mut v, "/srv/app/s");
            assert_eq!(ns(&mut v).folder, "/srv/app/s");
            assert_eq!(
                reqs(&mut v),
                [(
                    "spark".to_string(),
                    folder_pick::RemoteFolderReq::Browse("/srv/app".into())
                )]
            );
            v.apply_remote_folders(
                "spark",
                &folder_pick::RemoteFolderReq::Browse("/srv/app".into()),
                Ok(browse_reply("/srv/app", &["src", "docs"])),
            );
            v.edit_new_session(b"\t");
            assert_eq!(ns(&mut v).folder, "/srv/app/src/");
            assert!(reqs(&mut v).is_empty());
        }

        #[test]
        fn remote_tilde_completes_from_the_first_scope_repo() {
            let (mut v, _h) = remote_form();
            reqs(&mut v);
            path_modal(&mut v, "~/");
            assert_eq!(
                reqs(&mut v),
                [(
                    "spark".to_string(),
                    folder_pick::RemoteFolderReq::Browse("/srv/app".into())
                )]
            );
        }

        #[test]
        fn remote_pins_are_queued_and_never_returned_for_local_saving() {
            let (mut v, _h) = remote_form();
            reqs(&mut v);
            ns(&mut v).open_picker();
            reqs(&mut v);
            assert_eq!(v.edit_new_session(b"\x10"), NewEdit::Editing);
            assert_eq!(
                reqs(&mut v),
                [(
                    "spark".to_string(),
                    folder_pick::RemoteFolderReq::Pin("/srv/app".into())
                )]
            );
            assert_eq!(ns(&mut v).folders.as_ref().unwrap().pins, ["/srv/app"]);
            assert!(v.new_folders.is_none());
            assert_eq!(v.edit_new_session(b"\x10"), NewEdit::Editing);
            assert_eq!(
                reqs(&mut v),
                [(
                    "spark".to_string(),
                    folder_pick::RemoteFolderReq::Unpin("/srv/app".into())
                )]
            );
            v.apply_remote_folders(
                "spark",
                &folder_pick::RemoteFolderReq::Pin("/srv/lib".into()),
                Ok(folder_pick::RemoteFolderReply::Pins(
                    vec!["/srv/lib".into()],
                )),
            );
            assert_eq!(ns(&mut v).folders.as_ref().unwrap().pins, ["/srv/lib"]);
        }

        #[test]
        fn project_and_worktree_replies_populate_the_picker_rows() {
            let (mut v, _h) = remote_form();
            reqs(&mut v);
            ns(&mut v).open_picker();
            v.apply_remote_folders(
                "spark",
                &folder_pick::RemoteFolderReq::Worktrees,
                Ok(folder_pick::RemoteFolderReply::Worktrees(vec![
                    folder_pick::WorktreeDir {
                        path: "/srv/app-wt/x".into(),
                        parent: "/srv/app".into(),
                        branch: "x".into(),
                        ..Default::default()
                    },
                ])),
            );
            v.apply_remote_folders(
                "spark",
                &folder_pick::RemoteFolderReq::Projects,
                Ok(folder_pick::RemoteFolderReply::Projects(FolderData {
                    recents: vec![
                        folder_pick::RecentDir {
                            path: "/srv/other".into(),
                            ..Default::default()
                        },
                        folder_pick::RecentDir {
                            path: "/srv/lib".into(),
                            ..Default::default()
                        },
                    ],
                    pins: vec!["/srv/other".into()],
                    worktrees: Vec::new(),
                })),
            );
            let d = ns(&mut v).folders.clone().unwrap();
            let paths: Vec<&str> = d.recents.iter().map(|r| r.path.as_str()).collect();
            assert_eq!(paths, ["/srv/other", "/srv/lib", "/srv/app"]);
            assert_eq!(d.pins, ["/srv/other"]);
            assert_eq!(d.worktrees.len(), 1);
            assert_eq!(picker_rows(&v)[0].path, "/srv/other");
        }

        #[test]
        fn stale_replies_are_ignored_and_errors_reach_the_form() {
            let (mut v, _h) = remote_form();
            reqs(&mut v);
            v.apply_remote_folders(
                "mini",
                &folder_pick::RemoteFolderReq::Projects,
                Ok(folder_pick::RemoteFolderReply::Pins(vec!["/x".into()])),
            );
            assert!(ns(&mut v).folders.as_ref().unwrap().pins.is_empty());
            v.apply_remote_folders(
                "mini",
                &folder_pick::RemoteFolderReq::Projects,
                Err("nope".into()),
            );
            assert_eq!(ns(&mut v).error, None);
            v.apply_remote_folders(
                "spark",
                &folder_pick::RemoteFolderReq::Projects,
                Err("link lost".into()),
            );
            assert_eq!(ns(&mut v).error.as_deref(), Some("link lost"));
            assert_eq!(ns(&mut v).folders.as_ref().unwrap().recents.len(), 2);
            ns(&mut v).set_host(0);
            v.apply_remote_folders(
                "spark",
                &folder_pick::RemoteFolderReq::Projects,
                Ok(folder_pick::RemoteFolderReply::Pins(vec!["/x".into()])),
            );
            assert!(ns(&mut v).folders.is_none());
            assert!(reqs(&mut v).is_empty());
        }

        #[test]
        fn an_empty_remote_agent_scope_fails_fast_as_deny_all() {
            let (mut v, _h) = open_with(&["spark"], &[("spark", scope(&["/srv/app"], &[]))]);
            ns(&mut v).set_host(1);
            assert!(ns(&mut v)
                .remote_agent_disallowed()
                .is_some_and(|m| m.contains("allows no agents") && m.contains("--agents all")));
            assert!(submit_err(&mut v).contains("allows no agents"));
        }

        #[test]
        fn older_followers_lock_approvals_and_rewind_until_updated() {
            let mut s = scope(&["/srv/app"], &["claude-code"]);
            s.remote_control = Some(true);
            s.allow_bypass = Some(false);
            s.allow_no_sandbox = Some(false);
            let (mut v, _h) = open_with(&["spark"], &[("spark", s)]);
            ns(&mut v).set_host(1);
            let n = ns(&mut v);
            assert_eq!(
                n.lock_of(NewField::PermissionCards).as_deref(),
                Some("update tmgr on spark")
            );
            assert_eq!(
                n.lock_of(NewField::Checkpoints).as_deref(),
                Some("update tmgr on spark")
            );
            assert_eq!(
                n.lock_of(NewField::Bypass).as_deref(),
                Some("disabled on spark")
            );
            assert_eq!(
                n.lock_of(NewField::NoSandbox).as_deref(),
                Some("disabled on spark")
            );
        }

        #[test]
        fn modern_follower_passes_permission_cards_and_checkpoints_on_submit() {
            let mut s = scope(&["/srv/app"], &["claude"]);
            s.remote_control = Some(true);
            s.supports_permission_cards = true;
            s.supports_checkpoints = true;
            let (mut v, _h) = open_with(&["spark"], &[("spark", s)]);
            ns(&mut v).set_host(1);
            ns(&mut v).permission_cards = true;
            ns(&mut v).checkpoints = true;
            ns(&mut v).focus = NewField::Start;
            let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
                panic!("not submitted");
            };
            assert!(req.permission_cards);
            assert_eq!(req.checkpoints, Some(true));
        }

        #[test]
        fn picking_a_repo_never_asks_for_folder_marks_or_saves_pins() {
            let (mut v, _h) = open_with(&["spark"], &[("spark", scope(&["/srv/app"], &[]))]);
            ns(&mut v).set_host(1);
            ns(&mut v).focus = NewField::Folder;
            assert_eq!(v.edit_new_session(b"\x10"), NewEdit::Editing);
            assert!(v.take_folder_mark_requests().is_empty());
            v.edit_new_session(b"\r");
            assert_eq!(ns(&mut v).folder, "/srv/app");
        }

        #[test]
        fn the_request_carries_the_host_and_skips_the_local_checks_and_confirmation() {
            let (mut v, _h) = open_with(
                &["spark"],
                &[("spark", scope(&["/srv/app"], &["claude", "codex"]))],
            );
            ns(&mut v).set_host(1);
            ns(&mut v).folder = "/not/on/this/machine/".into();
            ns(&mut v).task = "TM-12".into();
            ns(&mut v).focus = NewField::Start;
            let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
                panic!("not submitted");
            };
            assert_eq!(req.host.as_deref(), Some("spark"));
            assert_eq!(req.folder, "/not/on/this/machine");
            assert_eq!(req.task.as_deref(), Some("TM-12"));
            assert!(!req.bypass && req.pin.is_none());
            assert!(!req.worktree && !req.permission_cards);
            assert_eq!(req.checkpoints, None);
            assert!(matches!(req.kind, SpawnKind::Agent { .. }));
        }

        fn remote_privileged(bypass: bool, no_sandbox: bool) -> (ViewState, tempfile::TempDir) {
            let (mut v, h) = open_with(&["spark"], &[]);
            ns(&mut v).set_host(1);
            ns(&mut v).folder = "/srv/app".into();
            privileged(&mut v, bypass, no_sandbox);
            ns(&mut v).focus = NewField::Start;
            (v, h)
        }

        #[test]
        fn a_remote_privileged_submit_asks_the_typed_word_first() {
            let (mut v, _h) = remote_privileged(true, false);
            assert_eq!(v.edit_new_session(b"\r"), NewEdit::Editing);
            assert!(ns(&mut v).priv_prompt_open());
            assert_eq!(keys(&mut v, "bypas"), NewEdit::Editing);
            assert_eq!(keys(&mut v, "x\r"), NewEdit::Editing);
            assert!(!ns(&mut v).bypass);
        }

        #[test]
        fn the_pin_step_follows_the_word_only_for_a_remote_privileged_start() {
            let (mut v, _h) = remote_privileged(false, true);
            v.edit_new_session(b"\r");
            assert_eq!(keys(&mut v, "no-sandbox\r"), NewEdit::Editing);
            assert!(ns(&mut v).priv_prompt_open());
            let shown = draw(&v, 100, 30);
            assert!(shown.contains("Follower PIN for spark"), "{shown}");
            let NewEdit::Submit(req) = keys(&mut v, "1234\r") else {
                panic!("not submitted");
            };
            assert_eq!(req.pin.as_ref().map(FollowerPin::expose), Some("1234"));
            assert!(req.no_sandbox && req.host.as_deref() == Some("spark"));
            assert!(v.new_session.is_none());

            let h = tmp();
            let mut local = open("/", h.path());
            privileged(&mut local, true, false);
            local.edit_new_session(b"\r");
            let NewEdit::Submit(req) = keys(&mut local, "bypass\r") else {
                panic!("not submitted");
            };
            assert!(req.pin.is_none());
        }

        #[test]
        fn the_pin_is_masked_never_shown_and_redacted_in_debug() {
            let (mut v, _h) = remote_privileged(true, false);
            v.edit_new_session(b"\r");
            keys(&mut v, "bypass\r");
            keys(&mut v, "s3cret");
            let shown = draw(&v, 100, 30);
            assert!(
                shown.contains("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}"),
                "{shown}"
            );
            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(!format!("{:?}", ns(&mut v)).contains("s3cret"));
            let NewEdit::Submit(req) = keys(&mut v, "\r") else {
                panic!("not submitted");
            };
            assert!(!format!("{req:?}").contains("s3cret"));
        }

        #[test]
        fn an_empty_pin_is_refused_and_escape_cancels_the_step() {
            let (mut v, _h) = remote_privileged(true, false);
            v.edit_new_session(b"\r");
            keys(&mut v, "bypass\r");
            assert_eq!(keys(&mut v, "\r"), NewEdit::Editing);
            assert!(ns(&mut v).priv_prompt_open());
            assert!(draw(&v, 100, 30).contains("cannot be empty"));
            assert_eq!(v.edit_new_session(b"\x1b"), NewEdit::Editing);
            assert!(!ns(&mut v).priv_prompt_open());
        }

        #[test]
        fn a_relative_folder_and_a_junk_task_are_refused_there() {
            let (mut v, _h) = open_with(&["spark"], &[]);
            ns(&mut v).set_host(1);
            ns(&mut v).folder = "rel/dir".into();
            assert!(submit_err(&mut v).contains("absolute path on spark"));
            ns(&mut v).folder = "/srv/app".into();
            ns(&mut v).task = "fix the bug".into();
            assert!(submit_err(&mut v).contains("w<ws>:<id>"));
            ns(&mut v).task = "w1:7".into();
            ns(&mut v).focus = NewField::Start;
            assert!(matches!(v.edit_new_session(b"\r"), NewEdit::Submit(_)));
        }

        #[test]
        fn the_choice_is_remembered_and_local_pins_data_survives_the_round_trip() {
            let (mut v, h) = open_with(&["spark"], &[]);
            ns(&mut v).set_host(1);
            ns(&mut v).folder = "/srv/app".into();
            ns(&mut v).focus = NewField::Start;
            let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
                panic!("not submitted");
            };
            v.remember_new_session(&req, "claude");
            v.open_new_session("/home/x".into(), kinds(), h.path().to_path_buf());
            assert_eq!(ns(&mut v).remote(), None);
            v.restore_new_host();
            assert_eq!(ns(&mut v).remote(), Some("spark"));
            v.set_new_folders(FolderData::default());
            ns(&mut v).set_host(0);
            assert_eq!(ns(&mut v).folder, "/home/x");
            assert!(ns(&mut v).folders.is_some());
        }

        #[test]
        fn the_form_draws_the_host_row_and_a_click_selects_the_machine() {
            let (mut v, _h) = open_with(&["spark"], &[]);
            let text = draw(&v, 100, 30);
            assert!(
                text.contains("Run on") && text.contains("this machine"),
                "{text}"
            );
            let row = row_of(&mut v, NewField::Host);
            let (labels, sel) = option_labels(ns(&mut v), NewField::Host);
            let spans = option_spans(&labels, sel, value_avail(row));
            let (_, off, _) = spans[1];
            click(&mut v, value_x(row) + off + 1, row.y);
            assert_eq!(ns(&mut v).remote(), Some("spark"));
            let text = draw(&v, 100, 30);
            assert!(
                !text.contains("Worktree") && text.contains("Approvals") && text.contains("Rewind"),
                "{text}"
            );
        }

        #[test]
        fn scopes_that_arrive_late_update_an_open_remote_form() {
            let (mut v, _h) = open_with(&["spark"], &[]);
            ns(&mut v).set_host(1);
            assert_eq!(ns(&mut v).kinds.len(), 2);
            v.set_host_scopes(
                [("spark".to_string(), scope(&["/srv/app"], &["codex"]))]
                    .into_iter()
                    .collect(),
            );
            let n = ns(&mut v);
            assert_eq!(n.kinds.len(), 2);
            assert!(n.remote_agent_disallowed().is_some());
            assert_eq!(n.folder, "/srv/app");
        }

        #[test]
        fn remote_task_keys_are_preserved_verbatim_without_leader_catalog_substitution() {
            let (mut v, _h) =
                open_with(&["spark"], &[("spark", scope(&["/srv/app"], &["claude"]))]);
            ns(&mut v).tasks = vec![TaskOpt {
                key: "LEAD-12".into(),
                title: "TM-999 leader collision".into(),
            }];
            ns(&mut v).set_host(1);
            ns(&mut v).task = "TM-999".into();
            ns(&mut v).focus = NewField::Start;
            let NewEdit::Submit(req) = v.edit_new_session(b"\r") else {
                panic!("not submitted");
            };
            assert_eq!(req.task.as_deref(), Some("TM-999"));
        }
    }
}
