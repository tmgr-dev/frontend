use super::attach_chat::{self, ChatSub};
use super::attach_checkpoints;
use super::attach_chip::{chipper, ChipJob, Opener, SystemOpener};
use super::attach_clip::{clipboard_image, Clipboard, SystemClipboard};
use super::attach_consent::Reads;
use super::attach_device;
use super::attach_export;
use super::attach_git::{diff_pane_argv, git_worker, GitJob};
use super::attach_goto::{
    can_fork, fork_call, fork_name, goto_call, text_call, Found, FORK_PASTE_WAIT,
};
use super::attach_layouts;
use super::attach_links::{split_local, view_id, LinkMsg};
use super::attach_new::{
    self, cloud_ref, default_folder, dialog_for, execute_task, in_agent, installed_kinds,
    kind_label, lookup_cloud_task, place_session, prepare_remote, prepare_task, registers_shell,
    route, spawn_size, start_session, NewFlow, RemoteStart, Route, SpawnErr, TaskReview,
};
use super::attach_notes;
use super::attach_past::{self, Go, Shape};
use super::attach_prompts;
use super::attach_push;
use super::attach_questions::{claude_binary, question_real_home, questioner, QuestionJob};
use super::attach_remote::{
    attention_session, local_rows, prefs_for_runner, scroll_text, split_sizes, Moved, Remote, Sent,
};
use super::attach_restart::{fork_step, restart_step, ForkStep, Launch, RestartStep};
use super::attach_shell::{
    can_split, cwd_candidates, focus_new_pane, is_shell_session, ladder_for, merge_pending,
    process_cwd, push_typed, reap_ids, shell_argv, shell_name, size_hint, unique_name, watch_ids,
    Ladder, KILL_ONLY, STOP_LADDER,
};
use super::attach_signal::{minute_of_day, settings as signal_settings, SystemNotifier};
use super::attach_status::{peek_worker, status_worker, PeekJob};
use super::attach_summary::{claim, post_real, summarizer, unclaim, Generated, SummaryJob};
use super::attach_tasks;
use super::attach_templates;
use super::attach_title::{agent_src, title_real_home, titler, AgentSrc, TitleJob};
use super::attach_usage::{usage_source, usage_worker};
use super::menu::{self, dialog_path, load_dialog, save_dialog, DialogMemory};
use super::remote::RunView;
use super::run_task::Prepared;
use super::session_wt::{delete, plan_removal, Ask, Removal};
use super::watch as watcher;
use super::{connect, rerr};
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::cursor::{Hide, Show};
use ratatui::crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, BeginSynchronizedUpdate, EndSynchronizedUpdate,
    EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::crossterm::{execute, queue};
use ratatui::layout::Rect;
use ratatui::Terminal;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{self, IsTerminal, Read, Write};
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, SyncSender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tmgr_core::error::{Error, Kind, Result};
use tmgr_ipc::api::{
    caps, CheckpointStatus, CreateReq, Modes, PermissionAnswer, PermissionCard, RestoredRun,
    SessionInfo, Snapshot, StateKind, TaskRef,
};
use tmgr_ipc::proto::{valid_session_id, ServerMsg};
use tmgr_runner::attach::{
    clean_selection, cursor, deliver, enter_mouse, focus_on, kind_for_background, layout,
    mode_changes, open_urls, parse_osc11, paste_bytes, peer_bytes, probe, render, reset_modes,
    valid_pr_url, Action, AgentTitle, AttentionTracker, Cmd, Confirm, Control, CpAction, CpMsg,
    GitAction, GitInfo, Hit, InputSplitter, KindOpt, LayoutPrefs, Loc, NewEdit, NewRequest,
    NewSession, Notifier, PaletteEdit, PaletteEntry, PaletteMode, PaneInfo, PastEdit, Place,
    PostTarget, PrLookup, QEdit, Remembered, RenameEdit, ScreenSource, ScrollKey, ScrollState,
    ScrollText, SearchEdit, SessionRow, SessionStatus, SidebarEdit, SignalSettings, SignalTracker,
    SplitDir, SummaryAction, SummaryDraft, TaskChip, TaskOpt, ThemeKind, TypedPrompt, UsageBar,
    ViewState, OSC11_QUERY,
};
use tmgr_runner::client::{parse_event, AttachWriter, ScreenCache};
use tmgr_runner::daemon::RunnerConfig;
use tmgr_runner::questions::{self, Entry, Status, Store};
use tmgr_runner::sanitize::sanitize_text;
use tmgr_runner::wire::now_ms;

const TICK: Duration = Duration::from_millis(16);
const FRAME: Duration = Duration::from_millis(33);
const LIST_EVERY: Duration = Duration::from_secs(1);
const PROBE_EVERY: Duration = Duration::from_millis(2500);
const PROBE_RETRY: Duration = Duration::from_millis(250);
const TITLE_EVERY: Duration = Duration::from_secs(3);
const QUESTIONS_EVERY: Duration = Duration::from_secs(4);
const STATUS_EVERY: Duration = Duration::from_secs(1);
const SEND_DELAY: Duration = Duration::from_millis(80);
const GIT_EVERY: Duration = Duration::from_secs(5);
const USAGE_EVERY: Duration = Duration::from_secs(10);
const CHIP_EVERY: Duration = Duration::from_secs(5);
const LAYOUT_DEBOUNCE: Duration = Duration::from_millis(300);
const NOTICE_FOR: Duration = Duration::from_secs(3);
const QUEUE: usize = 256;
const RPC_TIMEOUT: Duration = Duration::from_secs(5);
const CLEANUP_WAIT: Duration = Duration::from_secs(1);
const CREATE_WAIT: Duration = Duration::from_secs(2);
const RESUME_WAIT: Duration = Duration::from_secs(30);
const SHELL_CLOSED: &str = "shell closed before it started";

static ACTIVE: AtomicBool = AtomicBool::new(false);
static SIGNAL: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(sig: libc::c_int) {
    SIGNAL.store(sig, Ordering::SeqCst);
}

pub(super) fn pending_signal() -> i32 {
    SIGNAL.load(Ordering::SeqCst)
}

fn restore() {
    if ACTIVE.swap(false, Ordering::SeqCst) {
        let mut out = io::stdout();
        let _ = out.write_all(&reset_modes());
        let _ = execute!(out, Show, LeaveAlternateScreen);
        let _ = disable_raw_mode();
        let _ = out.flush();
    }
}

pub(super) struct Guard;

impl Guard {
    pub(super) fn enter() -> io::Result<Guard> {
        enable_raw_mode()?;
        ACTIVE.store(true, Ordering::SeqCst);
        let guard = Guard;
        execute!(io::stdout(), EnterAlternateScreen, Hide)?;
        io::stdout().write_all(b"\x1b[?2004h")?;
        io::stdout().flush()?;
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            menu::kill_smart();
            restore();
            previous(info);
        }));
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            unsafe { libc::signal(sig, on_signal as *const () as libc::sighandler_t) };
        }
        Ok(guard)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        restore();
    }
}

#[allow(clippy::large_enum_variant)]
pub(super) enum Msg {
    Stdin(Vec<u8>),
    StdinClosed,
    Server(ServerMsg),
    Down(String),
    Link(LinkMsg),
    Sessions(Vec<SessionInfo>),
    PermCards(Vec<PermissionCard>),
    PermAnswered {
        card: String,
        result: std::result::Result<(), String>,
    },
    Worktree(Removal),
    Locs(Vec<(String, Loc)>),
    Titles(Vec<(String, Option<AgentTitle>)>),
    Status(HashMap<String, SessionStatus>),
    Usage(UsageBar),
    Git(HashMap<String, GitInfo>),
    Folders(tmgr_runner::attach::FolderData),
    FolderMark(String, Option<tmgr_runner::attach::FolderMark>),
    Checkpoints(CpMsg),
    CheckpointsNote(String),
    Summary(Generated),
    Exported(std::result::Result<String, String>),
    NotesSent(std::result::Result<String, String>),
    ChatRooms(std::result::Result<Vec<tmgr_ipc::chat::RoomInfo>, String>),
    ChatMachines(Vec<(String, String)>),
    ChatHistory {
        room: tmgr_ipc::chat::RoomRef,
        before: Option<String>,
        result: std::result::Result<Vec<tmgr_ipc::chat::ChatMessage>, String>,
    },
    ChatSent {
        room: tmgr_ipc::chat::RoomRef,
        result: std::result::Result<tmgr_ipc::chat::ChatMessage, (bool, String)>,
    },
    ChatInjected {
        room: tmgr_ipc::chat::RoomRef,
        mention_id: String,
        result: std::result::Result<(), String>,
    },
    ChatPush(Box<tmgr_ipc::chat::ChatMessage>),
    ChatDown(String),
    ChatReceipt(String),
    Pushed(std::result::Result<(), String>),
    Posted(std::result::Result<String, String>, Box<SummaryDraft>),
    Chips(HashMap<String, TaskChip>),
    Peek {
        session: String,
        sub: String,
        lines: Vec<String>,
    },
    Questions(Vec<Entry>, Reads),
    Goto {
        session: String,
        question: String,
        result: std::result::Result<Option<Found>, String>,
    },
    Forked {
        source: String,
        prefill: String,
        conversation: String,
        result: std::result::Result<RestoredRun, String>,
    },
    Created {
        result: std::result::Result<SessionInfo, String>,
        dir: SplitDir,
        target: String,
    },
    Spawned {
        id: u64,
        result: std::result::Result<SessionInfo, SpawnErr>,
        req: NewRequest,
        target: String,
    },
    Resumed {
        old: String,
        result: std::result::Result<RestoredRun, String>,
    },
    PastPrepared {
        result: std::result::Result<attach_past::Ready, SpawnErr>,
        size: (u16, u16),
    },
    PastStarted {
        result: std::result::Result<SessionInfo, String>,
        fork: bool,
    },
    TemplateStarted {
        result: std::result::Result<SessionInfo, SpawnErr>,
        req: NewRequest,
        target: String,
        prompt: String,
    },
    RemotePrepared {
        flow: Option<u64>,
        result: std::result::Result<RemoteStart, SpawnErr>,
        req: NewRequest,
        target: String,
    },
    RemoteStarted {
        flow: Option<u64>,
        result: std::result::Result<RunView, String>,
        req: NewRequest,
        target: String,
        prompt: Option<String>,
    },
    LayoutStarted {
        saved: String,
        req: NewRequest,
        result: std::result::Result<SessionInfo, SpawnErr>,
        generation: u64,
    },
    Tasks(std::result::Result<Vec<TaskOpt>, String>),
    ScrollText {
        session: String,
        result: std::result::Result<ScrollText, String>,
    },
    ClipImage {
        session: String,
        image: Vec<u8>,
        bracketed: bool,
    },
    TaskPrepared {
        id: u64,
        result: std::result::Result<Prepared, SpawnErr>,
        req: NewRequest,
        target: String,
        size: (u16, u16),
    },
}

enum Exit {
    Detached,
    Signal(i32),
    Lost(String),
}

struct Screens<'a>(&'a ScreenCache);

impl ScreenSource for Screens<'_> {
    fn snapshot(&self, session: &str) -> Option<&Snapshot> {
        self.0.snapshot(session)
    }
}

fn outbound_denial(reads: Reads) -> Option<&'static str> {
    reads.denial(tmgr_runner::attach::Format::Claude)
}

fn short_age(now: u64, since: u64) -> String {
    let s = now.saturating_sub(since) / 1000;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        3600..=86399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

fn attention_target(view: &ViewState) -> Option<&str> {
    if view.sidebar_focus.is_some()
        || view.new_session.is_some()
        || view.past_prompt.is_some()
        || view.palette.is_some()
        || view.qmenu.is_some()
        || view.perm_overlay_open()
        || view.confirm.is_some()
        || view.rename.is_some()
        || view.filter_input()
        || view.layout_offer.is_some()
        || view.help
    {
        return None;
    }
    view.focused_session()
}

fn is_user_action(view: &ViewState, action: &Action) -> bool {
    match action {
        Action::FocusIn | Action::FocusOut => false,
        Action::Forward(_) | Action::Drop(_) | Action::Paste { .. } => {
            attention_target(view).is_none()
        }
        _ => true,
    }
}

fn is_watcher_argv(argv: &[String]) -> bool {
    argv.windows(2).any(|w| w[0] == "runner" && w[1] == "watch")
        && argv.iter().any(|a| a == "--cmd")
}

fn offer_answer(data: &[u8]) -> bool {
    matches!(data, [b'y' | b'Y' | b'n' | b'N'] | [0x1b])
}

fn session_kind(s: &SessionInfo) -> Option<String> {
    if is_shell_session(&s.argv, &s.name) {
        Some("shell".to_string())
    } else {
        Some(format!("agent:{}", s.profile.as_ref()?))
    }
}

fn sandboxed_roots(
    rows: &[SessionRow],
    starts: &HashMap<String, (String, u32)>,
    unsandboxed: &HashSet<String>,
) -> Vec<PathBuf> {
    rows.iter()
        .filter(|r| !unsandboxed.contains(&r.id))
        .filter_map(|r| starts.get(&r.id))
        .map(|(start, _)| PathBuf::from(start))
        .collect()
}

fn git_branch_only(
    id: &str,
    cwds: &[PathBuf],
    unsandboxed: &HashSet<String>,
    sandboxed: &[PathBuf],
) -> bool {
    !unsandboxed.contains(id)
        || cwds.iter().any(|c| {
            tmgr_queue::workdir::in_queue_run_dir(c) || sandboxed.iter().any(|s| c.starts_with(s))
        })
}

fn rows(list: &[SessionInfo]) -> Vec<SessionRow> {
    rows_outside(list, super::host_session())
}

fn rows_outside(list: &[SessionInfo], host: Option<&str>) -> Vec<SessionRow> {
    let now = now_ms();
    list.iter()
        .filter(|s| host != Some(s.id.as_str()))
        .map(|s| SessionRow {
            id: s.id.clone(),
            name: if super::manager::is_unrestricted(s) {
                format!("UNRESTRICTED manager: no sandbox, bypass | {}", s.name)
            } else {
                s.name.clone()
            },
            state: s.state.clone(),
            age: short_age(now, s.state.since_ms),
            you: s.human_s,
            esc: s.argv.iter().any(|a| {
                let n = a.rsplit('/').next().unwrap_or(a);
                n.contains("claude") || n.contains("codex")
            }),
            resumed_from: s.resumed_from.clone(),
        })
        .collect()
}

struct App {
    view: ViewState,
    mouse: bool,
    cache: ScreenCache,
    splitter: InputSplitter,
    scroll_mode: bool,
    writer: AttachWriter,
    human_time: bool,
    chat_cap: bool,
    chat_mention_cap: bool,
    chat_sub: Option<ChatSub>,
    device: Option<Arc<attach_device::Paired>>,
    _device_poll: Option<attach_chat::DevicePoller>,
    window_focused: bool,
    focus_seen: bool,
    last_user: Instant,
    attention: AttentionTracker,
    prefs_tx: Sender<Value>,
    perm_tx: Sender<PermissionAnswer>,
    cfg: RunnerConfig,
    tx: SyncSender<Msg>,
    starts: HashMap<String, (String, u32)>,
    unsandboxed: HashSet<String>,
    pending: HashMap<String, Instant>,
    creating: HashMap<String, String>,
    new_flow: NewFlow,
    new_memory: Option<PathBuf>,
    typed: Option<(String, Vec<u8>)>,
    removing: HashSet<String>,
    stopped: HashSet<String>,
    resuming: HashMap<String, Instant>,
    shell_ids: HashSet<String>,
    paste_to: Option<String>,
    paste_peers: Vec<String>,
    last_interrupt: Option<(String, Instant)>,
    dirty: bool,
    size: (u16, u16),
    sent_sizes: HashMap<String, (u16, u16)>,
    watched: Option<Vec<String>>,
    prev_modes: Option<Modes>,
    last_prefs: Option<LayoutPrefs>,
    scrolled: Option<(String, u32)>,
    notice_until: Option<Instant>,
    worktree_offer: Option<(Ask, String)>,
    worktree_held: Option<String>,
    probe_tx: SyncSender<Vec<ProbeJob>>,
    probe_pending: bool,
    tried: HashSet<String>,
    last_probe: Instant,
    agents: HashMap<String, AgentSrc>,
    launches: HashMap<String, Launch>,
    title_tx: SyncSender<Vec<TitleJob>>,
    title_pending: bool,
    titles_tried: HashSet<String>,
    exit_scanned: HashSet<String>,
    last_title: Instant,
    chip_tx: SyncSender<Vec<ChipJob>>,
    chip_pending: bool,
    last_chip: Instant,
    session_tasks: HashMap<String, (Option<TaskRef>, u64)>,
    web_base: String,
    opener: Box<dyn Opener>,
    clipboard: Box<dyn Clipboard>,
    text_pending: Option<String>,
    clip_busy: Arc<AtomicBool>,
    text_dirty: bool,
    text_at: Instant,
    signals: SignalTracker,
    signal_cfg: SignalSettings,
    prompt_send: bool,
    summary_mode: SummaryMode,
    push_cfg: tmgr_runner::attach::PushSettings,
    push: tmgr_runner::attach::PushTracker,
    push_tx: SyncSender<(String, tmgr_core::notify::PushPayload)>,
    push_dir: PathBuf,
    summary_tx: SyncSender<SummaryJob>,
    summary_auto: HashMap<String, SummaryDraft>,
    summary_dir: PathBuf,
    running_seen: HashSet<String>,
    claude: Option<PathBuf>,
    send_enter: Option<(String, Instant)>,
    prompts_dir: Option<PathBuf>,
    layouts_dir: Option<PathBuf>,
    layouts_seen: Vec<String>,
    notifier: Box<dyn Notifier>,
    peek_tx: SyncSender<PeekJob>,
    peek_pending: bool,
    last_peek: Instant,
    status_tx: SyncSender<Vec<QuestionJob>>,
    status_pending: bool,
    last_status: Instant,
    usage_tx: SyncSender<Vec<QuestionJob>>,
    git_tx: SyncSender<Vec<GitJob>>,
    marks_tx: mpsc::Sender<Vec<String>>,
    git_pending: bool,
    last_git: Instant,
    usage_pending: bool,
    last_usage: Instant,
    last_watch: Instant,
    question_tx: SyncSender<Vec<QuestionJob>>,
    question_pending: bool,
    last_question: Instant,
    question_exited: HashSet<String>,
    reads: Reads,
    reads_notified: bool,
    qstore: Store,
    forking: HashSet<String>,
    fork_paste: HashMap<String, (String, Instant)>,
    template_ids: HashMap<String, bool>,
    remote: Remote,
    past: Option<menu::State>,
    past_busy: bool,
    past_hold: Option<PastHold>,
    past_resumes: HashSet<String>,
    past_forks: HashSet<String>,
}

struct PastHold {
    go: Go,
    size: (u16, u16),
}

#[derive(Debug, PartialEq, Eq)]
enum PastRoute {
    Overlay,
    Swallow,
    Close,
    Pass,
}

fn past_route(open: bool, confirm: bool, action: &Action) -> PastRoute {
    if !open || confirm {
        return PastRoute::Pass;
    }
    match action {
        Action::Forward(_) | Action::Paste { .. } | Action::Drop(_) => PastRoute::Overlay,
        Action::Mouse(_) | Action::Scroll(_) => PastRoute::Swallow,
        Action::Cmd(Cmd::ResumePast) => PastRoute::Pass,
        Action::Cmd(_) => PastRoute::Close,
        Action::FocusIn | Action::FocusOut => PastRoute::Pass,
    }
}

fn menu_agent(kind_id: &str) -> Option<&'static str> {
    match kind_id {
        "claude" => Some("claude-code"),
        "codex" => Some("codex"),
        _ => None,
    }
}

fn dialog_agent(d: &NewSession) -> Option<&'static str> {
    d.kinds.get(d.kind).and_then(|k| menu_agent(&k.id))
}

type ProbeJob = (String, u32, String);

fn open_with_memory(
    view: &mut ViewState,
    folder: String,
    kinds: Vec<KindOpt>,
    home: PathBuf,
    path: Option<&Path>,
) {
    view.open_new_session(folder, kinds, home);
    let m = path.map(load_dialog).unwrap_or_default();
    view.apply_remembered(&Remembered {
        agent: m.agent,
        bypass: m.bypass,
        no_sandbox: m.no_sandbox,
        worktree: m.worktree,
        permission_cards: m.permission_cards,
        checkpoints: m.checkpoints,
    });
}

fn save_dialog_memory(
    path: Option<&Path>,
    dialog: Option<&NewSession>,
    started: bool,
    req: &NewRequest,
) {
    let (Some(path), Some(dialog), true) = (path, dialog, started) else {
        return;
    };
    if req.task.is_some() || !matches!(req.kind, tmgr_runner::attach::SpawnKind::Agent { .. }) {
        return;
    }
    let Some(kind) = dialog.kinds.get(dialog.kind) else {
        return;
    };
    let _ = save_dialog(
        path,
        &DialogMemory {
            agent: kind.id.clone(),
            bypass: req.bypass,
            no_sandbox: req.no_sandbox,
            worktree: Some(req.worktree),
            permission_cards: Some(dialog.permission_cards),
            checkpoints: req.checkpoints,
        },
    );
}

impl App {
    fn on_msg(&mut self, msg: Msg) -> io::Result<Option<Exit>> {
        self.enable_checkpoints_for(&msg);
        match msg {
            Msg::Stdin(bytes) => return self.on_stdin(&bytes),
            Msg::StdinClosed => return Ok(Some(Exit::Detached)),
            Msg::Down(why) => return Ok(Some(Exit::Lost(why))),
            Msg::Link(msg) => self.on_link(msg),
            Msg::Sessions(list) => self.on_sessions(&list),
            Msg::PermCards(cards) => {
                self.view.perm_clock(now_ms());
                if self.view.set_perm_cards(cards) {
                    self.dirty = true;
                }
            }
            Msg::PermAnswered { card, result } => {
                self.dirty = true;
                if let Err(e) = result {
                    self.view.perm_refused(&card);
                    self.notify(&format!("permission: {}", sanitize_text(&e)));
                }
            }
            Msg::Locs(found) => {
                self.probe_pending = false;
                if self.view.set_locs(self.area(), found) {
                    self.dirty = true;
                }
            }
            Msg::Titles(found) => {
                self.title_pending = false;
                if self.view.set_titles(found) {
                    self.dirty = true;
                }
            }
            Msg::Peek {
                session,
                sub,
                lines,
            } => {
                self.peek_pending = false;
                if self.view.set_peek(&session, &sub, lines) {
                    self.dirty = true;
                }
            }
            Msg::Chips(found) => {
                self.chip_pending = false;
                if self.view.set_chips(found) {
                    self.dirty = true;
                }
            }
            Msg::Status(found) => {
                self.status_pending = false;
                if self.view.set_status(found) {
                    self.dirty = true;
                }
            }
            Msg::Summary(done) => self.on_summary(done),
            Msg::NotesSent(result) => {
                self.dirty = true;
                let (ok, text) = match result {
                    Ok(text) => (true, text),
                    Err(e) => (false, e),
                };
                self.view.notes_sent(ok, &text);
                self.notify(&text);
            }
            Msg::ChatMachines(labels) => {
                if let Some(c) = self.view.chat.as_mut() {
                    c.set_machine_labels(labels.into_iter().collect());
                }
            }
            Msg::ChatRooms(result) => {
                self.dirty = true;
                let action = self.view.chat.as_mut().and_then(|c| match result {
                    Ok(rooms) => c.set_rooms(rooms),
                    Err(e) => {
                        c.rooms_failed(&e);
                        None
                    }
                });
                self.chat_actions(action.into_iter().collect());
            }
            Msg::ChatHistory {
                room,
                before,
                result,
            } => {
                self.dirty = true;
                if let Some(c) = self.view.chat.as_mut() {
                    let ok = result.is_ok();
                    c.history(&room, before.as_deref(), result);
                    if before.is_none() {
                        c.history_done(&room, ok, now_ms());
                    }
                }
            }
            Msg::ChatSent { room, result } => {
                self.dirty = true;
                if let Some(c) = self.view.chat.as_mut() {
                    c.sent(&room, result);
                }
            }
            Msg::ChatInjected {
                room,
                mention_id,
                result,
            } => {
                self.dirty = true;
                if let Some(c) = self.view.chat.as_mut() {
                    c.injected(&room, &mention_id, result);
                }
            }
            Msg::ChatPush(message) => {
                self.dirty = true;
                if let Some(c) = self.view.chat.as_mut() {
                    c.push(*message);
                }
            }
            Msg::ChatDown(e) => {
                self.dirty = true;
                if self.view.chat.is_some() {
                    self.notify(&format!("chat live updates stopped: {e}"));
                }
            }
            Msg::ChatReceipt(note) => {
                self.dirty = true;
                self.notify(&note);
            }
            Msg::Pushed(result) => {
                if let Err(e) = result {
                    self.notify(&format!("phone push failed: {e}"));
                }
            }
            Msg::Exported(result) => {
                self.dirty = true;
                match result {
                    Ok(text) => self.notify(&text),
                    Err(e) => self.notify(&format!("export failed: {e}")),
                }
            }
            Msg::Posted(result, draft) => {
                self.dirty = true;
                match result {
                    Ok(text) => self.notify(&text),
                    Err(e) => {
                        self.view.queue_summary(*draft);
                        self.notify(&format!("summary not posted: {e} (Ctrl-] S to retry)"));
                    }
                }
            }
            Msg::Git(found) => {
                self.git_pending = false;
                if self.view.set_git(found) {
                    self.dirty = true;
                }
            }
            Msg::Checkpoints(msg) => {
                if self.view.cp_msg(msg) {
                    self.dirty = true;
                }
            }
            Msg::CheckpointsNote(note) => self.notify(&note),
            Msg::Usage(bar) => {
                self.usage_pending = false;
                if self.view.set_usage(bar) {
                    self.dirty = true;
                }
            }
            Msg::Questions(entries, reads) => {
                self.question_pending = false;
                self.on_reads(reads);
                if self.view.set_questions(entries) {
                    self.dirty = true;
                }
            }
            Msg::Goto {
                session,
                question,
                result,
            } => self.on_goto(&session, &question, result),
            Msg::Forked {
                source,
                prefill,
                conversation,
                result,
            } => self.on_forked(&source, (prefill, &conversation), result),
            Msg::Created {
                result,
                dir,
                target,
            } => self.on_created(result, dir, &target),
            Msg::Spawned {
                id,
                result,
                req,
                target,
            } => self.on_spawned(id, result, &req, &target),
            Msg::Worktree(removal) => self.on_worktree(removal),
            Msg::Resumed { old, result } => self.on_resumed(&old, result),
            Msg::PastPrepared { result, size } => self.on_past_prepared(result, size),
            Msg::PastStarted { result, fork } => self.on_past_started(result, fork),
            Msg::TemplateStarted {
                result,
                req,
                target,
                prompt,
            } => self.on_template_started(result, &req, &target, prompt),
            Msg::RemotePrepared {
                flow,
                result,
                req,
                target,
            } => self.on_remote_prepared(flow, result, req, target),
            Msg::RemoteStarted {
                flow,
                result,
                req,
                target,
                prompt,
            } => self.on_remote_started(flow, result, req, target, prompt),
            Msg::LayoutStarted {
                saved,
                req,
                result,
                generation,
            } => self.on_layout_started(&saved, &req, result, generation),
            Msg::ClipImage {
                session,
                image,
                bracketed,
            } => {
                if let Some(note) = self.remote.paste_image(&session, image, bracketed) {
                    self.notify(&note);
                }
            }
            Msg::ScrollText { session, result } => {
                self.text_pending = None;
                self.text_at = Instant::now();
                self.dirty = true;
                let waiting = self.view.msel_waiting();
                let active = waiting
                    || ((self.view.search.is_some() || self.view.copy.is_some())
                        && self.view.scroll.is_some());
                match result {
                    Ok(text) if active && self.view.focused_session() == Some(session.as_str()) => {
                        let rows = self.page() + 1;
                        self.view.set_scroll_text(text, rows);
                        if waiting {
                            self.view.finish_msel();
                            if self.view.search.is_none() && self.view.copy.is_none() {
                                self.view.stext = None;
                            }
                            self.copy_out();
                        }
                    }
                    Ok(_) => {
                        if waiting
                            && self
                                .view
                                .msel
                                .as_ref()
                                .is_some_and(|m| m.session == session)
                        {
                            self.view.clear_msel();
                        }
                    }
                    Err(e) if waiting => {
                        self.view.clear_msel();
                        self.notify(&e);
                    }
                    Err(e) => {
                        self.view.clear_find();
                        self.view.scroll = None;
                        self.sync_scroll_mode();
                        self.notify(&e);
                    }
                }
            }
            Msg::Folders(data) => {
                self.view.set_new_folders(data);
                self.dirty = true;
            }
            Msg::FolderMark(path, mark) => {
                self.view.set_folder_mark(path, mark);
                self.dirty = true;
            }
            Msg::Tasks(result) => {
                match result {
                    Ok(tasks) => self.view.set_new_tasks(tasks, None),
                    Err(note) => self.view.set_new_tasks(Vec::new(), Some(note)),
                }
                self.dirty = true;
            }
            Msg::TaskPrepared {
                id,
                result,
                req,
                target,
                size,
            } => self.on_task_prepared(id, result, req, target, size),
            Msg::Server(ServerMsg::Closed { reason }) => return Ok(Some(Exit::Lost(reason))),
            Msg::Server(msg) => {
                if let Some(changed) = self.cache.apply(&msg) {
                    self.dirty = true;
                    if self.view.focused_session() == Some(changed.as_str()) {
                        self.text_dirty = true;
                    }
                }
                if let Some(ev) = parse_event(&msg) {
                    if let Some(row) = self.view.sessions.iter_mut().find(|r| r.id == ev.session) {
                        row.age = short_age(now_ms(), ev.state.since_ms);
                        row.state = ev.state;
                        self.dirty = true;
                    }
                }
            }
        }
        Ok(None)
    }

    fn on_sessions(&mut self, list: &[SessionInfo]) {
        if self.view.set_cards_on(cards_wanted(list)) {
            self.dirty = true;
        }
        let leaders = tmgr_link::store::Paths::from_env()
            .map(|p| super::ops::leader_markers(&p))
            .unwrap_or_default();
        if leaders != self.view.leaders {
            self.view.leaders = leaders;
            self.dirty = true;
        }
        let teams = list
            .iter()
            .filter_map(|s| {
                let t = s.team.as_ref().filter(|t| t.validate().is_ok())?;
                Some((s.id.clone(), t.clone()))
            })
            .collect();
        self.dirty |= self.view.set_teams(self.area(), teams);
        let new = merge_pending(
            rows(list),
            &local_rows(&self.view.sessions),
            &mut self.pending,
            Instant::now(),
        );
        let (new, meta) = self.remote.merge(&mut self.view, new);
        self.dirty |= meta;
        self.starts
            .retain(|id, _| list.iter().any(|s| &s.id == id) || self.pending.contains_key(id));
        self.unsandboxed = list
            .iter()
            .filter(|s| s.no_sandbox)
            .map(|s| s.id.clone())
            .collect();
        for s in list {
            self.starts
                .insert(s.id.clone(), (s.cwd.clone(), s.child_pid));
        }
        let statuses: HashMap<String, CheckpointStatus> = list
            .iter()
            .filter_map(|s| Some((s.id.clone(), s.checkpoints.clone()?)))
            .collect();
        if self.view.set_checkpoints(statuses) {
            self.dirty = true;
        }
        self.view.watchers = list
            .iter()
            .filter(|s| is_watcher_argv(&s.argv))
            .map(|s| s.id.clone())
            .collect();
        self.view.kinds = list
            .iter()
            .filter_map(|s| Some((s.id.clone(), session_kind(s)?)))
            .collect();
        self.session_tasks = list
            .iter()
            .map(|s| (s.id.clone(), (s.task, s.created_ms / 1000)))
            .collect();
        self.agents = list
            .iter()
            .filter_map(|s| Some((s.id.clone(), agent_src(s)?)))
            .collect();
        self.launches = list.iter().map(|s| (s.id.clone(), Launch::of(s))).collect();
        self.shell_ids = list
            .iter()
            .filter(|s| is_shell_session(&s.argv, &s.name))
            .map(|s| s.id.clone())
            .collect();
        self.exit_scanned
            .retain(|id| new.iter().any(|r| &r.id == id && r.exited()));
        self.titles_tried
            .retain(|id| new.iter().any(|r| &r.id == id));
        self.removing.retain(|id| new.iter().any(|r| &r.id == id));
        self.stopped.retain(|id| new.iter().any(|r| &r.id == id));
        if new == self.view.sessions {
            return;
        }
        for old in &self.view.sessions {
            if !new.iter().any(|r| r.id == old.id) {
                self.cache.remove(&old.id);
            }
        }
        let before = self.view.panes().to_vec();
        self.view.sessions_changed(self.area(), new);
        let fresh: Vec<(String, Loc)> = list
            .iter()
            .filter(|s| !s.cwd.is_empty() && !self.view.locs.contains_key(&s.id))
            .map(|s| (s.id.clone(), probe(Path::new(&s.cwd))))
            .collect();
        self.view.set_locs(self.area(), fresh);
        if self.view.panes() != before {
            self.watched = None;
        }
        self.dirty = true;
    }

    fn on_link(&mut self, msg: LinkMsg) {
        let state_change = matches!(msg, LinkMsg::State { .. });
        let area = self.area();
        let fx = self
            .remote
            .on_link(msg, &mut self.view, &mut self.cache, area);
        self.dirty |= fx.dirty;
        if state_change {
            self.view.set_host_scopes(self.remote.scopes());
        }
        if fx.changed.is_some() && fx.changed.as_deref() == self.view.focused_session() {
            self.text_dirty = true;
        }
        if let Some(moved) = fx.moved {
            self.on_remote_moved(moved);
        }
        if let Some(f) = fx.folders {
            self.view.apply_remote_folders(&f.link, &f.req, f.result);
            self.dirty = true;
        }
        if let Some(note) = fx.notice {
            self.notify(&note);
        }
    }

    fn on_remote_moved(&mut self, moved: Moved) {
        self.resuming.remove(&moved.old);
        self.dirty = true;
        let Some(new) = moved
            .new
            .filter(|n| self.view.sessions.iter().any(|r| r.id == *n))
        else {
            return;
        };
        if moved.fork {
            return self.show_past(&new);
        }
        let was_pane = self.view.panes().contains(&moved.old);
        self.view.replace_session(&moved.old, &new);
        self.cache.remove(&moved.old);
        if !was_pane {
            self.show_past(&new);
        }
    }

    fn send_remote_folders(&mut self) {
        for (link, req) in self.view.take_remote_folder_reqs() {
            if let Some(note) = self.remote.folders(&link, req.clone()) {
                self.view.apply_remote_folders(&link, &req, Err(note));
                self.dirty = true;
            }
        }
    }

    fn remote_resume(&mut self, id: &str, restart: bool) {
        if self.resuming.contains_key(id) {
            return;
        }
        let row = self.view.sessions.iter().find(|r| r.id == id);
        let exited = row.is_some_and(SessionRow::exited);
        if !restart {
            if let ResumeStep::Notice(text) = resume_step(row, &self.resuming) {
                return self.notify(text);
            }
        }
        let restart = restart && !exited;
        let size = self.session_size(id);
        if let Some(note) = self.remote.resume(id, restart, size).flatten() {
            return self.notify(&note);
        }
        self.resuming.insert(id.to_string(), Instant::now());
        self.notify(if restart {
            "restarting…"
        } else {
            "resuming…"
        });
    }

    fn probe_places(&mut self) {
        if self.probe_pending
            || self.last_probe.elapsed() < PROBE_RETRY
            || !self.view.sidebar_shown()
        {
            return;
        }
        let jobs: Vec<ProbeJob> = self
            .view
            .visible_sessions(self.area())
            .into_iter()
            .filter(|id| valid_session_id(id))
            .filter_map(|id| {
                let row = self.view.sessions.iter().find(|r| r.id == id)?;
                let known = self.view.locs.contains_key(&id);
                if row.exited() && known {
                    return None;
                }
                let (start, pid) = self.starts.get(&id).cloned().unwrap_or_default();
                let pid = if row.exited() { 0 } else { pid };
                Some((id, pid, start))
            })
            .collect();
        let missing = jobs
            .iter()
            .any(|(id, ..)| !self.view.locs.contains_key(id) && !self.tried.contains(id));
        let every = if missing { PROBE_RETRY } else { PROBE_EVERY };
        if jobs.is_empty() || self.last_probe.elapsed() < every {
            return;
        }
        self.last_probe = Instant::now();
        self.tried.extend(jobs.iter().map(|(id, ..)| id.clone()));
        self.probe_pending = self.probe_tx.try_send(jobs).is_ok();
    }

    fn probe_titles(&mut self) {
        if self.title_pending || self.last_title.elapsed() < PROBE_RETRY {
            return;
        }
        let mut wanted: Vec<String> = self.view.panes().to_vec();
        if self.view.sidebar_shown() {
            wanted.extend(self.view.visible_sessions(self.area()));
        }
        let mut seen = HashSet::new();
        let jobs: Vec<TitleJob> = wanted
            .into_iter()
            .filter(|id| seen.insert(id.clone()))
            .filter_map(|id| {
                let row = self.view.sessions.iter().find(|r| r.id == id)?;
                let src = self.agents.get(&id)?;
                if row.name != src.default_name {
                    return None;
                }
                if row.exited() && self.exit_scanned.contains(&id) {
                    return None;
                }
                Some(TitleJob {
                    pid: if row.exited() { 0 } else { src.pid },
                    src: src.clone(),
                    sandbox_home: self.cfg.homes.join(&id),
                    log: self.cfg.dir.join("sessions").join(&id).join("output.log"),
                    real_home: title_real_home(src, attach_export::home_dir()),
                    id,
                })
            })
            .collect();
        let fresh = jobs.iter().any(|j| !self.titles_tried.contains(&j.id));
        let every = if fresh { PROBE_RETRY } else { TITLE_EVERY };
        if jobs.is_empty() || self.last_title.elapsed() < every {
            return;
        }
        self.last_title = Instant::now();
        self.titles_tried.extend(jobs.iter().map(|j| j.id.clone()));
        let exited: Vec<String> = jobs
            .iter()
            .filter(|j| {
                self.view
                    .sessions
                    .iter()
                    .any(|r| r.id == j.id && r.exited())
            })
            .map(|j| j.id.clone())
            .collect();
        self.title_pending = self.title_tx.try_send(jobs).is_ok();
        if self.title_pending {
            self.exit_scanned.extend(exited);
        }
    }

    fn question_job(&self, row: &SessionRow, src: &AgentSrc) -> QuestionJob {
        QuestionJob {
            id: row.id.clone(),
            src: src.clone(),
            pid: src.pid,
            sandbox_home: self.cfg.homes.join(&row.id),
            log: self
                .cfg
                .dir
                .join("sessions")
                .join(&row.id)
                .join("output.log"),
            exited: row.exited(),
            settled: !matches!(row.state.kind, StateKind::Working | StateKind::Starting),
            real_home: None,
        }
    }

    fn probe_chips(&mut self) {
        if self.chip_pending || self.last_chip.elapsed() < CHIP_EVERY {
            return;
        }
        self.last_chip = Instant::now();
        let jobs: Vec<ChipJob> = self
            .view
            .sessions
            .iter()
            .filter(|r| self.agents.contains_key(&r.id))
            .map(|r| {
                let (task, created_s) = self.session_tasks.get(&r.id).copied().unwrap_or((None, 0));
                ChipJob {
                    id: r.id.clone(),
                    task,
                    branch: self.view.locs.get(&r.id).and_then(|l| l.branch.clone()),
                    created_s,
                    sandbox_home: self.cfg.homes.join(&r.id),
                }
            })
            .collect();
        if jobs.is_empty() && self.view.chips.is_empty() {
            return;
        }
        self.chip_pending = self.chip_tx.try_send(jobs).is_ok();
    }

    fn open_task(&mut self, id: &str) {
        if !valid_session_id(id) {
            return self.notify("not available for linked sessions");
        }
        let urls = self
            .view
            .chip_of(id)
            .and_then(|chip| open_urls(&self.web_base, chip));
        match urls {
            Some((desktop, web)) => {
                if self.opener.open(&desktop, &web) {
                    self.notify("opening the task…");
                } else {
                    self.notify(&format!("no browser here, open {web}"));
                }
            }
            None => self.notify("no task link for this session"),
        }
    }

    fn check_signals(&mut self) {
        let fresh = self.signals.update(&self.view, &self.signal_cfg);
        if self.signals.current() != &self.view.needs {
            self.view.needs = self.signals.current().clone();
            self.dirty = true;
        }
        if fresh.is_empty() {
            return;
        }
        let focused = self.view.focused_session().map(str::to_string);
        let window = if self.focus_seen {
            self.window_focused
        } else {
            self.last_user.elapsed() < Duration::from_secs(30)
        };
        let names: HashMap<&str, &str> = self
            .view
            .sessions
            .iter()
            .map(|r| (r.id.as_str(), r.name.as_str()))
            .collect();
        let name_of = |id: &str| {
            names
                .get(id)
                .map_or_else(|| id.to_string(), |n| (*n).to_string())
        };
        deliver(
            &fresh,
            name_of,
            |id| window && focused.as_deref() == Some(id),
            &self.signal_cfg,
            minute_of_day(),
            self.notifier.as_mut(),
        );
    }

    fn probe_peek(&mut self) {
        let Some(peek) = self.view.peek.as_ref() else {
            return;
        };
        let every = if peek.lines.is_empty() {
            Duration::from_millis(500)
        } else {
            STATUS_EVERY
        };
        if self.peek_pending || self.last_peek.elapsed() < every {
            return;
        }
        let (Some(row), Some(src)) = (
            self.view.sessions.iter().find(|r| r.id == peek.session),
            self.agents.get(&peek.session),
        ) else {
            return;
        };
        let job = PeekJob {
            job: self.question_job(row, src),
            sub: peek.sub.clone(),
            agent: peek.agent.clone(),
        };
        self.last_peek = Instant::now();
        self.peek_pending = self.peek_tx.try_send(job).is_ok();
    }

    fn probe_status(&mut self) {
        if self.status_pending || self.last_status.elapsed() < STATUS_EVERY {
            return;
        }
        let mut wanted: Vec<String> = self.view.panes().to_vec();
        if self.view.sidebar_shown() {
            wanted.extend(self.view.visible_sessions(self.area()));
        }
        let mut seen = HashSet::new();
        let jobs: Vec<QuestionJob> = wanted
            .into_iter()
            .filter(|id| seen.insert(id.clone()))
            .filter_map(|id| {
                let row = self.view.sessions.iter().find(|r| r.id == id)?;
                let src = self.agents.get(&id)?;
                (!row.exited()).then(|| self.question_job(row, src))
            })
            .collect();
        self.last_status = Instant::now();
        let stale = !self.view.status.is_empty();
        if jobs.is_empty() && !stale {
            return;
        }
        self.status_pending = self.status_tx.try_send(jobs).is_ok();
    }

    fn summary_job(&self, id: &str, suffix: u64) -> Option<(SummaryDraft, SummaryJob)> {
        let row = self.view.sessions.iter().find(|r| r.id == id)?;
        let src = self.agents.get(id)?;
        if src.format != tmgr_runner::attach::Format::Claude {
            return None;
        }
        let chip = self.view.chip_of(id);
        let target = chip.and_then(|c| {
            Some(PostTarget {
                task_id: c.task_id?,
                run_id: c.run_id?,
                workspace: c.run_ws.clone(),
                task_key: c.key.clone(),
            })
        });
        let key = format!(
            "{}-{}-{}",
            target.as_ref().map_or(0, |t| t.run_id),
            id,
            suffix
        );
        let mut job = self.question_job(row, src);
        job.settled = true;
        let draft = SummaryDraft {
            key: key.clone(),
            session: id.to_string(),
            name: row.name.clone(),
            target,
            text: None,
            editing: None,
            plain: false,
        };
        let workdir = self.cfg.dir.join("summary-cwd");
        let job = SummaryJob {
            key,
            job,
            claude: self
                .claude
                .clone()
                .filter(|_| tmgr_ipc::dirs::ensure_private_dir(&workdir).is_ok()),
            workdir,
        };
        Some((draft, job))
    }

    fn check_push(&mut self) {
        if !self.push_cfg.enabled() {
            return;
        }
        let stopped = &self.stopped;
        let shells = &self.shell_ids;
        let events = self.push.update(
            &self.view,
            &self.push_cfg,
            now_ms(),
            minute_of_day(),
            &|id| stopped.contains(id) || shells.contains(id),
        );
        for event in events {
            let name = self
                .view
                .sessions
                .iter()
                .find(|r| r.id == event.session)
                .map_or_else(|| event.session.clone(), |r| r.name.clone());
            let chip = self.view.chip_of(&event.session);
            let link = chip
                .and_then(|c| open_urls(&self.web_base, c))
                .map(|(_, web)| web);
            let key = chip
                .filter(|c| !c.key.starts_with('#'))
                .map(|c| c.key.clone());
            let payload = attach_push::payload(&event, &name, key.as_deref(), link.as_deref());
            if !claim(&self.push_dir, &event.key) {
                continue;
            }
            if self.push_tx.try_send((event.key.clone(), payload)).is_err() {
                super::attach_summary::unclaim(&self.push_dir, &event.key);
                self.notify("phone push queue full: one push was skipped");
            }
        }
    }

    fn check_exits(&mut self) {
        let mut ended = Vec::new();
        for row in &self.view.sessions {
            if !row.exited() {
                self.running_seen.insert(row.id.clone());
            } else if self.running_seen.remove(&row.id) && !self.resuming.contains_key(&row.id) {
                ended.push((row.id.clone(), row.state.since_ms));
            }
        }
        self.running_seen
            .retain(|id| self.view.sessions.iter().any(|r| &r.id == id));
        if ended.is_empty() || self.summary_mode == SummaryMode::Never || !Reads::current().claude {
            return;
        }
        for (id, since) in ended {
            let Some((draft, job)) = self.summary_job(&id, since) else {
                continue;
            };
            if draft.target.is_none() {
                continue;
            }
            let always = self.summary_mode == SummaryMode::Always;
            if self.summary_tx.try_send(job).is_err() {
                self.notify("too many summaries in flight: one was skipped, use Ctrl-] S on it");
                continue;
            }
            if always {
                self.summary_auto.insert(draft.key.clone(), draft);
            } else {
                self.view.queue_summary(draft);
            }
            self.dirty = true;
        }
    }

    fn export_command(&mut self) {
        self.dirty = true;
        if self.view.export.is_some() {
            return;
        }
        let Some(id) = self.view.focused_session().map(str::to_string) else {
            return;
        };
        let (Some(row), Some(src)) = (
            self.view.sessions.iter().find(|r| r.id == id),
            self.agents.get(&id),
        ) else {
            return self.notify("export is available for Claude sessions");
        };
        if src.format != tmgr_runner::attach::Format::Claude {
            return self.notify("export is available for Claude sessions");
        }
        if let Some(hint) = Reads::current().denial(src.format) {
            return self.notify(hint);
        }
        let Some(home) = attach_export::home_dir() else {
            return self.notify("cannot find your home folder");
        };
        let job = self.question_job(row, src);
        let name = row.name.clone();
        let Some(loaded) = attach_export::load(&job, &name, &home.to_string_lossy()) else {
            return self.notify("the session transcript is not available");
        };
        let refusal =
            super::attach_new::in_agent().then(|| "refused inside agent sessions".to_string());
        let ws = tmgr_core::config::config_dir()
            .ok()
            .and_then(|d| tmgr_core::config::Config::load(&d).ok())
            .and_then(|c| c.default_workspace)
            .filter(|w| !w.starts_with("local:"));
        let in_cwd = std::fs::canonicalize(&src.cwd)
            .ok()
            .zip(std::fs::canonicalize(&home).ok())
            .is_some_and(|(cwd, h)| h.starts_with(cwd));
        let path = if in_cwd {
            PathBuf::new()
        } else {
            attach_export::default_path(&name, &home)
        };
        let state =
            attach_export::state_for(loaded, &name, ws, refusal, &path, &home.to_string_lossy());
        self.view.open_export(state);
    }

    fn notes_command(&mut self) {
        self.dirty = true;
        if let Some(n) = self.view.notes.take() {
            if n.unsaved {
                self.save_notes(&n.session, &n.text());
            }
            return;
        }
        let Some(id) = self.view.focused_session().map(str::to_string) else {
            return;
        };
        let Some(dir) = attach_notes::dir() else {
            return self.notify("cannot find the tmgr config folder");
        };
        match attach_notes::load(&dir, &id) {
            Ok(text) => self.open_notes_for(&id, &text, false),
            Err(e) => self.notify(&e),
        }
    }

    fn open_notes_for(&mut self, id: &str, text: &str, unsaved: bool) {
        let Some(row) = self.view.sessions.iter().find(|r| r.id == id) else {
            return;
        };
        let name = row.name.clone();
        let task = self.view.chip_of(id).and_then(|chip| {
            let task_id = chip.task_id?;
            (chip.run_ws.is_some() || chip.workspace.is_some()).then(|| {
                tmgr_runner::attach::NotesTask {
                    task_id,
                    workspace: chip.run_ws.clone(),
                    key: chip.key.clone(),
                }
            })
        });
        let mut state = tmgr_runner::attach::NotesState::new(id, &name, text, task);
        if unsaved {
            state.unsaved = true;
            state.note = "cannot save the notes file".into();
        }
        self.view.open_notes(state);
    }

    fn save_notes(&mut self, session: &str, text: &str) {
        let saved = attach_notes::dir()
            .map(|d| attach_notes::save(&d, session, text))
            .is_some_and(|r| r.is_ok());
        if saved {
            self.view.notes_saved(true);
        } else if self.view.notes.is_some() {
            self.view.notes_saved(false);
        } else {
            self.open_notes_for(session, text, true);
        }
    }

    fn notes_action(&mut self, action: tmgr_runner::attach::NotesAction) {
        use tmgr_runner::attach::NotesAction;
        self.dirty = true;
        match action {
            NotesAction::Save { session, text } => self.save_notes(&session, &text),
            NotesAction::Append { task, text } => {
                let tx = self.tx.clone();
                thread::spawn(move || {
                    let _ = tx.send(Msg::NotesSent(attach_notes::post_real(&task, &text)));
                });
            }
        }
    }

    fn close_chat(&mut self) {
        self.view.chat = None;
        if let Some(sub) = self.chat_sub.take() {
            sub.stop();
        }
    }

    fn chat_command(&mut self) {
        self.dirty = true;
        if self.view.chat.is_some() {
            return self.close_chat();
        }
        if !self.chat_cap {
            self.view
                .open_chat(tmgr_runner::attach::ChatState::unsupported());
            return;
        }
        let state = tmgr_runner::attach::ChatState::new()
            .with_mention_cap(self.chat_mention_cap)
            .with_agent_session(std::env::var_os("TMGR_SESSION_ID").is_some())
            .with_pair_hint(self.device.as_ref().is_none_or(|d| d.removed()));
        self.view.open_chat(state);
        self.chat_sub = Some(ChatSub::start(&self.cfg, self.tx.clone()));
        attach_chat::load_rooms(self.cfg.clone(), self.tx.clone(), self.device.clone());
    }

    fn chat_actions(&mut self, actions: Vec<tmgr_runner::attach::ChatAction>) {
        use tmgr_runner::attach::ChatAction;
        self.dirty = true;
        for action in actions {
            match action {
                ChatAction::Load { room, before } => {
                    attach_chat::load_history(
                        self.cfg.clone(),
                        self.tx.clone(),
                        room,
                        before,
                        self.device.clone(),
                    );
                }
                ChatAction::Send {
                    room,
                    body,
                    mention,
                } => {
                    attach_chat::send(
                        self.cfg.clone(),
                        self.tx.clone(),
                        room,
                        body,
                        mention,
                        self.device.clone(),
                    );
                }
                ChatAction::Inject {
                    room,
                    mention_id,
                    confirmed_risky,
                } => {
                    attach_chat::inject(
                        self.cfg.clone(),
                        self.tx.clone(),
                        room,
                        mention_id,
                        confirmed_risky,
                    );
                }
                ChatAction::Close => self.close_chat(),
            }
        }
    }

    fn export_action(&mut self, action: tmgr_runner::attach::ExportAction) {
        use tmgr_runner::attach::ExportAction;
        self.dirty = true;
        if let Some(hint) = outbound_denial(Reads::current()) {
            return self.notify(hint);
        }
        self.notify("exporting…");
        let tx = self.tx.clone();
        match action {
            ExportAction::File { text, path } => {
                let path = PathBuf::from(path);
                thread::spawn(move || {
                    let _ = tx.send(Msg::Exported(attach_export::write_export(&text, &path)));
                });
            }
            ExportAction::Page { text, title, code } => {
                thread::spawn(move || {
                    let _ = tx.send(Msg::Exported(attach_export::post_page(
                        &code, &title, &text,
                    )));
                });
            }
        }
    }

    fn summary_command(&mut self) {
        self.dirty = true;
        if self.view.open_summary() {
            return;
        }
        let Some(id) = self.view.focused_session().map(str::to_string) else {
            return;
        };
        let Some((draft, job)) = self.summary_job(&id, now_ms()) else {
            return self.notify("summaries are available for Claude sessions");
        };
        if let Some(hint) = Reads::current().denial(job.job.src.format) {
            return self.notify(hint);
        }
        if self.summary_tx.try_send(job).is_err() {
            return self.notify("a summary is already being prepared, try again in a moment");
        }
        self.view.show_summary(draft);
    }

    fn on_reads(&mut self, reads: Reads) {
        if reads != self.reads {
            self.question_exited.clear();
            self.exit_scanned.clear();
        }
        self.reads = reads;
        let hint = reads.hint();
        if self.view.set_reads_hint(hint) {
            self.dirty = true;
        }
        let affected = self.agents.values().any(|a| !reads.allows(a.format));
        if let Some(hint) = hint.filter(|_| !self.reads_notified && affected) {
            self.reads_notified = true;
            self.notify(hint);
        }
    }

    fn on_summary(&mut self, done: Generated) {
        self.dirty = true;
        if done.denied {
            self.summary_auto.remove(&done.key);
            self.view.drop_summary(&done.key);
            return self.notify(&done.text);
        }
        if let Some(mut draft) = self.summary_auto.remove(&done.key) {
            draft.text = Some(done.text);
            draft.plain = done.plain;
            if done.tainted || done.plain {
                self.view.queue_summary(draft);
                self.notify("a summary needs your review: Ctrl-] S");
            } else {
                self.post_now(draft);
            }
            return;
        }
        let shown = self
            .view
            .summary
            .as_ref()
            .is_some_and(|d| d.key == done.key);
        if self.view.set_summary_text(&done.key, done.text, done.plain) && !shown {
            self.notify("a session summary is ready: Ctrl-] S to review");
        }
    }

    fn summary_action(&mut self, action: SummaryAction) {
        self.dirty = true;
        match action {
            SummaryAction::Post(draft) => self.post_now(*draft),
            SummaryAction::Skip(key) => {
                self.summary_auto.remove(&key);
            }
        }
    }

    fn post_now(&mut self, draft: SummaryDraft) {
        if let Some(hint) = outbound_denial(Reads::current()) {
            return self.notify(hint);
        }
        let kept = Box::new(draft.clone());
        let (Some(target), Some(text)) = (draft.target, draft.text) else {
            return;
        };
        if !claim(&self.summary_dir, &draft.key) {
            return self.notify("this summary was already posted");
        }
        self.notify("posting the summary…");
        let tx = self.tx.clone();
        let dir = self.summary_dir.clone();
        let key = draft.key;
        thread::spawn(move || {
            let result = post_real(&target, &text);
            if result.is_err() {
                unclaim(&dir, &key);
            }
            let _ = tx.send(Msg::Posted(result, kept));
        });
    }

    fn probe_git(&mut self) {
        if self.git_pending || self.last_git.elapsed() < GIT_EVERY {
            return;
        }
        self.last_git = Instant::now();
        let sandboxed = sandboxed_roots(&self.view.sessions, &self.starts, &self.unsandboxed);
        let jobs: Vec<GitJob> = self
            .view
            .panes()
            .iter()
            .filter(|id| valid_session_id(id))
            .filter_map(|id| {
                let row = self.view.sessions.iter().find(|r| &r.id == id)?;
                let (start, pid) = self.starts.get(id).cloned().unwrap_or_default();
                let start = (!start.is_empty()).then_some(start);
                let cwds: Vec<PathBuf> = cwd_candidates(process_cwd(pid), start.as_deref())
                    .into_iter()
                    .map(PathBuf::from)
                    .collect();
                let branch_only = git_branch_only(id, &cwds, &self.unsandboxed, &sandboxed);
                (!row.exited() || !cwds.is_empty()).then(|| GitJob {
                    id: id.clone(),
                    cwds,
                    branch_only,
                })
            })
            .collect();
        self.git_pending = self.git_tx.try_send(jobs).is_ok();
    }

    fn enable_checkpoints_for(&self, msg: &Msg) {
        let (id, flag) = match msg {
            Msg::Spawned {
                result: Ok(info),
                req,
                ..
            }
            | Msg::TemplateStarted {
                result: Ok(info),
                req,
                ..
            }
            | Msg::LayoutStarted {
                result: Ok(info),
                req,
                ..
            } => (info.id.clone(), req.checkpoints),
            Msg::Created {
                result: Ok(info), ..
            } => (info.id.clone(), None),
            _ => return,
        };
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            if let Some(note) = attach_checkpoints::enable(&cfg, &id, flag) {
                let _ = tx.send(Msg::CheckpointsNote(note));
            }
        });
    }

    fn probe_checkpoints(&mut self) {
        for job in self.view.cp_due(Instant::now()) {
            let cfg = self.cfg.clone();
            let tx = self.tx.clone();
            thread::spawn(move || {
                let _ = tx.send(Msg::Checkpoints(attach_checkpoints::fetch(&cfg, job)));
            });
        }
    }

    fn checkpoints_action(&mut self, action: CpAction) {
        self.dirty = true;
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Checkpoints(attach_checkpoints::act(&cfg, action)));
        });
    }

    fn git_action(&mut self, action: GitAction) {
        self.dirty = true;
        match action {
            GitAction::Close => {}
            GitAction::OpenPr => {
                let url = match self.view.focused_git().map(|g| &g.pr) {
                    Some(PrLookup::Found(pr)) if valid_pr_url(&pr.url) => pr.url.clone(),
                    _ => return self.notify("no pull request to open"),
                };
                if self.opener.open(&url, &url) {
                    self.notify("opening the pull request");
                } else {
                    self.notify("cannot open a browser here");
                }
            }
            GitAction::Diff => {
                let Some(root) = self.view.focused_git().map(|g| g.root.clone()) else {
                    return;
                };
                let pager = std::env::var("PAGER").ok();
                self.view.git_open = false;
                let argv = diff_pane_argv(&self.cfg.self_exe, &root, pager.as_deref());
                self.request_split_cmd(SplitDir::Down, Some((argv, root, "diff")));
            }
        }
    }

    fn probe_usage(&mut self) {
        if self.usage_pending || self.last_usage.elapsed() < USAGE_EVERY {
            return;
        }
        self.last_usage = Instant::now();
        let jobs: Vec<QuestionJob> = self
            .view
            .panes()
            .iter()
            .filter_map(|id| {
                let row = self.view.sessions.iter().find(|r| &r.id == id)?;
                let src = self.agents.get(id)?;
                Some(self.question_job(row, src))
            })
            .collect();
        self.usage_pending = self.usage_tx.try_send(jobs).is_ok();
    }

    fn probe_questions(&mut self) {
        if self.question_pending || self.last_question.elapsed() < QUESTIONS_EVERY {
            return;
        }
        self.last_question = Instant::now();
        self.question_exited
            .retain(|id| self.view.sessions.iter().any(|r| &r.id == id && r.exited()));
        let mut jobs = Vec::new();
        for row in &self.view.sessions {
            let Some(src) = self.agents.get(&row.id) else {
                continue;
            };
            if row.exited() && !self.question_exited.insert(row.id.clone()) {
                continue;
            }
            let mut job = self.question_job(row, src);
            job.real_home = question_real_home(src, attach_export::home_dir());
            jobs.push(job);
        }
        self.question_pending = self.question_tx.try_send(jobs).is_ok();
    }

    fn perm_answer(&mut self, answer: PermissionAnswer) {
        self.dirty = true;
        let card = answer.card.clone();
        if self.perm_tx.send(answer).is_err() {
            self.view.perm_refused(&card);
            self.notify("permission: answer worker is gone");
        }
    }

    fn questions_input(&mut self, data: &[u8]) {
        self.dirty = true;
        let edit = self.view.edit_qmenu(data);
        self.question_edit(edit);
    }

    fn question_edit(&mut self, edit: QEdit) {
        self.dirty = true;
        let now_s = now_ms() / 1000;
        match edit {
            QEdit::Editing | QEdit::Close => {}
            QEdit::Answer(id) => {
                if let Err(e) = self.answer_question(&id, now_s) {
                    self.notify(&e.to_string());
                }
            }
            QEdit::Goto(id) => self.request_goto(&id),
            QEdit::Fork(id) => self.request_fork(&id, now_s),
            QEdit::Ignore(id) => self.mark_question(&id, Status::Ignored, now_s),
            QEdit::IgnoreAll(ids) => self.ignore_all_questions(&ids, now_s),
            QEdit::Restore(id) => self.mark_question(&id, Status::Open, now_s),
        }
    }

    fn mark_question(&mut self, id: &str, status: Status, now_s: u64) {
        match self.qstore.mark(id, status, now_s) {
            Ok(()) => self.view.set_question_status(id, status),
            Err(e) => self.notify(&format!("cannot save: {e}")),
        }
    }

    fn ignore_all_questions(&mut self, ids: &[String], now_s: u64) {
        let scope = self.view.qmenu.as_ref().and_then(|m| m.scope.as_deref());
        match self.qstore.ignore_open_ids(scope, ids, now_s) {
            Ok(ignored) => {
                for id in &ignored {
                    self.view.set_question_status(id, Status::Ignored);
                }
                match ignored.len() {
                    0 => {}
                    1 => self.notify("ignored 1 question"),
                    n => self.notify(&format!("ignored {n} questions")),
                }
            }
            Err(e) => self.notify(&format!("cannot save: {e}")),
        }
    }

    fn answer_question(&mut self, id: &str, now_s: u64) -> io::Result<()> {
        let Some(entry) = self.view.question(id).cloned() else {
            return Ok(());
        };
        let session = entry.q.session.clone();
        if !self
            .view
            .sessions
            .iter()
            .any(|r| r.id == session && !r.exited())
        {
            self.notify("the session is not running, resume it first");
            return Ok(());
        }
        self.view.open(&session);
        self.paste_into(&session, &questions::paste_text(&entry.q, now_s))?;
        self.mark_question(id, Status::Answered, now_s);
        self.notify("pasted, type your answer and press Enter");
        Ok(())
    }

    fn paste_into(&mut self, session: &str, text: &str) -> io::Result<()> {
        let body = if self.bracketed(session) {
            format!("\x1b[200~{text}\x1b[201~")
        } else {
            text.replace('\n', " ")
        };
        self.send_to(session, body.as_bytes())
    }

    fn request_goto(&mut self, id: &str) {
        let Some(entry) = self.view.question(id).cloned() else {
            return;
        };
        let session = entry.q.session.clone();
        let alt = self
            .cache
            .snapshot(&session)
            .is_some_and(|s| s.modes.alt_screen);
        if alt {
            self.notify("this agent uses the full screen, showing the context");
            return self.view.show_context(&session, id);
        }
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        let question = if entry.q.item.is_empty() {
            entry.q.text.clone()
        } else {
            entry.q.item.clone()
        };
        let key = id.to_string();
        thread::spawn(move || {
            let result = goto_call(&cfg, &session, &question);
            let _ = tx.send(Msg::Goto {
                session,
                question: key,
                result,
            });
        });
    }

    fn on_goto(
        &mut self,
        session: &str,
        question: &str,
        result: std::result::Result<Option<Found>, String>,
    ) {
        self.dirty = true;
        match result {
            Ok(Some((offset, max, mark))) if self.view.sessions.iter().any(|r| r.id == session) => {
                self.view.open(session);
                self.view.scroll = Some(ScrollState { offset, max });
                self.view.goto = Some(mark);
                self.scroll_mode = true;
                self.splitter.set_scroll_mode(true);
                self.notify("Esc returns to the live screen");
            }
            other => {
                if let Err(e) = other {
                    self.notify(&e);
                } else {
                    self.notify("not in the scrollback any more, showing the context");
                }
                self.view.show_context(session, question);
            }
        }
    }

    fn request_fork(&mut self, id: &str, now_s: u64) {
        let Some(entry) = self.view.question(id).cloned() else {
            return;
        };
        let session = entry.q.session.clone();
        let Some((row, src)) = self
            .view
            .sessions
            .iter()
            .find(|r| r.id == session)
            .zip(self.agents.get(&session))
        else {
            return self.notify("this session is not ready to fork yet");
        };
        if !can_fork(&src.profile) {
            return self.notify("fork works for Claude Code and Codex sessions only");
        }
        if !self.forking.insert(session.clone()) {
            return;
        }
        let job = self.question_job(row, src);
        let names: Vec<&str> = self.view.sessions.iter().map(|r| r.name.as_str()).collect();
        let name = fork_name(&names, &row.name);
        let content = layout(self.area(), &self.view)
            .panes
            .iter()
            .find(|p| p.session == session)
            .map(|p| p.content())
            .unwrap_or_default();
        let size = spawn_size(content, Place::Right);
        let prefill = questions::paste_text(&entry.q, now_s);
        self.notify("forking…");
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let (result, conversation) =
                match fork_call(&cfg, &job, &name, size, (Reads::current(), None)) {
                    Ok((run, id)) => (Ok(run), id),
                    Err(e) => (Err(e), String::new()),
                };
            let sent = tx.send(Msg::Forked {
                source: job.id,
                prefill,
                conversation,
                result,
            });
            if let Err(mpsc::SendError(Msg::Forked {
                result: Ok(run), ..
            })) = sent
            {
                run_ladder(&cfg, &run.session.id, true, KILL_ONLY);
            }
        });
    }

    fn on_forked(
        &mut self,
        source: &str,
        (prefill, conversation): (String, &str),
        result: std::result::Result<RestoredRun, String>,
    ) {
        self.forking.remove(source);
        let from_past = self.past_forks.remove(source);
        if from_past {
            self.past_busy = false;
        }
        self.dirty = true;
        let info = match result {
            Ok(run) => run.session,
            Err(e) => return self.notify(&e),
        };
        if !self.view.sessions.iter().any(|r| r.id == info.id) {
            self.view.sessions.extend(rows(std::slice::from_ref(&info)));
        }
        self.pending.insert(info.id.clone(), Instant::now());
        self.starts
            .insert(info.id.clone(), (info.cwd.clone(), info.child_pid));
        let target = match self.view.focused_session() {
            Some(focused) if from_past && !self.view.panes().iter().any(|p| p == source) => {
                focused.to_string()
            }
            _ => source.to_string(),
        };
        let split = place_session(&mut self.view, &target, Place::Right, &info.id);
        if keeps_fork_paste(from_past, &prefill) {
            self.fork_paste
                .insert(info.id.clone(), (prefill, Instant::now()));
        }
        let name = sanitize_text(&info.name).into_owned();
        if split {
            self.notify(&format!("forked into {name} (conversation {conversation})"));
        } else {
            self.notify(&format!("forked into {name}, no room for another pane"));
        }
    }

    fn trust_prompt(&self, session: &str) -> bool {
        self.cache.snapshot(session).is_some_and(|s| {
            s.lines.iter().any(|l| {
                let text: String = l.spans.iter().map(|sp| sp.t.as_str()).collect();
                let text = text.to_lowercase();
                text.contains("do you trust") || text.contains("trust this folder")
            })
        })
    }

    fn paste_forks(&mut self) {
        let gone: Vec<String> = self
            .fork_paste
            .keys()
            .filter(|id| !self.view.sessions.iter().any(|r| &r.id == *id))
            .cloned()
            .collect();
        for id in gone {
            self.fork_paste.remove(&id);
            if self.template_ids.remove(&id).is_some() {
                self.notify("the session closed before the template prompt was pasted");
            }
        }
        let ready: Vec<String> = self
            .fork_paste
            .iter()
            .filter(|(id, (_, at))| {
                at.elapsed() > FORK_PASTE_WAIT
                    || self.view.sessions.iter().any(|r| {
                        &r.id == *id
                            && paste_ready(
                                r.state.kind,
                                self.trust_prompt(id),
                                self.remote
                                    .is_remote(id)
                                    .then(|| self.remote.input_allowed(id)),
                            )
                    })
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ready {
            let Some((text, at)) = self.fork_paste.remove(&id) else {
                continue;
            };
            let waiting = self
                .view
                .sessions
                .iter()
                .any(|r| r.id == id && r.state.kind == StateKind::Waiting);
            self.dirty = true;
            if let Some(agent) = self.template_ids.remove(&id) {
                if let Some(link) = self.remote.link_of_id(&id) {
                    let link = sanitize_text(&link).into_owned();
                    match self.remote.input_allowed(&id) {
                        Some(true) if waiting && at.elapsed() <= FORK_PASTE_WAIT => {}
                        Some(false) => {
                            self.notify(&format!(
                                "started on {link}; the prompt was not sent (input is not allowed on this follower)"
                            ));
                            continue;
                        }
                        _ => {
                            self.notify(&format!("started on {link}; the prompt was not pasted"));
                            continue;
                        }
                    }
                }
                if !waiting || at.elapsed() > FORK_PASTE_WAIT {
                    self.notify("started, the template prompt was not pasted");
                    continue;
                }
                let bytes = paste_bytes(&text, self.bracketed(&id));
                if self.send_to(&id, &bytes).is_err() {
                    self.notify("started, the template prompt was not pasted");
                } else if self.prompt_send && agent {
                    self.send_enter = Some((id, Instant::now() + SEND_DELAY));
                    self.notify("template prompt sent");
                } else {
                    self.notify("template prompt pasted, press Enter to send");
                }
                continue;
            }
            if !waiting || at.elapsed() > FORK_PASTE_WAIT {
                self.notify("forked, the question was not pasted");
            } else if self.paste_into(&id, &text).is_ok() {
                self.notify("forked, type your answer and press Enter");
            } else {
                self.notify("forked, the question was not pasted");
            }
        }
    }

    fn is_shell(&self, id: &str) -> bool {
        self.view.shells.iter().any(|s| s == id) || self.shell_ids.contains(id)
    }

    fn request_split(&mut self, dir: SplitDir) {
        self.request_split_cmd(dir, None);
    }

    fn request_split_cmd(
        &mut self,
        dir: SplitDir,
        cmd: Option<(Vec<String>, String, &'static str)>,
    ) {
        let Some(target) = self.view.focused_session().map(str::to_string) else {
            return;
        };
        if self.creating.contains_key(&target) {
            return;
        }
        if !can_split(self.view.panes().len()) {
            self.notify("no room for another pane");
            return;
        }
        let (start, pid) = match self.starts.get(&target) {
            Some((cwd, pid)) => (Some(cwd.clone()), *pid),
            None => (None, 0),
        };
        let (argv, mut cwds, label) = match cmd {
            Some((argv, root, label)) => (Some(argv), vec![root], label),
            None => (
                None,
                cwd_candidates(process_cwd(pid), start.as_deref()),
                "shell",
            ),
        };
        if cwds.is_empty() {
            cwds.extend(
                std::env::current_dir()
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned()),
            );
        }
        let name = if argv.is_some() {
            unique_name(&self.view.sessions, label)
        } else {
            shell_name(
                &self.view.sessions,
                &self.creating,
                self.new_flow.planned_name(),
            )
        };
        let content = layout(self.area(), &self.view)
            .panes
            .iter()
            .find(|p| p.session == target)
            .map(|p| p.content())
            .unwrap_or_default();
        let (cols, rows) = size_hint(content, dir);
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        self.creating.insert(target.clone(), name.clone());
        self.notify(&if argv.is_some() {
            format!("opening the {label}…")
        } else {
            "starting shell…".to_string()
        });
        thread::spawn(move || {
            let result = create_shell(&cfg, &cwds, &name, argv, cols, rows);
            let sent = tx.send(Msg::Created {
                result,
                dir,
                target,
            });
            if let Err(mpsc::SendError(Msg::Created {
                result: Ok(info), ..
            })) = sent
            {
                run_ladder(&cfg, &info.id, true, KILL_ONLY);
            }
        });
    }

    fn take_typed(&mut self, target: &str) -> Vec<u8> {
        match self.typed.take() {
            Some((t, buf)) if t == target => buf,
            other => {
                self.typed = other;
                Vec::new()
            }
        }
    }

    fn hold_typed(&mut self, target: &str, data: &[u8]) {
        let entry = self
            .typed
            .get_or_insert_with(|| (target.to_string(), Vec::new()));
        if entry.0 != target {
            *entry = (target.to_string(), Vec::new());
        }
        push_typed(&mut entry.1, data);
        self.notify("starting shell...");
    }

    fn on_created(
        &mut self,
        result: std::result::Result<SessionInfo, String>,
        dir: SplitDir,
        target: &str,
    ) {
        self.creating.remove(target);
        self.dirty = true;
        let typed = self.take_typed(target);
        let lost = |typed: &[u8], default: &str| {
            if typed.is_empty() {
                default.to_string()
            } else {
                SHELL_CLOSED.to_string()
            }
        };
        let info = match result {
            Ok(info) => info,
            Err(e) => return self.notify(&lost(&typed, &e)),
        };
        if !self.view.panes().iter().any(|p| p == target) && self.view.in_tab(target) {
            self.view.open(target);
        }
        if !self.view.panes().iter().any(|p| p == target) {
            self.discard_session(&info.id);
            return self.notify(&lost(&typed, "pane closed before the shell started"));
        }
        if !self.view.sessions.iter().any(|r| r.id == info.id) {
            self.view.sessions.extend(rows(std::slice::from_ref(&info)));
        }
        self.pending.insert(info.id.clone(), Instant::now());
        self.starts
            .insert(info.id.clone(), (info.cwd.clone(), info.child_pid));
        let focus_new = focus_new_pane(self.view.focused_session(), target);
        if !self.view.split_at(target, dir, &info.id, focus_new) {
            self.pending.remove(&info.id);
            self.view.sessions.retain(|r| r.id != info.id);
            self.discard_session(&info.id);
            return self.notify(&lost(&typed, "no room for another pane"));
        }
        if !typed.is_empty() {
            let _ = self.writer.input(&info.id, &typed);
        }
        self.view.shells.push(info.id.clone());
        self.shell_ids.insert(info.id);
    }

    fn open_new_session(&mut self) {
        self.dirty = true;
        if self.new_flow.busy(Instant::now()) {
            return self.notify("a session is still starting");
        }
        self.leave_overlays();
        self.view.confirm = None;
        self.view.rename = None;
        if let Some(mut saved) = self.new_flow.take_failed() {
            saved.taken_names = self.view.sessions.iter().map(|s| s.name.clone()).collect();
            self.view.reopen_new_session(saved);
            return;
        }
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "/".into());
        let (start, pid) = match self
            .view
            .focused_session()
            .and_then(|id| self.starts.get(id))
        {
            Some((cwd, pid)) => (Some(cwd.as_str()), *pid),
            None => (None, 0),
        };
        let folder = default_folder(process_cwd(pid), start, std::env::current_dir().ok(), &home);
        self.new_flow.drop_review();
        self.view.set_host_scopes(self.remote.scopes());
        open_with_memory(
            &mut self.view,
            folder,
            installed_kinds(),
            home,
            self.new_memory.as_deref(),
        );
        self.view.restore_new_host();
        let tx = self.tx.clone();
        let agent = in_agent();
        thread::spawn(move || {
            let _ = tx.send(Msg::Tasks(attach_tasks::load(agent)));
        });
        let live_cwds: Vec<String> = self.starts.values().map(|(cwd, _)| cwd.clone()).collect();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Folders(super::attach_folders::load(&live_cwds)));
        });
    }

    fn begin_spawn(&mut self, before: Option<NewSession>, req: NewRequest) {
        let Some(base) = before else { return };
        let target = self
            .view
            .focused_session()
            .map(str::to_string)
            .unwrap_or_default();
        if req.host.is_some() {
            return self.begin_remote_spawn(Some(base), req, target, None);
        }
        let content = layout(self.area(), &self.view)
            .panes
            .iter()
            .find(|p| p.session == target)
            .map(|p| p.content())
            .unwrap_or_default();
        let (cols, rows) = spawn_size(content, req.place);
        if req.task.is_some() {
            return self.begin_prepare(base, req, target, (cols, rows));
        }
        let mut run_req = req.clone();
        let planned = registers_shell(&req).then(|| {
            shell_name(
                &self.view.sessions,
                &self.creating,
                self.new_flow.planned_name(),
            )
        });
        if planned.is_some() {
            run_req.name = planned.clone();
        }
        self.notify(&format!("starting {}...", kind_label(&req.kind)));
        let id = self
            .new_flow
            .begin(dialog_for(&base, &req), planned, Instant::now());
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = start_session(&cfg, &run_req, cols, rows);
            let _ = tx.send(Msg::Spawned {
                id,
                result,
                req,
                target,
            });
        });
    }

    fn begin_remote_spawn(
        &mut self,
        base: Option<NewSession>,
        req: NewRequest,
        target: String,
        prompt: Option<String>,
    ) {
        let link = sanitize_text(req.host.as_deref().unwrap_or_default()).into_owned();
        self.notify(&format!("starting on {link}..."));
        let flow = base.map(|b| {
            self.new_flow
                .begin(dialog_for(&b, &req), None, Instant::now())
        });
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut req = req;
            let cloud = match cloud_ref(&req).map(lookup_cloud_task) {
                Some(Ok(task)) => Ok(Some(task)),
                Some(Err(e)) => Err(e),
                None => Ok(None),
            };
            let result = cloud.and_then(|cloud| {
                let mut start = prepare_remote(
                    &req,
                    cloud.as_ref(),
                    in_agent(),
                    &mut crate::os_auth::authenticate,
                )?;
                if prompt.is_some() {
                    start.prompt = prompt;
                }
                Ok(start)
            });
            req.pin = None;
            let _ = tx.send(Msg::RemotePrepared {
                flow,
                result,
                req,
                target,
            });
        });
    }

    fn remote_failed(&mut self, flow: Option<u64>, link: &str, why: &str) {
        let link = sanitize_text(link).into_owned();
        let why = sanitize_text(why).into_owned();
        if let Some(dialog) = flow.and_then(|id| self.new_flow.finish(id)) {
            self.view
                .reopen_new_session(dialog.with_error(why.clone(), None));
        }
        self.notify(&format!("could not start on {link}: {why}"));
    }

    fn on_remote_prepared(
        &mut self,
        flow: Option<u64>,
        result: std::result::Result<RemoteStart, SpawnErr>,
        req: NewRequest,
        target: String,
    ) {
        self.dirty = true;
        let link = req.host.clone().unwrap_or_default();
        let start = match result {
            Ok(s) => s,
            Err(e) => return self.remote_failed(flow, &link, &e.message),
        };
        let answer = self.remote.start_run(&link, start.params);
        let tx = self.tx.clone();
        let prompt = start.prompt;
        thread::spawn(move || {
            let result = answer
                .recv_timeout(Duration::from_secs(60))
                .unwrap_or_else(|_| {
                    Err(format!(
                        "{link} did not answer; the session may have started, check the sidebar"
                    ))
                });
            let _ = tx.send(Msg::RemoteStarted {
                flow,
                result,
                req,
                target,
                prompt,
            });
        });
    }

    fn on_remote_started(
        &mut self,
        flow: Option<u64>,
        result: std::result::Result<RunView, String>,
        req: NewRequest,
        target: String,
        prompt: Option<String>,
    ) {
        self.dirty = true;
        let link = req.host.clone().unwrap_or_default();
        let run = match result {
            Ok(run) => run,
            Err(why) => return self.remote_failed(flow, &link, &why),
        };
        let dialog = flow.and_then(|id| self.new_flow.finish(id));
        let id = view_id(&link, &run.id);
        let area = self.area();
        self.remote.sync(&mut self.view, &mut self.cache, area);
        if !self.view.sessions.iter().any(|r| r.id == id) {
            match self.remote.row(&id) {
                Some(row) => self.view.sessions.push(row),
                None => {
                    return self.notify(&format!(
                        "started on {}, check the sidebar",
                        sanitize_text(&link)
                    ))
                }
            }
        }
        let split = place_session(&mut self.view, &target, req.place, &id);
        if let Some(kind) = dialog.as_ref().and_then(|d| d.kinds.get(d.kind)) {
            self.view.remember_new_session(&req, &kind.id);
        }
        if let Some(prompt) = prompt.filter(|p| !p.trim().is_empty()) {
            self.template_ids.insert(id.clone(), true);
            self.fork_paste.insert(id, (prompt, Instant::now()));
        }
        let name = sanitize_text(&run.name).into_owned();
        let link = sanitize_text(&link).into_owned();
        if req.place != Place::Replace && !split {
            self.notify(&format!(
                "started {name} on {link}, no room for another pane"
            ));
        } else {
            self.notify(&format!("started {name} on {link}"));
        }
    }

    fn begin_prepare(
        &mut self,
        base: NewSession,
        req: NewRequest,
        target: String,
        size: (u16, u16),
    ) {
        self.notify("checking the task...");
        let id = self
            .new_flow
            .begin(dialog_for(&base, &req), None, Instant::now());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = prepare_task(&req, in_agent());
            let _ = tx.send(Msg::TaskPrepared {
                id,
                result,
                req,
                target,
                size,
            });
        });
    }

    fn on_task_prepared(
        &mut self,
        id: u64,
        result: std::result::Result<Prepared, SpawnErr>,
        req: NewRequest,
        target: String,
        size: (u16, u16),
    ) {
        self.dirty = true;
        let Some(dialog) = self.new_flow.finish(id) else {
            return;
        };
        match result {
            Ok(prepared) => {
                let lines = prepared.summary().lines().map(str::to_string).collect();
                self.new_flow.hold_review(TaskReview {
                    prepared,
                    req,
                    target,
                    size,
                });
                self.view.review_new_session(dialog, lines);
            }
            Err(e) => self
                .view
                .reopen_new_session(dialog.with_error(e.message, e.hint)),
        }
    }

    fn approve_task(&mut self) {
        if !self.view.review_fits(self.area()) {
            self.dirty = true;
            return self.notify("enlarge the terminal to read the whole run summary");
        }
        if self.new_flow.review_is_none() || self.view.new_session.is_none() {
            return;
        }
        let (Some(review), Some(mut dialog)) =
            (self.new_flow.take_review(), self.view.new_session.take())
        else {
            return;
        };
        dialog.review = None;
        self.dirty = true;
        self.notify("starting the task run...");
        let id = self
            .new_flow
            .begin(dialog_for(&dialog, &review.req), None, Instant::now());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = execute_task(&review, in_agent());
            let _ = tx.send(Msg::Spawned {
                id,
                result,
                req: review.req,
                target: review.target,
            });
        });
    }

    fn dialog_prompt_cramped(&mut self, data: &[u8]) -> bool {
        let open = self
            .view
            .new_session
            .as_ref()
            .is_some_and(|n| n.priv_prompt_open());
        let esc = !data.is_empty() && data.iter().all(|&b| b == 0x1b);
        if !open || esc || self.view.priv_prompt_fits(self.area()) {
            return false;
        }
        self.dirty = true;
        self.notify("enlarge the terminal to read the whole warning");
        true
    }

    fn save_pins(&mut self, pins: &[String]) {
        if let Some(path) = super::attach_folders::pins_path() {
            let _ = super::attach_folders::save_pins(&path, pins);
        }
        self.dirty = true;
    }

    fn feed_folder_marks(&mut self) {
        let paths = self.view.take_folder_mark_requests();
        if !paths.is_empty() {
            let _ = self.marks_tx.send(paths);
        }
    }

    fn sync_review(&mut self) {
        let shown = self
            .view
            .new_session
            .as_ref()
            .is_some_and(|n| n.review.is_some());
        self.new_flow.keep_review_if(shown);
    }

    fn modal_input(&mut self, route: Route, action: Action) {
        match (route, action) {
            (Route::Dialog, Action::Forward(data)) => {
                if self.dialog_prompt_cramped(&data) {
                    return;
                }
                let before = self.view.new_session.clone();
                match self.view.edit_new_session(&data) {
                    NewEdit::Submit(req) => self.begin_spawn(before, req),
                    NewEdit::Approve => self.approve_task(),
                    NewEdit::Pins(pins) => self.save_pins(&pins),
                    NewEdit::ResumePast => {
                        let kind = before.as_ref().and_then(dialog_agent);
                        self.open_past(kind);
                    }
                    _ => {}
                }
                self.sync_review();
                self.feed_folder_marks();
            }
            (Route::PastPrompt, Action::Forward(data)) => self.past_prompt_input(&data),
            (Route::Dialog, Action::Drop(data) | Action::Paste { data, .. }) => {
                self.view.insert_new_session_text(&data);
                self.feed_folder_marks();
            }
            (Route::Git, Action::Forward(data)) => {
                if let Some(action) = self.view.edit_git(&data) {
                    self.git_action(action);
                }
                self.dirty = true;
            }
            (Route::Checkpoints, Action::Forward(data)) => {
                self.dirty = true;
                if let Some(action) = self.view.edit_cp(&data) {
                    self.checkpoints_action(action);
                }
            }
            (Route::Export, Action::Forward(data)) => {
                if let Some(action) = self.view.edit_export(&data) {
                    self.export_action(action);
                }
                self.dirty = true;
            }
            (Route::Notes, Action::Forward(data)) => {
                if let Some(action) = self.view.edit_notes(&data) {
                    self.notes_action(action);
                }
                self.dirty = true;
            }
            (Route::Notes, Action::Paste { data, .. } | Action::Drop(data)) => {
                if let Some(action) = self.view.insert_notes_text(&data) {
                    self.notes_action(action);
                }
                self.dirty = true;
            }
            (Route::Chat, Action::Forward(data)) => {
                let actions = self.view.edit_chat_at(&data, now_ms());
                self.chat_actions(actions);
            }
            (Route::Chat, Action::Paste { data, .. } | Action::Drop(data)) => {
                self.view.insert_chat_text(&data);
                self.dirty = true;
            }
            (Route::Summary, Action::Forward(data) | Action::Paste { data, .. }) => {
                if let Some(action) = self.view.edit_summary(&data) {
                    self.summary_action(action);
                }
                self.dirty = true;
            }
            (Route::Questions, Action::Forward(data)) => self.questions_input(&data),
            (Route::Perm, Action::Forward(data)) => {
                let area = self.area();
                if let Some(answer) = self.view.edit_perm(area, &data) {
                    self.perm_answer(answer);
                }
                self.dirty = true;
            }
            (Route::Peek, Action::Forward(data)) => {
                self.view.edit_peek(&data);
                self.dirty = true;
            }
            (Route::Sidebar, Action::Forward(data)) => {
                let area = self.area();
                let edit = self.view.edit_sidebar(area, &data);
                if edit == SidebarEdit::New {
                    self.open_new_session();
                }
            }
            _ => {}
        }
    }

    fn on_spawned(
        &mut self,
        id: u64,
        result: std::result::Result<SessionInfo, SpawnErr>,
        req: &NewRequest,
        target: &str,
    ) {
        self.dirty = true;
        let dialog = self.new_flow.finish(id);
        save_dialog_memory(
            self.new_memory.as_deref(),
            dialog.as_ref(),
            result.is_ok(),
            req,
        );
        let info = match result {
            Ok(info) => info,
            Err(e) => {
                let label = kind_label(&req.kind);
                match dialog {
                    Some(d) => {
                        self.new_flow.fail(d, e);
                        self.notify(&format!("could not start {label}: Ctrl-] c shows why"));
                    }
                    None => {
                        let why = sanitize_text(&e.message).into_owned();
                        self.notify(&format!("could not start {label}: {why}"));
                    }
                }
                return;
            }
        };
        if !self.view.sessions.iter().any(|r| r.id == info.id) {
            self.view.sessions.extend(rows(std::slice::from_ref(&info)));
        }
        self.pending.insert(info.id.clone(), Instant::now());
        self.starts
            .insert(info.id.clone(), (info.cwd.clone(), info.child_pid));
        let split = place_session(&mut self.view, target, req.place, &info.id);
        if registers_shell(req) {
            self.view.shells.push(info.id.clone());
            self.shell_ids.insert(info.id.clone());
        }
        if let Some(d) = dialog {
            if let Some(kind) = d.kinds.get(d.kind) {
                self.view.remember_new_session(req, &kind.id);
            }
        }
        if req.place != Place::Replace && !split {
            self.notify("no room for another pane, replaced the focused one");
        } else {
            self.notify(&format!("started {}", sanitize_text(&info.name)));
        }
    }

    fn reap_shells(&mut self) {
        let ids = reap_ids(
            &self.view.sessions,
            |id| self.is_shell(id),
            &self.removing,
            &self.stopped,
        );
        for id in ids {
            self.view.close_pane(&id);
            self.removing.insert(id.clone());
            self.remove_session(&id);
            self.dirty = true;
        }
    }

    fn request_resume(&mut self, id: &str) {
        if self.remote.is_remote(id) {
            return self.remote_resume(id, false);
        }
        if !valid_session_id(id) {
            return self.notify("not available for linked sessions");
        }
        let row = self.view.sessions.iter().find(|r| r.id == id);
        match resume_step(row, &self.resuming) {
            ResumeStep::Ignore => {}
            ResumeStep::Notice(text) => self.notify(text),
            ResumeStep::Start => {
                if self.launches.get(id).is_some_and(Launch::flagged) {
                    return self.request_restart(id);
                }
                let (cols, rows) = self.session_size(id);
                let old = id.to_string();
                self.resuming.insert(old.clone(), Instant::now());
                self.notify("resuming…");
                let cfg = self.cfg.clone();
                let tx = self.tx.clone();
                thread::spawn(move || {
                    let result = resume_call(&cfg, &old, cols, rows);
                    let _ = tx.send(Msg::Resumed { old, result });
                });
            }
        }
    }

    fn session_size(&self, id: &str) -> (u16, u16) {
        layout(self.area(), &self.view)
            .panes
            .iter()
            .find(|p| p.session == id)
            .map(|p| (p.inner.width, p.inner.height))
            .or_else(|| self.sent_sizes.get(id).copied())
            .map(|(w, h)| (w.max(1), h.max(1)))
            .unwrap_or((80, 24))
    }

    fn request_restart(&mut self, id: &str) {
        if self.remote.is_remote(id) {
            return self.remote_resume(id, true);
        }
        if !valid_session_id(id) {
            return self.notify("not available for linked sessions");
        }
        let launch = self.launches.get(id);
        let flagged = launch.is_some_and(Launch::flagged);
        let row = self.view.sessions.iter().find(|r| r.id == id).cloned();
        match restart_step(row.as_ref(), self.resuming.contains_key(id), flagged) {
            RestartStep::Ignore => {}
            RestartStep::Resume => self.request_resume(id),
            RestartStep::Confirm => {
                if let Some(r) = row {
                    self.view.confirm = Some(Confirm {
                        session: id.to_string(),
                        name: r.name,
                        remove: false,
                        restart: true,
                    });
                }
            }
            RestartStep::StopThenResume => self.restart_session(id),
            RestartStep::Flagged if row.is_some_and(|r| r.exited()) => {
                if self.past_in_flight() {
                    return self.notify("a session is still starting");
                }
                self.prepare_past(menu::Pick {
                    id: id.to_string(),
                    fork: false,
                    tmgr: true,
                    bypass: launch.is_some_and(Launch::bypass),
                    no_sandbox: launch.is_some_and(Launch::no_sandbox),
                });
            }
            RestartStep::Flagged => {
                self.notify("restart of a bypass/no-sandbox session: stop it, then press Resume")
            }
        }
    }

    fn restart_session(&mut self, id: &str) {
        if !valid_session_id(id) || self.resuming.contains_key(id) {
            return;
        }
        let (cols, rows) = self.session_size(id);
        let old = id.to_string();
        self.resuming.insert(old.clone(), Instant::now());
        self.stopped.insert(old.clone());
        self.notify("restarting…");
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = restart_call(&cfg, &old, cols, rows);
            let _ = tx.send(Msg::Resumed { old, result });
        });
    }

    fn fork_session(&mut self, id: &str) {
        if self.remote.is_remote(id) {
            if let Some(note) = self.remote.fork(id).flatten() {
                self.notify(&note);
            } else {
                self.notify("forking…");
            }
            return;
        }
        if !valid_session_id(id) {
            return self.notify("not available for linked sessions");
        }
        let Some(launch) = self.launches.get(id) else {
            return self.notify("this session is not ready to fork yet");
        };
        match fork_step(launch) {
            ForkStep::Native => self.fork_past(id.to_string()),
            ForkStep::Unsupported => self.notify("this session cannot be forked"),
            ForkStep::Fresh(req) => self.fork_fresh(*req),
        }
    }

    fn fork_fresh(&mut self, req: NewRequest) {
        if self.past_in_flight() || self.new_flow.busy(Instant::now()) {
            return self.notify("a session is still starting");
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| "/".into());
        self.view
            .open_new_session(req.folder.clone(), installed_kinds(), home);
        let Some(base) = self.view.new_session.take() else {
            return;
        };
        self.dirty = true;
        if req.bypass || req.no_sandbox {
            let mut ns = dialog_for(&base, &req);
            ns.bypass = req.bypass;
            ns.no_sandbox = req.no_sandbox;
            self.view.reopen_new_session(ns);
            return self.notify("conversation can't be forked: confirm to start fresh");
        }
        self.begin_spawn(Some(base), req);
        self.notify("conversation can't be forked, started fresh");
    }

    fn on_resumed(&mut self, old: &str, result: std::result::Result<RestoredRun, String>) {
        self.resuming.remove(old);
        let from_past = self.past_resumes.remove(old);
        if from_past {
            self.past_busy = false;
        }
        self.dirty = true;
        let run = match result {
            Ok(run) => run,
            Err(e) => {
                if self
                    .view
                    .sessions
                    .iter()
                    .any(|r| r.id == old && !r.exited())
                {
                    self.stopped.remove(old);
                }
                return self.notify(&e);
            }
        };
        let info = run.session;
        let new = info.id.clone();
        if !self.view.sessions.iter().any(|r| r.id == new) {
            let at = self.view.sessions.iter().position(|r| r.id == old);
            let row = rows(std::slice::from_ref(&info)).remove(0);
            match at {
                Some(i) => self.view.sessions.insert(i, row),
                None => self.view.sessions.push(row),
            }
        }
        self.launches.insert(new.clone(), Launch::of(&info));
        self.pending.insert(new.clone(), Instant::now());
        self.starts.remove(old);
        self.starts
            .insert(new.clone(), (info.cwd.clone(), info.child_pid));
        let was_pane = self.view.panes().iter().any(|p| p == old);
        self.view.replace_session(old, &new);
        if from_past && !was_pane {
            self.show_past(&new);
        }
        self.cache.remove(old);
        if let Some(size) = self.sent_sizes.remove(old) {
            self.sent_sizes.insert(new.clone(), size);
        }
        self.stopped.remove(old);
        self.watched = None;
        self.notify(&resumed_notice(&info.name, run.via.as_deref()));
    }

    fn past_size(&self, place: Place) -> (u16, u16) {
        let target = self
            .view
            .focused_session()
            .map(str::to_string)
            .unwrap_or_default();
        let content = layout(self.area(), &self.view)
            .panes
            .iter()
            .find(|p| p.session == target)
            .map(|p| p.content())
            .unwrap_or_default();
        spawn_size(content, place)
    }

    fn past_in_flight(&self) -> bool {
        self.past_busy || self.past_hold.is_some()
    }

    fn open_past(&mut self, kind: Option<&str>) {
        self.dirty = true;
        if in_agent() {
            return self.notify("not available inside an agent session");
        }
        if self.past_in_flight() {
            return self.notify("a session is still starting");
        }
        self.leave_overlays();
        self.view.confirm = None;
        self.view.rename = None;
        self.past = Some(menu::open_in_attach(kind));
    }

    fn past_input(&mut self, action: Action) {
        self.dirty = true;
        let Some(state) = self.past.as_mut() else {
            return;
        };
        let fed = match action {
            Action::Forward(data) => menu::feed_keys(state, &data),
            Action::Paste { data, .. } | Action::Drop(data) => {
                menu::feed_paste(state, &data);
                menu::Fed::Stay
            }
            _ => return,
        };
        match fed {
            menu::Fed::Stay => {}
            menu::Fed::Close => self.past = None,
            menu::Fed::Pick(pick) => {
                self.past = None;
                self.start_past(pick);
            }
        }
    }

    fn start_past(&mut self, pick: Option<menu::Pick>) {
        self.dirty = true;
        let Some(pick) = pick else {
            return self.open_new_session();
        };
        if self.past_in_flight() {
            return self.notify("a session is still starting");
        }
        match attach_past::shape(&pick) {
            Shape::Resume => self.resume_past(&pick.id),
            Shape::Fork => self.fork_past(pick.id),
            Shape::External | Shape::ResumeFlagged => self.prepare_past(pick),
        }
    }

    fn resume_past(&mut self, id: &str) {
        if let Err(e) = tmgr_link::privileged::guard() {
            return self.notify(&attach_past::spawn_notice(&attach_new::task_err(e)));
        }
        if !valid_session_id(id) {
            return self.notify("not available for linked sessions");
        }
        let row = self.view.sessions.iter().find(|r| r.id == id);
        match (resume_step(row, &self.resuming), row.is_some()) {
            (ResumeStep::Start, _) => {
                self.past_busy = true;
                self.past_resumes.insert(id.to_string());
                self.request_resume(id);
            }
            (ResumeStep::Notice(text), _) => self.notify(text),
            (ResumeStep::Ignore, true) => self.notify("a session is still starting"),
            (ResumeStep::Ignore, false) => self.notify("that session is no longer in the list"),
        }
    }

    fn fork_past(&mut self, id: String) {
        if !self.forking.insert(id.clone()) {
            return self.notify("a session is still starting");
        }
        let size = self.past_size(Place::Right);
        self.past_busy = true;
        self.past_forks.insert(id.clone());
        self.notify("forking…");
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let (result, conversation) = match attach_past::run_fork(&cfg, &id, size) {
                Ok((run, conversation)) => (Ok(run), conversation),
                Err(e) => (Err(attach_past::spawn_notice(&e)), String::new()),
            };
            let sent = tx.send(Msg::Forked {
                source: id,
                prefill: String::new(),
                conversation,
                result,
            });
            if let Err(mpsc::SendError(Msg::Forked {
                result: Ok(run), ..
            })) = sent
            {
                run_ladder(&cfg, &run.session.id, true, KILL_ONLY);
            }
        });
    }

    fn prepare_past(&mut self, pick: menu::Pick) {
        let size = self.past_size(self.view.new_place.unwrap_or_default());
        self.past_busy = true;
        self.notify("checking the session…");
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = attach_past::prepare(&cfg, &pick);
            let _ = tx.send(Msg::PastPrepared { result, size });
        });
    }

    fn on_past_prepared(
        &mut self,
        result: std::result::Result<attach_past::Ready, SpawnErr>,
        size: (u16, u16),
    ) {
        self.past_busy = false;
        self.dirty = true;
        match result {
            Err(e) => self.notify(&attach_past::spawn_notice(&e)),
            Ok(ready) => {
                self.leave_overlays();
                self.view.confirm = None;
                self.view.rename = None;
                self.past_hold = Some(PastHold { go: ready.go, size });
                self.view
                    .open_past_prompt(TypedPrompt::new(ready.lines, ready.ask));
            }
        }
    }

    fn past_prompt_input(&mut self, data: &[u8]) {
        self.dirty = true;
        let esc = !data.is_empty() && data.iter().all(|&b| b == 0x1b);
        if !esc && !self.view.past_prompt_fits(self.area()) {
            return self.notify("enlarge the terminal to read the whole warning");
        }
        match self.view.edit_past_prompt(data) {
            PastEdit::Editing => {}
            PastEdit::Cancel => {
                self.past_hold = None;
                self.notify("cancelled, nothing was started");
            }
            PastEdit::Mismatch => {
                self.past_hold = None;
                self.notify("confirmation did not match, nothing was started");
            }
            PastEdit::Confirmed => self.execute_past(),
        }
    }

    fn cancel_past_prompt(&mut self) {
        if self.view.past_prompt.take().is_some() {
            self.past_hold = None;
            self.notify("cancelled, nothing was started");
        }
    }

    fn execute_past(&mut self) {
        let Some(PastHold { go, size }) = self.past_hold.take() else {
            return;
        };
        self.past_busy = true;
        self.notify("starting…");
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        match go {
            Go::External { query, plan, mode } => {
                thread::spawn(move || {
                    let fork = plan.fork;
                    let result = attach_past::run_external(&cfg, &query, &plan, mode, size)
                        .map_err(|e| attach_past::spawn_notice(&e));
                    let sent = tx.send(Msg::PastStarted { result, fork });
                    if let Err(mpsc::SendError(Msg::PastStarted {
                        result: Ok(info), ..
                    })) = sent
                    {
                        run_ladder(&cfg, &info.id, true, KILL_ONLY);
                    }
                });
            }
            Go::Tmgr {
                session,
                known,
                mode,
                no_sandbox,
            } => {
                let old = session.id.clone();
                self.past_resumes.insert(old.clone());
                self.resuming.insert(old.clone(), Instant::now());
                thread::spawn(move || {
                    let result = attach_past::run_tmgr_resume(
                        &cfg,
                        &session,
                        known.as_deref(),
                        mode,
                        no_sandbox,
                    )
                    .map_err(|e| attach_past::spawn_notice(&e));
                    let sent = tx.send(Msg::Resumed { old, result });
                    if let Err(mpsc::SendError(Msg::Resumed {
                        result: Ok(run), ..
                    })) = sent
                    {
                        run_ladder(&cfg, &run.session.id, true, KILL_ONLY);
                    }
                });
            }
        }
    }

    fn show_past(&mut self, id: &str) {
        if self.view.in_tab(id) {
            return self.view.open(id);
        }
        let place = self.view.new_place.unwrap_or_default();
        let target = self
            .view
            .focused_session()
            .map(str::to_string)
            .unwrap_or_default();
        place_session(&mut self.view, &target, place, id);
    }

    fn on_past_started(&mut self, result: std::result::Result<SessionInfo, String>, fork: bool) {
        self.past_busy = false;
        self.dirty = true;
        let info = match result {
            Ok(info) => info,
            Err(e) => return self.notify(&e),
        };
        if !self.view.sessions.iter().any(|r| r.id == info.id) {
            self.view.sessions.extend(rows(std::slice::from_ref(&info)));
        }
        self.pending.insert(info.id.clone(), Instant::now());
        self.starts
            .insert(info.id.clone(), (info.cwd.clone(), info.child_pid));
        let place = self.view.new_place.unwrap_or_default();
        let target = self
            .view
            .focused_session()
            .map(str::to_string)
            .unwrap_or_default();
        let split = place_session(&mut self.view, &target, place, &info.id);
        let verb = if fork { "forked" } else { "resumed" };
        let name = sanitize_text(&info.name).into_owned();
        if place != Place::Replace && !split {
            self.notify(&format!("{verb} {name}, no room for another pane"));
        } else {
            self.notify(&format!("{verb} {name}"));
        }
    }

    fn begin_find(&mut self) -> Option<String> {
        let id = self.view.focused_session().map(str::to_string)?;
        self.view.confirm = None;
        self.view.rename = None;
        let saved = self.view.scroll;
        self.leave_overlays();
        match saved {
            Some(s) => self.view.scroll = Some(s),
            None => self.view.apply(Cmd::ScrollMode),
        }
        self.sync_scroll_max();
        self.view.scroll.is_some().then_some(id)
    }

    fn begin_search(&mut self) {
        self.dirty = true;
        if self.begin_find().is_none() {
            return;
        }
        self.view.copy = None;
        self.view.open_search();
        self.sync_scroll_mode();
        self.request_text();
    }

    fn sync_scroll_mode(&mut self) {
        let typing = self.view.search.as_ref().is_some_and(|s| s.input);
        self.scroll_mode = self.view.scroll.is_some() && !typing;
        self.splitter.set_scroll_mode(self.scroll_mode);
    }

    fn begin_copy(&mut self) {
        self.dirty = true;
        if self.begin_find().is_none() {
            return;
        }
        if let Some(s) = self.view.search.as_mut() {
            s.input = false;
        }
        let rows = self.page() + 1;
        self.view.enter_copy(false, rows);
        self.sync_scroll_mode();
        self.request_text();
    }

    fn after_find(&mut self) {
        self.dirty = true;
        self.sync_scroll_mode();
        self.copy_out();
        if (self.view.search.is_some() || self.view.copy.is_some()) && self.view.stext.is_none() {
            self.request_text();
        }
        if let Some(n) = self.view.notice.take() {
            self.notify(&n);
        }
    }

    fn copy_out(&mut self) {
        let Some(text) = self.view.take_copied() else {
            return;
        };
        let clean = tmgr_core::config::config_dir()
            .ok()
            .and_then(|d| tmgr_core::config::Config::load(&d).ok())
            .is_none_or(|c| c.attach_copy_clean());
        let context = self.view.take_copied_context();
        let text = if clean {
            clean_selection(&text, &context)
        } else {
            text
        };
        let msg = self.clipboard.copy(&text);
        self.notify(&msg);
    }

    fn request_text(&mut self) {
        let Some(session) = self.view.focused_session().map(str::to_string) else {
            return;
        };
        if self.text_pending.as_deref() == Some(session.as_str()) {
            return;
        }
        if self.remote.is_remote(&session) {
            self.text_pending = Some(session.clone());
            self.text_dirty = false;
            let result = self
                .cache
                .snapshot(&session)
                .map(|s| scroll_text(&session, s, self.view.stext.as_ref()))
                .ok_or_else(|| "the screen is not loaded yet".to_string());
            let _ = self.tx.send(Msg::ScrollText { session, result });
            return;
        }
        if !valid_session_id(&session) {
            return;
        }
        self.text_pending = Some(session.clone());
        self.text_dirty = false;
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = text_call(&cfg, &session);
            let _ = tx.send(Msg::ScrollText { session, result });
        });
    }

    fn page(&self) -> usize {
        let area = Rect::new(0, 0, self.size.0, self.size.1);
        let lay = layout(area, &self.view);
        let focused = self.view.focused_session();
        lay.panes
            .iter()
            .find(|p| Some(p.session.as_str()) == focused)
            .map_or(1, |p| usize::from(p.inner.height.saturating_sub(1)).max(1))
    }

    fn sync_scroll_max(&mut self) {
        let max = self
            .view
            .focused_session()
            .and_then(|id| self.cache.snapshot(id))
            .map(|s| s.scroll_max);
        if let (Some(sc), Some(max)) = (self.view.scroll.as_mut(), max) {
            sc.max = max;
        }
    }

    fn notify(&mut self, text: &str) {
        self.view.notice = Some(text.to_string());
        self.notice_until = Some(Instant::now() + NOTICE_FOR);
    }

    fn on_stdin(&mut self, bytes: &[u8]) -> io::Result<Option<Exit>> {
        let actions = self.splitter.feed(bytes);
        self.handle(actions)
    }

    fn area(&self) -> Rect {
        Rect::new(0, 0, self.size.0, self.size.1)
    }

    fn leave_overlays(&mut self) {
        self.view.help = false;
        self.view.palette = None;
        self.view.new_session = None;
        self.past = None;
        self.view.sidebar_focus = None;
        if self.view.scroll.take().is_some() {
            self.scroll_mode = false;
            self.splitter.set_scroll_mode(false);
        }
    }

    fn send_to(&mut self, session: &str, data: &[u8]) -> io::Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        self.report_attention(false);
        match self.remote.send(session, data) {
            Sent::Local => self.writer.input(session, data),
            Sent::Handled(note) => {
                if let Some(note) = note {
                    self.notify(&note);
                }
                Ok(())
            }
        }
    }

    fn broadcast_peers(&self, primary: &str) -> Vec<String> {
        self.view
            .broadcast_peers(primary)
            .into_iter()
            .filter(|id| !self.creating.contains_key(id))
            .collect()
    }

    fn focused_is_remote(&self) -> bool {
        self.view
            .focused_session()
            .is_some_and(|id| self.remote.is_remote(id))
    }

    fn paste_clipboard_image(&mut self) {
        let Some(session) = self.view.focused_session().map(str::to_string) else {
            return;
        };
        if !self.remote.is_remote(&session) {
            return;
        }
        if self.clip_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let bracketed = self.bracketed(&session);
        let tx = self.tx.clone();
        let busy = Arc::clone(&self.clip_busy);
        thread::spawn(move || {
            if let Some(image) = clipboard_image() {
                let _ = tx.send(Msg::ClipImage {
                    session,
                    image,
                    bracketed,
                });
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    fn bracketed(&self, session: &str) -> bool {
        self.cache
            .snapshot(session)
            .is_some_and(|s| s.modes.bracketed_paste)
    }

    fn confirm_key(&mut self, data: &[u8]) {
        let Some(c) = self.view.confirm.take() else {
            return;
        };
        self.dirty = true;
        if matches!(data.first(), Some(b'y' | b'Y')) {
            if c.restart {
                return self.restart_session(&c.session);
            }
            if c.remove && self.remote.is_remote(&c.session) {
                if let Some(note) = self.remote.remove(&c.session).flatten() {
                    return self.notify(&note);
                }
                return self.notify(&format!("removing {}", c.name));
            }
            match self.remote.stop(&c.session) {
                None => self.stop_session(&c.session, c.remove),
                Some(Some(note)) => return self.notify(&note),
                Some(None) => {}
            }
            self.notify(&format!("stopping {}", c.name));
        }
    }

    fn control(&mut self, id: &str, ctl: Control) -> io::Result<()> {
        let Some(row) = self.view.sessions.iter().find(|r| r.id == id).cloned() else {
            return Ok(());
        };
        if let Some(note) = self.remote.control_gate(id, ctl) {
            self.dirty = true;
            self.notify(&note);
            return Ok(());
        }
        let exited = row.state.kind == StateKind::Exited;
        if ctl == Control::Resume && just_exited(&row, now_ms()) {
            return Ok(());
        }
        self.dirty = true;
        self.view.confirm = None;
        if ctl != Control::Interrupt {
            self.view.layout_offer = None;
            self.view.end_filter_input();
        }
        if blocked_by_resume(&self.resuming, id, ctl) {
            self.notify("resuming…");
            return Ok(());
        }
        if ctl != Control::Interrupt {
            self.leave_overlays();
            self.view.rename = None;
        }
        match ctl {
            Control::Resume if self.launches.get(id).is_some_and(Launch::flagged) => {
                self.request_restart(id)
            }
            Control::Resume => self.request_resume(id),
            Control::Restart => self.request_restart(id),
            Control::Fork => self.fork_session(id),
            Control::Interrupt => {
                let recent = self
                    .last_interrupt
                    .as_ref()
                    .is_some_and(|(s, t)| s == id && t.elapsed() < Duration::from_secs(1));
                if row.can_interrupt() && !recent {
                    self.send_to(id, row.interrupt_bytes())?;
                    self.last_interrupt = Some((id.to_string(), Instant::now()));
                }
            }
            Control::Stop if exited => self.notify("already exited"),
            Control::Stop => {
                self.view.confirm = Some(Confirm {
                    session: id.to_string(),
                    name: row.name,
                    remove: false,
                    restart: false,
                })
            }
            Control::Close if exited => {
                self.view.remove_session(id);
                self.remove_session(id);
            }
            Control::Close => {
                self.view.confirm = Some(Confirm {
                    session: id.to_string(),
                    name: row.name,
                    remove: true,
                    restart: false,
                })
            }
        }
        Ok(())
    }

    fn stop_session(&mut self, id: &str, remove: bool) {
        if !valid_session_id(id) {
            return;
        }
        self.stopped.insert(id.to_string());
        self.spawn_ladder(id, remove, ladder_for(true));
    }

    fn discard_session(&self, id: &str) {
        self.spawn_ladder(id, true, ladder_for(false));
    }

    fn spawn_ladder(&self, id: &str, remove: bool, ladder: Ladder) {
        if !valid_session_id(id) {
            return;
        }
        let cfg = self.cfg.clone();
        let id = id.to_string();
        thread::spawn(move || run_ladder(&cfg, &id, remove, ladder));
    }

    fn edit_rename_text(&mut self, data: &[u8]) {
        let text: String = String::from_utf8_lossy(data)
            .replace("\x1b[200~", "")
            .replace("\x1b[201~", "")
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        self.view.edit_rename(text.as_bytes());
    }

    fn rename_session(&mut self, id: &str, name: &str) {
        if let Some(note) = self.remote.rename(id, name) {
            if let Some(note) = note {
                self.notify(&note);
            }
            return;
        }
        let result = connect(&self.cfg).and_then(|mut c| c.rename(id, name).map_err(rerr));
        match result {
            Ok(()) => self.view.rename_done(id, name),
            Err(e) => self.notify(&e.to_string()),
        }
    }

    fn remove_session(&mut self, id: &str) {
        if let Some(note) = self.remote.remove(id) {
            if let Some(note) = note {
                self.notify(&note);
            }
            return;
        }
        if !valid_session_id(id) {
            return;
        }
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        let id = id.to_string();
        thread::spawn(move || {
            let Ok(mut c) = connect(&cfg) else {
                return;
            };
            let cwd = c
                .list()
                .ok()
                .and_then(|l| l.into_iter().find(|s| s.id == id))
                .map(|s| s.cwd);
            if c.remove(&id).is_err() {
                return;
            }
            let others: Vec<String> = c
                .list()
                .map(|l| l.into_iter().map(|s| s.cwd).collect())
                .unwrap_or_default();
            if let Some(removal) = cwd.and_then(|cwd| plan_removal(&cwd, &others)) {
                let _ = tx.send(Msg::Worktree(removal));
            }
        });
    }

    fn on_worktree(&mut self, removal: Removal) {
        self.dirty = true;
        match removal {
            Removal::Note(n) if self.worktree_offer.is_some() => self.worktree_held = Some(n),
            Removal::Note(n) => self.notify(&n),
            Removal::Ask(ask) => {
                let prompt = format!("{} y/n", ask.question);
                self.view.notice = Some(prompt.clone());
                self.notice_until = None;
                self.worktree_offer = Some((ask, prompt));
            }
        }
    }

    fn worktree_answer(&mut self, ask: Ask, yes: bool) {
        self.dirty = true;
        let held = self.worktree_held.take();
        if !yes {
            let kept = format!("worktree {} kept", ask.name);
            return self.notify(&held.map_or(kept.clone(), |h| format!("{kept}; {h}")));
        }
        self.notify(&format!("deleting worktree {}...", ask.name));
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut note = delete(&ask);
            if let Some(h) = held {
                note = format!("{note}; {h}");
            }
            let _ = tx.send(Msg::Worktree(Removal::Note(note)));
        });
    }

    fn run_palette_entry(&mut self, entry: PaletteEntry) -> io::Result<Option<Exit>> {
        self.dirty = true;
        match entry {
            PaletteEntry::Cmd(cmd) => self.handle(vec![Action::Cmd(cmd)]),
            PaletteEntry::Session(id) => {
                self.view.open(&id);
                Ok(None)
            }
            PaletteEntry::Prompt(idx) => {
                self.paste_prompt(idx)?;
                Ok(None)
            }
            PaletteEntry::NewPrompt => Ok(None),
            PaletteEntry::Layout(idx) => {
                self.switch_layout(idx);
                Ok(None)
            }
            PaletteEntry::Template(_) => Ok(None),
            PaletteEntry::RunWatch(folder, command) => {
                self.start_watch(&folder, &command);
                Ok(None)
            }
            PaletteEntry::RunTemplate(idx, values) => {
                self.start_template(idx, &values);
                Ok(None)
            }
            PaletteEntry::SaveLayout(name) => {
                match self.view.save_layout(&name) {
                    Ok(saved) => {
                        self.save_layouts();
                        self.notify(&format!("layout {saved} saved"));
                    }
                    Err(e) => self.notify(&e),
                }
                Ok(None)
            }
        }
    }

    fn save_layouts(&mut self) {
        let Some(dir) = self.layouts_dir.clone() else {
            self.notify("cannot locate the config directory");
            return;
        };
        match attach_layouts::save(&dir, &self.view.layouts, &self.layouts_seen) {
            Ok(merged) => {
                self.layouts_seen = attach_layouts::names(&merged);
                self.view.layouts = merged;
            }
            Err(_) => self.notify("cannot save layouts.json"),
        }
    }

    fn switch_layout(&mut self, idx: usize) {
        if self.view.switch_layout(idx) {
            self.watched = None;
            self.scroll_mode = false;
            self.splitter.set_scroll_mode(false);
        }
        self.dirty = true;
        if self.view.layout_offer.is_none() {
            if let Some(n) = self.view.notice.clone() {
                self.notify(&n);
            }
        }
    }

    fn start_template(&mut self, idx: usize, values: &[String]) {
        let Some(t) = self.view.templates.get(idx).cloned() else {
            return;
        };
        let launch = match attach_templates::launch(&t, values, &installed_kinds()) {
            Ok(l) => l,
            Err(e) => return self.notify(&e),
        };
        if let Some(link) = self
            .view
            .focused_session()
            .and_then(|id| self.remote.link_of_id(id))
        {
            return self.start_remote_template(&t.name, launch, link);
        }
        let base = self.template_folder();
        let folder = match attach_templates::resolve_folder(launch.folder.as_deref(), &base) {
            Ok(f) => f,
            Err(e) => return self.notify(&e),
        };
        let target = self
            .view
            .focused_session()
            .map(str::to_string)
            .unwrap_or_default();
        let content = layout(self.area(), &self.view)
            .panes
            .iter()
            .find(|p| p.session == target)
            .map(|p| p.content())
            .unwrap_or_default();
        let req = NewRequest {
            kind: launch.kind,
            folder,
            name: None,
            place: Place::Right,
            task: None,
            worktree: false,
            checkpoints: None,
            permission_cards: false,
            bypass: false,
            no_sandbox: false,
            host: None,
            pin: None,
        };
        let (cols, rows) = spawn_size(content, req.place);
        self.notify(&format!("starting {}...", sanitize_text(&t.name)));
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        let prompt = launch.prompt;
        thread::spawn(move || {
            let result = start_session(&cfg, &req, cols, rows);
            let _ = tx.send(Msg::TemplateStarted {
                result,
                req,
                target,
                prompt,
            });
        });
    }

    fn start_remote_template(
        &mut self,
        name: &str,
        launch: attach_templates::Launch,
        link: String,
    ) {
        let tmgr_runner::attach::SpawnKind::Agent { .. } = &launch.kind else {
            return self.notify(&format!(
                "{} starts a shell or command, which cannot run on {}",
                sanitize_text(name),
                sanitize_text(&link)
            ));
        };
        let folder = launch
            .folder
            .filter(|f| f.starts_with('/'))
            .or_else(|| {
                self.remote
                    .scopes()
                    .get(&link)
                    .and_then(|s| s.repos.first().cloned())
            })
            .unwrap_or_default();
        let target = self
            .view
            .focused_session()
            .map(str::to_string)
            .unwrap_or_default();
        let req = NewRequest {
            kind: launch.kind,
            folder,
            name: None,
            place: Place::Right,
            task: None,
            worktree: false,
            checkpoints: None,
            permission_cards: false,
            bypass: false,
            no_sandbox: false,
            host: Some(link),
            pin: None,
        };
        let prompt = Some(launch.prompt).filter(|p| !p.trim().is_empty());
        self.begin_remote_spawn(None, req, target, prompt);
    }

    fn begin_watch(&mut self) {
        let Some(id) = self.view.focused_session().map(str::to_string) else {
            return;
        };
        if self.view.watchers.contains(&id) {
            return self.rerun_watch(&id);
        }
        let folder = self
            .view
            .locs
            .get(&id)
            .map(|l| l.root.clone())
            .unwrap_or_else(|| self.template_folder());
        let command = watcher::detect(Path::new(&folder)).unwrap_or_default();
        self.view.open_watch_form(&folder, &command);
    }

    fn start_watch(&mut self, folder: &str, command: &str) {
        if !Path::new(folder).is_dir() {
            return self.notify("the folder to watch does not exist");
        }
        if command.trim().is_empty() {
            return self.notify("no command to run");
        }
        if watcher::too_broad(Path::new(folder)) {
            return self.notify("that folder is too big to watch, open the session in a project");
        }
        let argv = vec![
            self.cfg.self_exe.display().to_string(),
            "runner".into(),
            "watch".into(),
            "--dir".into(),
            folder.to_string(),
            "--cmd".into(),
            command.to_string(),
        ];
        self.request_split_cmd(SplitDir::Down, Some((argv, folder.to_string(), "watch")));
    }

    fn rerun_watch(&mut self, id: &str) {
        if !valid_session_id(id) {
            return;
        }
        let alive = self.view.sessions.iter().any(|r| r.id == id && !r.exited());
        let pid = self.starts.get(id).map_or(0, |s| s.1);
        let sent = alive
            && pid != 0
            && watcher::status_dir().is_some_and(|d| watcher::request_rerun(&d, pid).is_ok());
        self.notify(if sent {
            "rerunning"
        } else {
            "cannot reach the watcher"
        });
    }

    fn poll_watchers(&mut self) {
        if self.last_watch.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_watch = Instant::now();
        let Some(dir) = watcher::status_dir() else {
            return;
        };
        let mut changed = false;
        let ids: Vec<String> = self.view.watchers.iter().cloned().collect();
        for id in ids {
            let alive = self.view.sessions.iter().any(|r| r.id == id && !r.exited());
            let pid = self.starts.get(&id).map_or(0, |s| s.1);
            let status = if alive {
                watcher::read_status(&dir, pid)
            } else {
                None
            };
            match status {
                Some(s) if self.view.watch.get(&id) != Some(&s) => {
                    self.view.watch.insert(id, s);
                    changed = true;
                }
                Some(_) => {}
                None => changed |= self.view.watch.remove(&id).is_some(),
            }
        }
        let before = self.view.watch.len();
        self.view
            .watch
            .retain(|id, _| self.view.watchers.contains(id));
        if changed || before != self.view.watch.len() {
            self.dirty = true;
        }
    }

    fn template_folder(&self) -> String {
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "/".into());
        let (start, pid) = match self
            .view
            .focused_session()
            .and_then(|id| self.starts.get(id))
        {
            Some((cwd, pid)) => (Some(cwd.as_str()), *pid),
            None => (None, 0),
        };
        default_folder(process_cwd(pid), start, std::env::current_dir().ok(), &home)
    }

    fn on_template_started(
        &mut self,
        result: std::result::Result<SessionInfo, SpawnErr>,
        req: &NewRequest,
        target: &str,
        prompt: String,
    ) {
        self.dirty = true;
        let info = match result {
            Ok(info) => info,
            Err(e) => {
                let why = sanitize_text(&e.message).into_owned();
                return self.notify(&format!("could not start {}: {why}", kind_label(&req.kind)));
            }
        };
        if !self.view.sessions.iter().any(|r| r.id == info.id) {
            self.view.sessions.extend(rows(std::slice::from_ref(&info)));
        }
        self.pending.insert(info.id.clone(), Instant::now());
        self.starts
            .insert(info.id.clone(), (info.cwd.clone(), info.child_pid));
        let split = place_session(&mut self.view, target, req.place, &info.id);
        if !prompt.trim().is_empty() {
            self.template_ids.insert(
                info.id.clone(),
                matches!(req.kind, tmgr_runner::attach::SpawnKind::Agent { .. }),
            );
            self.fork_paste
                .insert(info.id.clone(), (prompt, Instant::now()));
        }
        let name = sanitize_text(&info.name).into_owned();
        if split {
            self.notify(&format!("started {name}"));
        } else {
            self.notify(&format!("started {name}, no room for another pane"));
        }
    }

    fn offer_key(&mut self, data: &[u8]) {
        self.dirty = true;
        let Some(offer) = self.view.take_layout_offer() else {
            return;
        };
        if !matches!(data, [b'y' | b'Y']) {
            self.view.layout_restore = None;
            self.notify("left the missing sessions as they are");
            return;
        }
        for id in &offer.resume {
            self.request_resume(id);
        }
        if offer.start.is_empty() {
            self.view.layout_restore = None;
            return;
        }
        let generation = self
            .view
            .layout_restore
            .as_ref()
            .map_or(0, |r| r.generation);
        let mut taken: Vec<String> = Vec::new();
        for m in offer.start {
            let kind = match m.kind.as_deref() {
                Some("shell") => Some(tmgr_runner::attach::SpawnKind::Shell),
                Some(k) => {
                    k.strip_prefix("agent:")
                        .map(|profile| tmgr_runner::attach::SpawnKind::Agent {
                            profile: profile.to_string(),
                        })
                }
                None => None,
            };
            let Some(kind) = kind else {
                self.view.layout_started(&m.id, None, generation);
                continue;
            };
            if !Path::new(&m.dir).is_absolute() || !Path::new(&m.dir).is_dir() {
                self.notify(&format!("folder of {} is gone", sanitize_text(&m.name)));
                self.view.layout_started(&m.id, None, generation);
                continue;
            }
            let req = NewRequest {
                kind,
                folder: m.dir.clone(),
                name: None,
                place: Place::Right,
                task: None,
                worktree: false,
                checkpoints: None,
                permission_cards: false,
                bypass: false,
                no_sandbox: false,
                host: None,
                pin: None,
            };
            let mut run_req = req.clone();
            if registers_shell(&req) {
                let mut creating = self.creating.clone();
                for (i, t) in taken.iter().enumerate() {
                    creating.insert(format!("\0layout{i}"), t.clone());
                }
                let reusable = m
                    .name
                    .strip_prefix("sh-")
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    && !taken.contains(&m.name)
                    && !self.view.sessions.iter().any(|r| r.name == m.name);
                let name = if reusable {
                    m.name.clone()
                } else {
                    shell_name(&self.view.sessions, &creating, None)
                };
                taken.push(name.clone());
                run_req.name = Some(name);
            }
            let cfg = self.cfg.clone();
            let tx = self.tx.clone();
            let saved = m.id.clone();
            thread::spawn(move || {
                let result = start_session(&cfg, &run_req, 80, 24);
                let _ = tx.send(Msg::LayoutStarted {
                    saved,
                    req,
                    result,
                    generation,
                });
            });
        }
        self.notify("restoring the layout...");
    }

    fn on_layout_started(
        &mut self,
        saved: &str,
        req: &NewRequest,
        result: std::result::Result<SessionInfo, SpawnErr>,
        generation: u64,
    ) {
        self.dirty = true;
        let info = match result {
            Ok(info) => info,
            Err(e) => {
                self.view.layout_started(saved, None, generation);
                let why = sanitize_text(&e.message).into_owned();
                return self.notify(&format!("could not start {}: {why}", kind_label(&req.kind)));
            }
        };
        if !self.view.sessions.iter().any(|r| r.id == info.id) {
            self.view.sessions.extend(rows(std::slice::from_ref(&info)));
        }
        self.pending.insert(info.id.clone(), Instant::now());
        self.starts
            .insert(info.id.clone(), (info.cwd.clone(), info.child_pid));
        if registers_shell(req) {
            self.view.shells.push(info.id.clone());
            self.shell_ids.insert(info.id.clone());
        }
        self.view.layout_started(saved, Some(&info.id), generation);
        self.watched = None;
        self.notify(&format!("started {}", sanitize_text(&info.name)));
    }

    fn paste_prompt(&mut self, idx: usize) -> io::Result<()> {
        let Some(text) = self.view.prompts.get(idx).map(|p| p.text.clone()) else {
            return Ok(());
        };
        let Some(row) = self.view.focused_row().filter(|r| !r.exited()) else {
            self.notify("no running session to paste into");
            return Ok(());
        };
        let id = row.id.clone();
        if self.creating.contains_key(&id) {
            self.notify("the session is starting, try again in a moment");
            return Ok(());
        }
        let bytes = paste_bytes(&text, self.bracketed(&id));
        self.send_to(&id, &bytes)?;
        if self.prompt_send {
            self.send_enter = Some((id, Instant::now() + SEND_DELAY));
            self.notify("prompt sent");
        } else {
            self.notify("prompt pasted, press Enter to send");
        }
        Ok(())
    }

    fn save_prompts(&mut self) {
        let Some(dir) = self.prompts_dir.clone() else {
            self.notify("cannot locate the config directory");
            return;
        };
        if attach_prompts::save(&dir, &self.view.prompts).is_err() {
            self.notify("cannot save prompts.toml");
        }
    }

    fn report_attention(&mut self, user_action: bool) {
        if !self.human_time {
            return;
        }
        let target = attention_session(attention_target(&self.view)).map(str::to_string);
        if let Some((session, window)) = self.attention.update(
            Instant::now(),
            target.as_deref(),
            self.window_focused,
            user_action,
        ) {
            let _ = self.writer.attention(session.as_deref(), window);
        }
    }

    fn handle(&mut self, actions: Vec<Action>) -> io::Result<Option<Exit>> {
        let forwards = actions
            .iter()
            .filter(|a| matches!(a, Action::Forward(_)))
            .count();
        let confirming = self.past.as_ref().is_some_and(menu::State::confirming);
        let actions = if self.view.refuse_priv_batch(forwards) || (confirming && forwards > 1) {
            self.dirty = true;
            actions
                .into_iter()
                .filter(|a| !matches!(a, Action::Forward(_)))
                .collect()
        } else {
            actions
        };
        self.view.perm_clock(now_ms());
        let user_action = actions.iter().any(|a| is_user_action(&self.view, a));
        if user_action {
            self.last_user = Instant::now();
        }
        for action in actions {
            if !matches!(action, Action::Mouse(_)) {
                self.dirty = true;
            }
            if let Some((ask, prompt)) = self.worktree_offer.take() {
                let shown = self.view.notice.as_deref() == Some(prompt.as_str());
                let blocked = route(&self.view, &action) != Route::Other
                    || self.past.is_some()
                    || self.view.new_session.is_some()
                    || self.view.palette.is_some()
                    || self.view.confirm.is_some()
                    || self.view.rename.is_some()
                    || self.view.qmenu.is_some()
                    || self.view.filter_input()
                    || self.view.layout_offer.is_some()
                    || self.view.help
                    || self.view.copy.is_some()
                    || self.view.search.is_some()
                    || self.view.sidebar_focus.is_some();
                if !shown {
                    if let Some(h) = self.worktree_held.take() {
                        self.notify(&h);
                    }
                } else if blocked {
                    self.worktree_offer = Some((ask, prompt));
                } else {
                    match &action {
                        Action::Forward(d) => {
                            let yes = matches!(d.as_slice(), [b'y' | b'Y']);
                            self.worktree_answer(ask, yes);
                            continue;
                        }
                        Action::Drop(_) | Action::Paste { .. } => {
                            self.worktree_answer(ask, false);
                            continue;
                        }
                        _ => self.worktree_offer = Some((ask, prompt)),
                    }
                }
            }
            if self.view.layout_offer.is_some() && self.view.confirm.is_none() {
                let answer = matches!(&action, Action::Forward(d) if offer_answer(d));
                let dismiss = match &action {
                    Action::Forward(_) | Action::Drop(_) | Action::Paste { .. } => !answer,
                    Action::Mouse(ev) => ev.is_left_press(),
                    _ => false,
                };
                if dismiss {
                    self.view.layout_offer = None;
                    self.view.layout_restore = None;
                }
            }
            match past_route(self.past.is_some(), self.view.confirm.is_some(), &action) {
                PastRoute::Overlay => {
                    self.past_input(action);
                    continue;
                }
                PastRoute::Swallow => continue,
                PastRoute::Close => self.past = None,
                PastRoute::Pass => {}
            }
            let routed = route(&self.view, &action);
            if routed != Route::Other {
                self.modal_input(routed, action);
                continue;
            }
            match action {
                Action::FocusIn => {
                    self.focus_seen = true;
                    self.window_focused = true;
                }
                Action::FocusOut => {
                    self.focus_seen = true;
                    self.window_focused = false;
                    self.view.clear_msel();
                }
                Action::Forward(data) if self.view.palette.is_some() => {
                    match self.view.edit_palette(&data) {
                        PaletteEdit::Run(entry) => {
                            if let Some(exit) = self.run_palette_entry(entry)? {
                                return Ok(Some(exit));
                            }
                        }
                        PaletteEdit::PromptsChanged => self.save_prompts(),
                        PaletteEdit::LayoutsChanged => self.save_layouts(),
                        PaletteEdit::Editing | PaletteEdit::Close => {}
                    }
                }
                Action::Drop(data) if self.view.palette.is_some() => {
                    self.view.insert_palette_text(&data);
                }
                Action::Paste { data, .. } if self.view.palette.is_some() => {
                    self.view.insert_palette_text(&data);
                }
                Action::Forward(data) if self.view.search.as_ref().is_some_and(|s| s.input) => {
                    let rows = self.page() + 1;
                    match self.view.edit_search(&data, rows) {
                        SearchEdit::Editing => {}
                        SearchEdit::Keep => self.sync_scroll_mode(),
                        SearchEdit::Cancel => {
                            self.view.clear_find();
                            self.view.scroll = None;
                        }
                    }
                    self.dirty = true;
                }
                Action::Drop(_) | Action::Paste { .. }
                    if self.view.search.as_ref().is_some_and(|s| s.input) => {}
                Action::Forward(data) if self.view.rename.is_some() => {
                    match self.view.edit_rename(&data) {
                        RenameEdit::Submit(id, name) => self.rename_session(&id, &name),
                        RenameEdit::Editing | RenameEdit::Done | RenameEdit::Cancel => {}
                    }
                }
                Action::Forward(_) if self.view.copy.is_some() => {}
                Action::Forward(data) if self.view.layout_offer.is_some() => {
                    self.offer_key(&data);
                }
                Action::Forward(data) if self.view.filter_input() => {
                    self.view.edit_filter(&data);
                    self.dirty = true;
                }
                Action::Drop(data) | Action::Paste { data, .. } if self.view.filter_input() => {
                    self.view.insert_filter_text(&data);
                }
                Action::Forward(data) => {
                    self.view.pointer = None;
                    if self.view.scroll.is_some() && !self.scroll_mode {
                        self.view.scroll = None;
                    }
                    if self.view.confirm.is_some() {
                        self.confirm_key(&data);
                        continue;
                    }
                    if std::mem::take(&mut self.view.help) {
                        continue;
                    }
                    if let Some(id) = self.view.focused_session().map(str::to_string) {
                        if self.creating.contains_key(&id) {
                            self.hold_typed(&id, &data);
                        } else {
                            self.send_to(&id, &data)?;
                            if data == b"\x16"
                                && self.view.sessions.iter().any(|r| r.id == id && r.esc)
                            {
                                self.paste_clipboard_image();
                            }
                            let typed = peer_bytes(&data);
                            for peer in self.broadcast_peers(&id) {
                                self.send_to(&peer, &typed)?;
                            }
                        }
                    }
                }
                Action::Drop(data) if self.view.rename.is_some() => {
                    self.edit_rename_text(&data);
                }
                Action::Drop(data) if !dropped_path_exists(&data) => {
                    self.handle(vec![Action::Forward(data)])?;
                }
                Action::Paste { data, start, end } if self.view.rename.is_some() => {
                    let _ = (start, end);
                    self.edit_rename_text(&data);
                }
                Action::Drop(data) => {
                    self.view.confirm = None;
                    self.leave_overlays();
                    let idx = self.view.paste_target(self.area());
                    self.view.focus_pane(idx);
                    if let Some(id) = self.view.focused_session().map(str::to_string) {
                        let mut ids = vec![id.clone()];
                        ids.extend(self.broadcast_peers(&id));
                        for id in ids {
                            let mut out = Vec::new();
                            let wrap = self.bracketed(&id);
                            if wrap {
                                out.extend_from_slice(b"\x1b[200~");
                            }
                            out.extend_from_slice(&data);
                            if wrap {
                                out.extend_from_slice(b"\x1b[201~");
                            }
                            self.send_to(&id, &out)?;
                        }
                    }
                }
                Action::Paste {
                    data,
                    start: true,
                    end: true,
                } if data == b"\x1b[200~\x1b[201~" && self.focused_is_remote() => {
                    self.paste_clipboard_image();
                }
                Action::Paste { data, start, end } => {
                    if start {
                        self.view.confirm = None;
                        self.leave_overlays();
                        let idx = self.view.paste_target(self.area());
                        self.view.focus_pane(idx);
                        self.paste_to = self.view.focused_session().map(str::to_string);
                        self.paste_peers = match &self.paste_to {
                            Some(id) => self.broadcast_peers(id),
                            None => Vec::new(),
                        };
                    }
                    let Some(id) = self.paste_to.clone() else {
                        continue;
                    };
                    let live = self.broadcast_peers(&id);
                    let dropped: Vec<String> = self
                        .paste_peers
                        .iter()
                        .filter(|p| !live.contains(p))
                        .cloned()
                        .collect();
                    for peer in dropped {
                        self.paste_peers.retain(|p| *p != peer);
                        if self.bracketed(&peer) {
                            self.send_to(&peer, b"\x1b[201~")?;
                        }
                    }
                    let mut ids = vec![id];
                    ids.extend(self.paste_peers.clone());
                    for id in ids {
                        let mut body: &[u8] = &data;
                        if !self.bracketed(&id) {
                            if start {
                                body = &body[body.len().min(6)..];
                            }
                            if end {
                                body = &body[..body.len().saturating_sub(6)];
                            }
                        }
                        self.send_to(&id, body)?;
                    }
                    if end {
                        self.paste_to = None;
                        self.paste_peers.clear();
                    }
                }
                Action::Mouse(ev) => {
                    if !self.mouse {
                        continue;
                    }
                    let area = self.area();
                    let cache = &self.cache;
                    let info = |id: &str| {
                        cache
                            .snapshot(id)
                            .map(|s| PaneInfo {
                                mouse: s.modes.mouse,
                                scroll_max: s.scroll_max,
                                alt_screen: s.modes.alt_screen,
                                app_cursor: s.modes.app_cursor,
                            })
                            .unwrap_or_default()
                    };
                    let before = self.view.new_session.clone();
                    if ev.is_left_press() && self.view.hit(area, ev.col, ev.row) != Hit::Filter {
                        self.view.end_filter_input();
                    }
                    let out = self.view.on_mouse(area, ev, &info);
                    if self.view.filter_input() {
                        self.sync_scroll_mode();
                    }
                    if out.redraw {
                        self.dirty = true;
                    }
                    if let Some((id, bytes)) = out.forward {
                        self.send_to(&id, &bytes)?;
                    }
                    if out.want_text.is_some() {
                        self.request_text();
                    }
                    if let Some((id, ctl)) = out.control {
                        self.control(&id, ctl)?;
                    }
                    if let Some(entry) = out.palette {
                        if let Some(exit) = self.run_palette_entry(entry)? {
                            return Ok(Some(exit));
                        }
                    }
                    match out.new_edit {
                        Some(NewEdit::Submit(req)) => self.begin_spawn(before, req),
                        Some(NewEdit::Pins(pins)) => self.save_pins(&pins),
                        _ => {}
                    }
                    self.sync_review();
                    self.feed_folder_marks();
                    if let Some(edit) = out.question {
                        self.question_edit(edit);
                    }
                    if let Some(answer) = out.perm {
                        self.perm_answer(answer);
                    }
                    if out.new_session {
                        self.open_new_session();
                    }
                    if let Some(id) = out.watch {
                        self.rerun_watch(&id);
                    }
                    if out.templates {
                        if let Some(exit) = self.handle(vec![Action::Cmd(Cmd::Templates)])? {
                            return Ok(Some(exit));
                        }
                    }
                    if let Some(id) = out.open_task {
                        self.open_task(&id);
                    }
                    if let Some(action) = out.git {
                        self.git_action(action);
                    }
                    if let Some(action) = out.summary {
                        self.summary_action(action);
                    }
                    if let Some(action) = out.notes {
                        self.notes_action(action);
                    }
                    if let Some(action) = out.export {
                        self.export_action(action);
                    }
                }
                Action::Cmd(Cmd::Detach) => return Ok(Some(Exit::Detached)),
                Action::Cmd(Cmd::Picker) => {
                    self.view.palette = None;
                    self.notify("switch sessions with Ctrl-] n and Ctrl-] p")
                }
                Action::Cmd(Cmd::NewSession) => {
                    self.view.pointer = None;
                    self.cancel_past_prompt();
                    if self.view.new_session.take().is_none() {
                        self.open_new_session();
                    }
                }
                Action::Cmd(Cmd::ResumePast) => {
                    self.view.pointer = None;
                    self.cancel_past_prompt();
                    if self.past.take().is_none() {
                        let kind = self.view.new_kind.as_deref().and_then(menu_agent);
                        self.open_past(kind);
                    }
                }
                Action::Cmd(cmd) => {
                    if let Some(note) = self.remote.cmd_gate(cmd, self.view.focused_session()) {
                        self.notify(&note);
                        continue;
                    }
                    self.view.pointer = None;
                    self.view.confirm = None;
                    self.view.rename = None;
                    self.view.new_session = None;
                    self.cancel_past_prompt();
                    if cmd != Cmd::Notes {
                        if let Some(n) = self.view.notes.take() {
                            if n.unsaved {
                                self.save_notes(&n.session, &n.text());
                            }
                        }
                    }
                    if cmd != Cmd::Chat {
                        self.close_chat();
                    }
                    if cmd != Cmd::Git {
                        self.view.git_open = false;
                    }
                    if cmd != Cmd::Checkpoints {
                        self.view.cp.close();
                    }
                    self.view.sidebar_focus = None;
                    self.view.layout_offer = None;
                    if cmd != Cmd::Filter {
                        self.view.end_filter_input();
                    }
                    if let Some(old) = self.view.palette.take() {
                        if matches!(
                            (cmd, &old.mode),
                            (Cmd::Palette, PaletteMode::Commands)
                                | (Cmd::Prompts, PaletteMode::Prompts)
                                | (Cmd::Layouts, PaletteMode::Layouts)
                                | (Cmd::Templates, PaletteMode::Templates)
                        ) {
                            continue;
                        }
                    }
                    if self.view.qmenu.take().is_some() && cmd == Cmd::Questions {
                        continue;
                    }
                    if self.view.search.as_ref().is_some_and(|s| s.input)
                        && !matches!(cmd, Cmd::Search | Cmd::CopyMode)
                    {
                        self.view.clear_find();
                        self.view.scroll = None;
                        self.sync_scroll_mode();
                    }
                    let focused = self.view.focused_session().map(str::to_string);
                    if let (Some(ctl), Some(id)) = (control_of(cmd), focused) {
                        if blocked_by_resume(&self.resuming, &id, ctl) {
                            self.notify("resuming…");
                            continue;
                        }
                    }
                    let removing = (cmd == Cmd::Remove)
                        .then(|| self.view.focused_row())
                        .flatten()
                        .filter(|r| r.state.kind == StateKind::Exited)
                        .map(|r| r.id.clone());
                    match cmd {
                        Cmd::SplitRight => self.request_split(SplitDir::Right),
                        Cmd::SplitDown => self.request_split(SplitDir::Down),
                        Cmd::Focus(nav) => {
                            self.view.focus_nav(self.area(), nav);
                        }
                        Cmd::Resize(nav) => self.view.resize_focused(self.area(), nav),
                        Cmd::OpenTask => {
                            if let Some(id) = self.view.focused_session().map(str::to_string) {
                                self.open_task(&id);
                            }
                        }
                        Cmd::Summary => self.summary_command(),
                        Cmd::Export => self.export_command(),
                        Cmd::Notes => self.notes_command(),
                        Cmd::Chat => self.chat_command(),
                        Cmd::Resume => {
                            if let Some(id) = self.view.focused_session().map(str::to_string) {
                                self.request_resume(&id);
                            }
                        }
                        Cmd::Restart | Cmd::Fork => {
                            if let (Some(ctl), Some(id)) = (
                                control_of(cmd),
                                self.view.focused_session().map(str::to_string),
                            ) {
                                self.control(&id, ctl)?;
                            }
                        }
                        Cmd::Reconnect => {
                            let note = self.remote.reconnect();
                            self.notify(&note);
                        }
                        Cmd::Watch => self.begin_watch(),
                        Cmd::Search => self.begin_search(),
                        Cmd::CopyMode => self.begin_copy(),
                        Cmd::Sidebar => {
                            self.view.apply(Cmd::Sidebar);
                            if self.view.is_narrow() && self.view.sidebar_shown() {
                                let area = self.area();
                                self.view.enter_sidebar(area);
                            }
                        }
                        _ => self.view.apply(cmd),
                    }
                    if let Some(id) = removing {
                        self.remove_session(&id);
                    }
                    if cmd == Cmd::Filter {
                        self.sync_scroll_mode();
                    }
                    if cmd == Cmd::ScrollMode {
                        self.scroll_mode = self.view.scroll.is_some();
                        self.splitter.set_scroll_mode(self.scroll_mode);
                    }
                    if let Some(n) = self.view.notice.as_ref() {
                        let n = n.clone();
                        self.notify(&n);
                    }
                }
                Action::Scroll(key) => {
                    self.sync_scroll_max();
                    let page = self.page();
                    if key == ScrollKey::Search {
                        self.begin_search();
                    } else {
                        self.view.scroll_key(key, page);
                    }
                    self.after_find();
                }
            }
        }
        self.report_attention(user_action);
        Ok(None)
    }

    fn tick(
        &mut self,
        terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
        last_draw: &mut Instant,
    ) -> io::Result<()> {
        if let Ok(size) = ratatui::crossterm::terminal::size() {
            if size != self.size {
                self.size = size;
                self.dirty = true;
            }
        }
        self.report_attention(false);
        if let Some(past) = self.past.as_mut() {
            if menu::refresh(past) {
                self.dirty = true;
            }
        }
        self.view.perm_clock(now_ms());
        if self.view.perm_tick() {
            self.dirty = true;
        }
        let polls = self.view.chat_poll(now_ms());
        if !polls.is_empty() {
            self.chat_actions(polls);
        }
        if self
            .send_enter
            .as_ref()
            .is_some_and(|(_, at)| Instant::now() >= *at)
        {
            if let Some((id, _)) = self.send_enter.take() {
                self.send_to(&id, b"\r")?;
            }
        }
        self.view.set_width(self.size.0);
        let stale = self.splitter.flush_stale(Instant::now());
        if !stale.is_empty() {
            if let Some(exit) = self.handle(stale)? {
                let _ = exit;
            }
        }
        if self.notice_until.is_some_and(|t| Instant::now() >= t) {
            self.notice_until = None;
            self.view.notice = None;
            self.dirty = true;
        }
        self.reap_shells();
        self.send_remote_folders();
        self.probe_places();
        self.probe_titles();
        self.probe_chips();
        self.check_signals();
        self.probe_status();
        self.probe_usage();
        self.poll_watchers();
        self.probe_git();
        self.probe_checkpoints();
        self.check_exits();
        self.check_push();
        self.probe_peek();
        self.probe_questions();
        self.paste_forks();
        self.view.forkable = self
            .agents
            .iter()
            .filter(|(_, s)| can_fork(&s.profile))
            .map(|(id, _)| id.clone())
            .collect();
        if self.view.scroll.is_none() {
            self.view.goto = None;
        }
        let now_s = now_ms() / 1000;
        if self.view.now_s / 60 != now_s / 60 && self.view.qmenu.is_some() {
            self.dirty = true;
        }
        if self.view.now_s != now_s
            && (self
                .view
                .status
                .keys()
                .any(|id| self.view.status_line(id).is_some_and(|l| l.clock.is_some()))
                || self.view.chips.values().any(|c| c.started_s.is_some()))
        {
            self.dirty = true;
        }
        self.view.now_s = now_s;
        if self.scroll_mode && self.view.scroll.is_none() {
            self.scroll_mode = false;
            self.splitter.set_scroll_mode(false);
        }
        let area = self.area();
        let cache = &self.cache;
        let info = |id: &str| {
            cache
                .snapshot(id)
                .map(|s| PaneInfo {
                    mouse: s.modes.mouse,
                    scroll_max: s.scroll_max,
                    alt_screen: s.modes.alt_screen,
                    app_cursor: s.modes.app_cursor,
                })
                .unwrap_or_default()
        };
        if self.view.msel_tick(area, &info) {
            self.dirty = true;
        }
        if self.view.scroll.is_none() {
            if self.view.search.is_some() || self.view.copy.is_some() || self.view.stext.is_some() {
                self.view.clear_find();
                self.dirty = true;
            }
        } else if (self.view.search.is_some() || self.view.copy.is_some())
            && self.text_pending.is_none()
            && self.text_dirty
            && self.text_at.elapsed() >= Duration::from_millis(500)
        {
            self.request_text();
        }
        self.sync_scroll_max();
        let want = split_local(&watch_ids(self.view.panes(), &self.view.sessions));
        if self.watched.as_ref() != Some(&want) {
            self.writer.set_sessions(&want)?;
            self.watched = Some(want);
        }
        let panes = self.view.panes().to_vec();
        self.sent_sizes.retain(|id, _| panes.contains(id));
        if self.paste_to.as_ref().is_some_and(|id| !panes.contains(id)) {
            self.paste_to = None;
            for peer in std::mem::take(&mut self.paste_peers) {
                if self.bracketed(&peer) {
                    self.send_to(&peer, b"\x1b[201~")?;
                }
            }
        }
        if self
            .last_interrupt
            .as_ref()
            .is_some_and(|(id, _)| !panes.contains(id))
        {
            self.last_interrupt = None;
        }
        let lay = layout(Rect::new(0, 0, self.size.0, self.size.1), &self.view);
        let (local, linked) = split_sizes(
            lay.panes
                .iter()
                .filter(|p| !p.content().is_empty())
                .map(|p| (p.session.clone(), p.inner.width, p.inner.height))
                .collect(),
        );
        for (session, cols, rows) in local {
            let want = (cols, rows);
            if self.sent_sizes.get(&session) != Some(&want) {
                self.writer.resize(&session, cols, rows)?;
                self.sent_sizes.insert(session, want);
            }
        }
        for note in self.remote.tick(&linked) {
            self.notify(&note);
        }
        self.sync_server_scroll()?;
        self.save_prefs();
        let drawing = self.dirty && last_draw.elapsed() >= FRAME;
        let mode_bytes = if drawing || !self.dirty {
            self.view
                .focused_session()
                .and_then(|id| self.cache.snapshot(id))
                .map(|s| Modes {
                    bracketed_paste: true,
                    ..s.modes
                })
                .map(|modes| {
                    let bytes = mode_changes(self.prev_modes, modes);
                    self.prev_modes = Some(modes);
                    bytes
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if drawing {
            queue!(terminal.backend_mut(), BeginSynchronizedUpdate)?;
            let write_res = if !mode_bytes.is_empty() {
                terminal.backend_mut().write_all(&mode_bytes)
            } else {
                Ok(())
            };
            let draw_res = write_res.and_then(|()| {
                terminal
                    .draw(|f| {
                        let screens = Screens(&self.cache);
                        render(f, &self.view, &screens);
                        if let Some(past) = &self.past {
                            menu::draw_overlay(f, past);
                            return;
                        }
                        let lay = layout(f.area(), &self.view);
                        if let Some(pos) = cursor(&self.view, &lay, &screens) {
                            f.set_cursor_position(pos);
                        }
                    })
                    .map(|_| ())
            });
            let end_res = execute!(terminal.backend_mut(), EndSynchronizedUpdate);
            draw_res?;
            end_res?;
            if let Some(past) = self.past.as_mut() {
                past.mark_drawn();
            }
            self.dirty = false;
            *last_draw = Instant::now();
        } else if !mode_bytes.is_empty() {
            let out = terminal.backend_mut();
            out.write_all(&mode_bytes)?;
            out.flush()?;
        }
        Ok(())
    }

    fn sync_server_scroll(&mut self) -> io::Result<()> {
        let desired = self
            .view
            .scroll
            .zip(self.view.focused_session())
            .map(|(s, id)| (id.to_string(), s.offset as u32));
        if desired == self.scrolled {
            return Ok(());
        }
        if let Some((old, _)) = &self.scrolled {
            if desired.as_ref().map(|d| &d.0) != Some(old) && !self.remote.scroll(old, 0) {
                self.writer.scroll(old, 0)?;
            }
        }
        if let Some((id, offset)) = &desired {
            if !self.remote.scroll(id, *offset) {
                self.writer.scroll(id, *offset)?;
            }
        }
        self.scrolled = desired;
        Ok(())
    }

    fn save_prefs(&mut self) {
        let prefs = prefs_for_runner(self.view.prefs());
        if self.last_prefs.as_ref() != Some(&prefs) {
            if let Ok(v) = serde_json::to_value(&prefs) {
                let _ = self.prefs_tx.send(v);
            }
            self.last_prefs = Some(prefs);
        }
    }
}

fn event_loop(
    app: &mut App,
    rx: &mpsc::Receiver<Msg>,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
) -> Exit {
    let mut last_draw = Instant::now() - FRAME;
    loop {
        let sig = SIGNAL.load(Ordering::SeqCst);
        if sig != 0 {
            return Exit::Signal(sig);
        }
        let mut batch = Vec::new();
        match rx.recv_timeout(TICK) {
            Ok(m) => batch.push(m),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Exit::Lost("internal error".into()),
        }
        while batch.len() < 256 {
            match rx.try_recv() {
                Ok(m) => batch.push(m),
                Err(_) => break,
            }
        }
        for msg in batch {
            match app.on_msg(msg) {
                Ok(None) => {}
                Ok(Some(exit)) => return exit,
                Err(e) => return Exit::Lost(e.to_string()),
            }
        }
        if let Err(e) = app.tick(terminal, &mut last_draw) {
            return Exit::Lost(e.to_string());
        }
    }
}

fn prober(jobs: mpsc::Receiver<Vec<ProbeJob>>, tx: SyncSender<Msg>) {
    for batch in jobs {
        let found = batch
            .into_iter()
            .filter_map(|(id, pid, start)| {
                let live = process_cwd(pid)
                    .map(|p| p.to_string_lossy().into_owned())
                    .filter(|p| !p.is_empty());
                let cwd = live.or(Some(start).filter(|s| !s.is_empty()))?;
                Some((id, probe(Path::new(&cwd))))
            })
            .collect();
        if tx.send(Msg::Locs(found)).is_err() {
            return;
        }
    }
}

const PERM_EVERY: Duration = Duration::from_millis(500);

fn cards_wanted(list: &[SessionInfo]) -> HashSet<String> {
    list.iter()
        .filter(|s| s.permission_cards)
        .map(|s| s.id.clone())
        .collect()
}

fn answerer(cfg: RunnerConfig, jobs: mpsc::Receiver<PermissionAnswer>, tx: SyncSender<Msg>) {
    let mut ctl = None;
    for answer in jobs {
        if ctl.is_none() {
            ctl = connect(&cfg).ok();
        }
        let result = match ctl.as_mut() {
            Some(c) => c.answer_permission(&answer).map_err(|e| e.to_string()),
            None => Err("the runner is not reachable".into()),
        };
        if result.is_err() {
            ctl = None;
        }
        let msg = Msg::PermAnswered {
            card: answer.card,
            result,
        };
        if tx.send(msg).is_err() {
            return;
        }
    }
}

fn poller(
    mut ctl: tmgr_runner::client::Client,
    tx: SyncSender<Msg>,
    layouts: mpsc::Receiver<Value>,
) {
    let mut next_list = Instant::now() + LIST_EVERY;
    let mut next_perm = Instant::now() + PERM_EVERY;
    let mut polling = false;
    loop {
        let wake = if polling {
            next_list.min(next_perm)
        } else {
            next_list
        };
        match layouts.recv_timeout(wake.saturating_duration_since(Instant::now())) {
            Ok(mut latest) => {
                while let Ok(newer) = layouts.recv_timeout(LAYOUT_DEBOUNCE) {
                    latest = newer;
                }
                let _ = ctl.layout_set(latest);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if Instant::now() >= next_list {
            next_list = Instant::now() + LIST_EVERY;
            let now_polling = match ctl.list() {
                Ok(list) => {
                    let on = !cards_wanted(&list).is_empty();
                    if tx.send(Msg::Sessions(list)).is_err() {
                        break;
                    }
                    on
                }
                Err(_) => false,
            };
            if polling && !now_polling && tx.send(Msg::PermCards(Vec::new())).is_err() {
                break;
            }
            polling = now_polling;
        }
        if polling && Instant::now() >= next_perm {
            next_perm = Instant::now() + PERM_EVERY;
            let cards = ctl.permissions().unwrap_or_default();
            if tx.send(Msg::PermCards(cards)).is_err() {
                break;
            }
        }
    }
}

const DA1_QUERY: &[u8] = b"\x1b[c";

fn take_span(buf: &mut Vec<u8>, start: &[u8], ends: &[&[u8]]) -> Option<Vec<u8>> {
    let from = buf.windows(start.len()).position(|w| w == start)?;
    let tail = &buf[from..];
    let len = ends
        .iter()
        .filter_map(|e| {
            tail.windows(e.len())
                .position(|w| w == *e)
                .map(|p| p + e.len())
        })
        .min()?;
    Some(buf.drain(from..from + len).collect())
}

fn query_background() -> (Option<(u8, u8, u8)>, Vec<u8>) {
    let mut out = io::stdout();
    if out.write_all(OSC11_QUERY).is_err()
        || out.write_all(DA1_QUERY).is_err()
        || out.flush().is_err()
    {
        return (None, Vec::new());
    }
    let deadline = Instant::now() + Duration::from_millis(500);
    let mut buf: Vec<u8> = Vec::new();
    while buf.len() < 512 {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let mut fds = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut fds, 1, left.as_millis() as libc::c_int) };
        if ready < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if ready <= 0 {
            break;
        }
        let mut chunk = [0u8; 128];
        let n = unsafe { libc::read(libc::STDIN_FILENO, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n <= 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n as usize]);
        if take_span(&mut buf.clone(), b"\x1b[?", &[b"c"]).is_some() {
            break;
        }
    }
    let _ = take_span(&mut buf, b"\x1b[?", &[b"c"]);
    let osc = take_span(&mut buf, b"\x1b]11;", &[b"\x07", b"\x1b\\"]);
    (osc.as_deref().and_then(parse_osc11), buf)
}

pub fn run(cfg: &RunnerConfig, initial: &str) -> Result<i32> {
    run_with(cfg, initial, true, false)
}

pub fn run_with(cfg: &RunnerConfig, initial: &str, mouse: bool, links: bool) -> Result<i32> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(Error::usage("attach needs an interactive terminal"));
    }
    let mut ctl = connect(cfg)?;
    let status = ctl.status().map_err(rerr)?;
    let list = ctl.list().map_err(rerr)?;
    let mut view = ViewState::new(rows(&list), &format!("pid {}", status.pid));
    if let Ok((cols, _)) = ratatui::crossterm::terminal::size() {
        view.set_width(cols);
    }
    let attach_cfg = tmgr_core::config::config_dir()
        .ok()
        .and_then(|d| tmgr_core::config::Config::load(&d).ok())
        .map(|c| c.attach)
        .unwrap_or_default();
    view.sidebar_default = attach_cfg.sidebar_width.unwrap_or(view.sidebar_default);
    view.worktree_default = attach_cfg.worktree.unwrap_or(true);
    view.permission_cards_default = attach_cfg.permission_cards.unwrap_or(true);
    view.priv_gate = Some(super::attach_new::privileged_ask);
    view.privileged_lock = super::attach_new::in_agent().then(|| "agent session".to_string());
    let layouts_dir = attach_layouts::dir();
    let prompts_dir = attach_prompts::dir();
    let mut notice_set = false;
    if let Some(dir) = &prompts_dir {
        let (list, warn) = attach_prompts::load(dir);
        view.prompts = list;
        view.notice = warn;
        notice_set = view.notice.is_some();
    }
    if let Some(dir) = &layouts_dir {
        let (list, warn) = attach_layouts::load(dir);
        view.layouts = list;
        if view.notice.is_none() {
            view.notice = warn;
            notice_set = view.notice.is_some();
        }
    }
    let layouts_seen = attach_layouts::names(&view.layouts);
    if let Some(dir) = attach_templates::dir() {
        let (list, warn) = attach_templates::load(&dir);
        view.templates = list;
        if view.notice.is_none() {
            view.notice = warn;
            notice_set = view.notice.is_some();
        }
    }
    if attach_cfg.worktree == Some(true) && view.notice.is_none() {
        view.notice =
            Some("worktrees on: new agent sessions get their own checkout (tmgr config set attach.worktree false)".into());
        notice_set = true;
    }
    let attached = list.iter().find(|s| s.id == initial || s.name == initial);
    if let Some(line) = attached.and_then(|s| {
        super::attach_consent::capture_off_line_for(s, &tmgr_usage::paths::Env::from_process())
    }) {
        if view.notice.is_none() {
            view.notice = Some(line);
            notice_set = true;
        }
    }
    let web_base = {
        let cfg = tmgr_core::config::config_dir()
            .ok()
            .and_then(|d| tmgr_core::config::Config::load(&d).ok())
            .unwrap_or_default();
        tmgr_core::config::web_base(
            cfg.server
                .as_deref()
                .unwrap_or(tmgr_core::config::DEFAULT_SERVER),
            cfg.web_url.as_deref(),
        )
    };
    if let Some(prefs) = ctl
        .layout_get()
        .ok()
        .and_then(|v| serde_json::from_value::<LayoutPrefs>(v).ok())
    {
        view.apply_prefs(&prefs);
    }
    view.set_initial(initial);
    let seeded = list
        .iter()
        .filter(|s| !s.cwd.is_empty())
        .map(|s| (s.id.clone(), probe(Path::new(&s.cwd))))
        .collect();
    let first = ratatui::crossterm::terminal::size().unwrap_or((view.width, 24));
    view.set_locs(Rect::new(0, 0, first.0, first.1), seeded);
    view.cp.form_default = attach_checkpoints::form_default();
    let attach_client = connect(cfg)?;
    let human_time = attach_client
        .welcome()
        .caps
        .iter()
        .any(|c| c == caps::HUMAN_TIME_V1);
    let chat_cap = attach_client
        .welcome()
        .caps
        .iter()
        .any(|c| c == caps::CHAT_V1);
    let chat_mention_cap = attach_client
        .welcome()
        .caps
        .iter()
        .any(|c| c == caps::CHAT_MENTION_V1);
    let (reader, writer) = attach_client
        .attach(&split_local(view.panes()))
        .map_err(rerr)?
        .split();
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    let (prefs_tx, prefs_rx) = mpsc::channel();
    let (remote, links_note) = if links {
        let link_tx = tx.clone();
        Remote::start(move |m| link_tx.send(Msg::Link(m)).is_ok())
    } else {
        (Remote::off(), None)
    };
    if let Some(note) = links_note {
        view.notice = Some(note);
        notice_set = true;
    }
    let guard = Guard::enter().map_err(|e| Error::internal(format!("terminal setup: {e}")))?;
    view.theme = match attach_cfg.theme.as_deref().and_then(ThemeKind::parse) {
        Some(kind) => kind,
        None => {
            let (rgb, typed) = query_background();
            if !typed.is_empty() {
                let _ = tx.send(Msg::Stdin(typed));
            }
            rgb.map_or(ThemeKind::Dark, kind_for_background)
        }
    };
    if mouse {
        let mut out = io::stdout();
        let _ = out.write_all(enter_mouse());
        let _ = out.flush();
    }
    if human_time {
        let mut out = io::stdout();
        let _ = out.write_all(focus_on());
        let _ = out.flush();
    }
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))
        .map_err(|e| Error::internal(format!("terminal setup: {e}")))?;
    let _ = terminal.clear();

    let stdin_tx = tx.clone();
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut stdin = io::stdin().lock();
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => {
                    let _ = stdin_tx.send(Msg::StdinClosed);
                    return;
                }
                Ok(n) => {
                    if stdin_tx.send(Msg::Stdin(buf[..n].to_vec())).is_err() {
                        return;
                    }
                }
            }
        }
    });
    let server_tx = tx.clone();
    thread::spawn(move || {
        let mut reader = reader;
        loop {
            let msg = match reader.recv() {
                Ok(Some(m)) => Msg::Server(m),
                Ok(None) => Msg::Down("the runner closed the connection".into()),
                Err(e) => Msg::Down(e.to_string()),
            };
            let stop = matches!(msg, Msg::Down(_));
            if server_tx.send(msg).is_err() || stop {
                return;
            }
        }
    });
    let _ = ctl.set_timeouts(RPC_TIMEOUT);
    let app_tx = tx.clone();
    let (probe_tx, probe_rx) = mpsc::sync_channel(1);
    let probe_out = tx.clone();
    thread::spawn(move || prober(probe_rx, probe_out));
    let (title_tx, title_rx) = mpsc::sync_channel(1);
    let title_out = tx.clone();
    thread::spawn(move || {
        titler(title_rx, Reads::current, move |found| {
            title_out.send(Msg::Titles(found)).is_ok()
        })
    });
    let (chip_tx, chip_rx) = mpsc::sync_channel(1);
    let chip_out = tx.clone();
    thread::spawn(move || {
        chipper(chip_rx, move |found| {
            chip_out.send(Msg::Chips(found)).is_ok()
        })
    });
    let (peek_tx, peek_rx) = mpsc::sync_channel(1);
    let peek_out = tx.clone();
    thread::spawn(move || {
        peek_worker(peek_rx, Reads::current, move |session, sub, lines| {
            peek_out
                .send(Msg::Peek {
                    session,
                    sub,
                    lines,
                })
                .is_ok()
        })
    });
    let (status_tx, status_rx) = mpsc::sync_channel(1);
    let status_out = tx.clone();
    thread::spawn(move || {
        status_worker(status_rx, Reads::current, move |found| {
            status_out.send(Msg::Status(found)).is_ok()
        })
    });
    let push_dir = cfg.dir.join("push");
    attach_push::prune(&push_dir);
    let (push_tx, push_rx) = mpsc::sync_channel(8);
    let push_out = tx.clone();
    let push_thread_dir = push_dir.clone();
    thread::spawn(move || {
        attach_push::pusher(push_rx, push_thread_dir, move |r| {
            push_out.send(Msg::Pushed(r)).is_ok()
        })
    });
    let (summary_tx, summary_rx) = mpsc::sync_channel(4);
    let summary_out = tx.clone();
    thread::spawn(move || {
        summarizer(summary_rx, Reads::current, move |done| {
            summary_out.send(Msg::Summary(done)).is_ok()
        })
    });
    let (git_tx, git_rx) = mpsc::sync_channel(1);
    let git_out = tx.clone();
    thread::spawn(move || git_worker(git_rx, move |found| git_out.send(Msg::Git(found)).is_ok()));
    let (marks_tx, marks_rx) = mpsc::channel();
    let marks_out = tx.clone();
    thread::spawn(move || {
        super::attach_folders::marks_worker(marks_rx, move |path, mark| {
            marks_out.send(Msg::FolderMark(path, mark)).is_ok()
        })
    });
    let (usage_tx, usage_rx) = mpsc::sync_channel(1);
    let usage_out = tx.clone();
    thread::spawn(move || {
        usage_worker(usage_source(), usage_rx, Reads::current, move |bar| {
            usage_out.send(Msg::Usage(bar)).is_ok()
        })
    });
    let (question_tx, question_rx) = mpsc::sync_channel(1);
    let question_out = tx.clone();
    let question_dir = cfg.dir.clone();
    thread::spawn(move || {
        questioner(
            question_rx,
            question_dir,
            claude_binary(),
            Reads::current,
            move |found, reads| question_out.send(Msg::Questions(found, reads)).is_ok(),
        )
    });
    let (perm_tx, perm_rx) = mpsc::channel();
    let perm_out = tx.clone();
    let perm_cfg = cfg.clone();
    thread::spawn(move || answerer(perm_cfg, perm_rx, perm_out));
    let poll = thread::spawn(move || poller(ctl, tx, prefs_rx));

    let device = attach_chat::open_device();
    let device_poll = device
        .clone()
        .map(|d| attach_chat::DevicePoller::start(d, cfg.clone(), app_tx.clone()));
    let mut app = App {
        watched: Some(view.panes().to_vec()),
        shell_ids: list
            .iter()
            .filter(|s| is_shell_session(&s.argv, &s.name))
            .map(|s| s.id.clone())
            .collect(),
        unsandboxed: list
            .iter()
            .filter(|s| s.no_sandbox)
            .map(|s| s.id.clone())
            .collect(),
        starts: list
            .iter()
            .map(|s| (s.id.clone(), (s.cwd.clone(), s.child_pid)))
            .collect(),
        view,
        mouse,
        cache: ScreenCache::new(),
        splitter: InputSplitter::new(),
        scroll_mode: false,
        writer,
        human_time,
        chat_cap,
        chat_mention_cap,
        chat_sub: None,
        device,
        _device_poll: device_poll,
        window_focused: true,
        focus_seen: false,
        last_user: Instant::now(),
        attention: AttentionTracker::new(),
        prefs_tx,
        perm_tx,
        cfg: cfg.clone(),
        tx: app_tx,
        pending: HashMap::new(),
        creating: HashMap::new(),
        new_flow: NewFlow::default(),
        new_memory: dialog_path(),
        typed: None,
        removing: HashSet::new(),
        stopped: HashSet::new(),
        resuming: HashMap::new(),
        paste_to: None,
        paste_peers: Vec::new(),
        last_interrupt: None,
        dirty: true,
        size: (0, 0),
        sent_sizes: HashMap::new(),
        prev_modes: None,
        last_prefs: None,
        scrolled: None,
        notice_until: notice_set.then(|| Instant::now() + NOTICE_FOR),
        worktree_offer: None,
        worktree_held: None,
        probe_tx,
        probe_pending: false,
        tried: HashSet::new(),
        last_probe: Instant::now(),
        agents: list
            .iter()
            .filter_map(|s| Some((s.id.clone(), agent_src(s)?)))
            .collect(),
        launches: list.iter().map(|s| (s.id.clone(), Launch::of(s))).collect(),
        title_tx,
        title_pending: false,
        titles_tried: HashSet::new(),
        exit_scanned: HashSet::new(),
        last_title: Instant::now(),
        chip_tx,
        chip_pending: false,
        last_chip: Instant::now() - CHIP_EVERY,
        session_tasks: HashMap::new(),
        web_base,
        opener: Box::new(SystemOpener),
        clipboard: Box::new(SystemClipboard),
        text_pending: None,
        clip_busy: Arc::new(AtomicBool::new(false)),
        text_dirty: false,
        text_at: Instant::now(),
        signals: SignalTracker::new(),
        signal_cfg: signal_settings(&attach_cfg),
        prompt_send: attach_cfg.prompt_send.unwrap_or(false),
        summary_mode: SummaryMode::parse(attach_cfg.summary.as_deref()),
        push_cfg: attach_push::settings(&attach_cfg),
        push: tmgr_runner::attach::PushTracker::new(),
        push_tx,
        push_dir,
        summary_tx,
        summary_auto: HashMap::new(),
        summary_dir: cfg.dir.join("summaries"),
        running_seen: HashSet::new(),
        claude: claude_binary(),
        send_enter: None,
        prompts_dir,
        layouts_seen,
        layouts_dir,
        notifier: Box::new(SystemNotifier),
        peek_tx,
        peek_pending: false,
        last_peek: Instant::now() - STATUS_EVERY,
        status_tx,
        usage_tx,
        git_tx,
        marks_tx,
        git_pending: false,
        last_git: Instant::now() - GIT_EVERY,
        usage_pending: false,
        last_usage: Instant::now() - USAGE_EVERY,
        last_watch: Instant::now(),
        status_pending: false,
        last_status: Instant::now() - STATUS_EVERY,
        question_tx,
        question_pending: false,
        last_question: Instant::now() - QUESTIONS_EVERY,
        question_exited: HashSet::new(),
        reads: Reads::default(),
        reads_notified: false,
        qstore: Store::new(&cfg.dir),
        forking: HashSet::new(),
        fork_paste: HashMap::new(),
        template_ids: HashMap::new(),
        remote,
        past: None,
        past_busy: false,
        past_hold: None,
        past_resumes: HashSet::new(),
        past_forks: HashSet::new(),
    };
    let flusher = crate::cmd::time::send::Background::start(cfg.dir.clone());
    let exit = event_loop(&mut app, &rx, &mut terminal);
    app.save_prefs();
    app.remote.shutdown();
    let cfg_now = app.cfg.clone();
    let mut spawning = app.new_flow.is_spawning();
    let mut past = PastFlight {
        busy: app.past_busy,
        resumes: std::mem::take(&mut app.past_resumes),
        forks: std::mem::take(&mut app.past_forks),
    };
    drain_creates(
        &mut app.creating,
        &mut spawning,
        &mut past,
        &rx,
        CREATE_WAIT,
        |info| run_ladder(&cfg_now, &info.id, true, KILL_ONLY),
    );
    let target = app
        .view
        .focused_row()
        .map(|r| (r.name.clone(), r.id.clone()));
    drop(terminal);
    drop(guard);
    drop(rx);
    let (done_tx, done_rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = app.writer.detach();
        drop(app);
        let _ = poll.join();
        let _ = done_tx.send(());
    });
    let _ = done_rx.recv_timeout(CLEANUP_WAIT);
    flusher.finish();

    match exit {
        Exit::Detached => {
            let (name, id) = target.unwrap_or_else(|| (initial.to_string(), initial.to_string()));
            let (name, id) = (sanitize_text(&name), sanitize_text(&id));
            let bin = super::bin();
            let _ = writeln!(
                io::stdout(),
                "detached from {name} ({id}) — it keeps running; reattach with: {bin} attach {id}"
            );
            Ok(0)
        }
        Exit::Signal(sig) => Ok(128 + sig),
        Exit::Lost(why) => Err(Error::new(
            Kind::Offline,
            format!("lost the connection to the runner: {why}"),
        )
        .hint(format!("{} runner status", super::bin()))),
    }
}

fn run_ladder(cfg: &RunnerConfig, id: &str, remove: bool, ladder: Ladder) {
    let Ok(mut c) = connect(cfg) else { return };
    for (signal, wait) in ladder {
        let _ = c.kill(id, signal);
        let end = Instant::now() + Duration::from_secs(*wait);
        while Instant::now() < end {
            let gone = c.list().ok().map(|l| {
                l.iter()
                    .find(|s| s.id == id)
                    .is_none_or(|s| s.state.kind == StateKind::Exited)
            });
            if gone == Some(true) {
                if remove {
                    let _ = c.remove(id);
                }
                return;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
}

fn paste_ready(kind: StateKind, trust: bool, remote_input: Option<Option<bool>>) -> bool {
    match kind {
        StateKind::Exited => true,
        StateKind::Waiting if !trust => remote_input.is_none_or(|input| input.is_some()),
        _ => false,
    }
}

fn keeps_fork_paste(from_past: bool, prefill: &str) -> bool {
    !from_past || !prefill.is_empty()
}

#[derive(Default)]
struct PastFlight {
    busy: bool,
    resumes: HashSet<String>,
    forks: HashSet<String>,
}

fn drain_creates(
    creating: &mut HashMap<String, String>,
    spawning: &mut bool,
    past: &mut PastFlight,
    rx: &mpsc::Receiver<Msg>,
    wait: Duration,
    mut discard: impl FnMut(SessionInfo),
) {
    let end = Instant::now() + wait;
    while !creating.is_empty() || *spawning || past.busy {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match rx.recv_timeout(left) {
            Ok(Msg::Created { result, target, .. }) => {
                creating.remove(&target);
                if let Ok(info) = result {
                    discard(info);
                }
            }
            Ok(Msg::TaskPrepared { .. }) => *spawning = false,
            Ok(Msg::PastPrepared { .. }) => past.busy = false,
            Ok(Msg::PastStarted { result, .. }) => {
                past.busy = false;
                if let Ok(info) = result {
                    discard(info);
                }
            }
            Ok(Msg::Forked { source, result, .. }) if past.forks.remove(&source) => {
                past.busy = false;
                if let Ok(run) = result {
                    discard(run.session);
                }
            }
            Ok(Msg::Resumed { old, .. }) if past.resumes.remove(&old) => past.busy = false,
            Ok(Msg::Spawned { result, req, .. }) => {
                *spawning = false;
                if let (Ok(info), true) = (result, registers_shell(&req)) {
                    discard(info);
                }
            }
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SummaryMode {
    Ask,
    Always,
    Never,
}

impl SummaryMode {
    fn parse(value: Option<&str>) -> SummaryMode {
        match value {
            Some("always") => SummaryMode::Always,
            Some("never") => SummaryMode::Never,
            _ => SummaryMode::Ask,
        }
    }
}

fn create_shell(
    cfg: &RunnerConfig,
    cwds: &[String],
    name: &str,
    argv: Option<Vec<String>>,
    cols: u16,
    rows: u16,
) -> std::result::Result<SessionInfo, String> {
    let mut client = connect(cfg).map_err(|e| sanitize_text(&e.to_string()).into_owned())?;
    let mut last = "no working directory for the new shell".to_string();
    for cwd in cwds {
        let req = CreateReq {
            argv: argv.clone().unwrap_or_else(shell_argv),
            cwd: cwd.clone(),
            name: Some(name.to_string()),
            profile: None,
            cols,
            rows,
            env_pass: Vec::new(),
            task: None,
        };
        match client.create(req) {
            Ok(info) => return Ok(info),
            Err(e) => last = sanitize_text(&rerr(e).to_string()).into_owned(),
        }
    }
    Err(last)
}

#[derive(Debug, PartialEq, Eq)]
enum ResumeStep {
    Start,
    Ignore,
    Notice(&'static str),
}

fn resume_step(row: Option<&SessionRow>, resuming: &HashMap<String, Instant>) -> ResumeStep {
    match row {
        None => ResumeStep::Ignore,
        Some(r) if resuming.contains_key(&r.id) => ResumeStep::Ignore,
        Some(r) if !r.exited() => ResumeStep::Notice("only an exited session can be resumed"),
        Some(_) => ResumeStep::Start,
    }
}

const CLICK_GRACE_MS: u64 = 500;

fn just_exited(row: &SessionRow, now: u64) -> bool {
    row.exited() && now.saturating_sub(row.state.since_ms) < CLICK_GRACE_MS
}

fn control_of(cmd: Cmd) -> Option<Control> {
    match cmd {
        Cmd::Stop => Some(Control::Stop),
        Cmd::Remove => Some(Control::Close),
        Cmd::Restart => Some(Control::Restart),
        Cmd::Fork => Some(Control::Fork),
        _ => None,
    }
}

fn blocked_by_resume(resuming: &HashMap<String, Instant>, id: &str, ctl: Control) -> bool {
    matches!(ctl, Control::Stop | Control::Close) && resuming.contains_key(id)
}

fn resumed_notice(name: &str, via: Option<&str>) -> String {
    match via {
        Some("fresh") => format!("resumed {name} (fresh)"),
        Some("rerun") => format!("resumed {name} (rerun)"),
        _ => format!("resumed {name}"),
    }
}

const NO_RESUME_CAP: &str = "this runner cannot resume sessions yet, restart it";

fn busy_error(e: &std::io::Error) -> bool {
    e.to_string().starts_with("busy: ")
}

fn resume_attempt(
    cfg: &RunnerConfig,
    id: &str,
    cols: u16,
    rows: u16,
) -> std::result::Result<RestoredRun, (bool, String)> {
    let clean = |s: String| sanitize_text(&s).into_owned();
    let mut client = connect(cfg).map_err(|e| (false, clean(e.to_string())))?;
    if !client
        .welcome()
        .caps
        .iter()
        .any(|c| c == caps::SESSIONS_RESUME_V1)
    {
        return Err((false, NO_RESUME_CAP.into()));
    }
    let _ = client.set_timeouts(RESUME_WAIT);
    client
        .resume(id, cols, rows)
        .map_err(|e| (busy_error(&e), clean(rerr(e).to_string())))
}

fn resume_call(
    cfg: &RunnerConfig,
    id: &str,
    cols: u16,
    rows: u16,
) -> std::result::Result<RestoredRun, String> {
    resume_attempt(cfg, id, cols, rows).map_err(|(_, e)| e)
}

const RESTART_RETRY: Duration = Duration::from_secs(5);

fn can_resume(cfg: &RunnerConfig) -> std::result::Result<(), String> {
    let client = connect(cfg).map_err(|e| sanitize_text(&e.to_string()).into_owned())?;
    if client
        .welcome()
        .caps
        .iter()
        .any(|c| c == caps::SESSIONS_RESUME_V1)
    {
        Ok(())
    } else {
        Err(NO_RESUME_CAP.into())
    }
}

fn restart_call(
    cfg: &RunnerConfig,
    id: &str,
    cols: u16,
    rows: u16,
) -> std::result::Result<RestoredRun, String> {
    can_resume(cfg)?;
    run_ladder(cfg, id, false, STOP_LADDER);
    let end = Instant::now() + RESTART_RETRY;
    let exited = || {
        connect(cfg)
            .ok()
            .and_then(|mut c| c.list().ok())
            .is_some_and(|l| {
                l.iter()
                    .find(|s| s.id == id)
                    .is_none_or(|s| s.state.kind == StateKind::Exited)
            })
    };
    while !exited() {
        if Instant::now() >= end {
            return Err("could not stop the session, nothing was restarted".into());
        }
        thread::sleep(Duration::from_millis(200));
    }
    let end = Instant::now() + RESTART_RETRY;
    loop {
        match resume_attempt(cfg, id, cols, rows) {
            Err((true, _)) if Instant::now() < end => thread::sleep(Duration::from_millis(300)),
            result => return result.map_err(|(_, e)| e),
        }
    }
}

fn dropped_path_exists(data: &[u8]) -> bool {
    let text = String::from_utf8_lossy(data);
    let mut path = String::new();
    let mut chars = text.trim_end().chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                path.push(n);
            }
        } else {
            path.push(c);
        }
    }
    let path = match path.strip_prefix("~/") {
        Some(rest) => match std::env::var_os("HOME") {
            Some(home) => std::path::Path::new(&home).join(rest),
            None => return false,
        },
        None => std::path::PathBuf::from(path),
    };
    path.exists()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_busy_resume_errors_are_retried() {
        let e = |m: &str| std::io::Error::other(m.to_string());
        assert!(busy_error(&e("busy: session is starting")));
        for m in ["not_found: x", "forbidden: x", "internal: busy: x"] {
            assert!(!busy_error(&e(m)), "{m}");
        }
    }

    #[test]
    fn transcript_text_leaves_only_with_claude_consent() {
        let off = Reads {
            claude: false,
            codex: true,
        };
        assert_eq!(outbound_denial(off), off.hint());
        assert!(outbound_denial(off).is_some());
        assert!(outbound_denial(Reads::default()).is_some());
        assert!(outbound_denial(Reads {
            claude: true,
            codex: false
        })
        .is_none());
    }

    #[test]
    fn background_reply_is_cut_out_and_typed_bytes_are_kept() {
        let mut buf = b"ab\x1b]11;rgb:ff/ff/ff\x07cd\x1b[?62;4cef".to_vec();
        assert!(super::take_span(&mut buf, b"\x1b[?", &[b"c"]).is_some());
        let osc = super::take_span(&mut buf, b"\x1b]11;", &[b"\x07", b"\x1b\\"]);
        assert_eq!(osc.unwrap(), b"\x1b]11;rgb:ff/ff/ff\x07");
        assert_eq!(buf, b"abcdef");
        let mut partial = b"\x1b]11;rgb:ff".to_vec();
        assert!(super::take_span(&mut partial, b"\x1b]11;", &[b"\x07"]).is_none());
        assert_eq!(partial, b"\x1b]11;rgb:ff");
    }

    use super::*;
    use tmgr_ipc::api::State;
    use tmgr_runner::attach::{ScrollKey, SidebarItem, SpawnKind};

    fn info(id: &str) -> SessionInfo {
        SessionInfo {
            manager: false,
            agent_session_id: None,
            limit: None,
            handoff_from: None,
            managed: false,
            team: None,
            id: id.into(),
            name: id.into(),
            argv: Vec::new(),
            cwd: String::new(),
            profile: None,
            state: State {
                kind: StateKind::Working,
                since_ms: 0,
                detail: None,
                exit_code: None,
            },
            created_ms: 0,
            cols: 80,
            rows: 24,
            shim_pid: 0,
            child_pid: 0,
            task: None,
            bundle_sha256: None,
            origin: None,
            permission_mode: None,
            resumed_from: None,
            human_s: None,
            no_sandbox: false,
            checkpoints: None,
            permission_cards: false,
            kind: None,
            program_status: None,
            shell: None,
        }
    }

    #[test]
    fn ended_sandboxed_session_still_limits_git_in_its_folder() {
        let mut ended = info("s_ended");
        ended.state.kind = StateKind::Exited;
        let mut free = info("s_free");
        free.no_sandbox = true;
        let mut other = info("s_other");
        other.no_sandbox = true;
        let list = [ended, free, other];
        let unsandboxed: HashSet<String> = ["s_free", "s_other"].map(String::from).into();
        let starts: HashMap<String, (String, u32)> =
            HashMap::from([("s_ended".to_string(), ("/w/proj".to_string(), 0))]);
        let roots = sandboxed_roots(&rows(&list), &starts, &unsandboxed);
        let inside = [PathBuf::from("/w/proj/sub")];
        let outside = [PathBuf::from("/w/elsewhere")];
        assert!(git_branch_only("s_free", &inside, &unsandboxed, &roots));
        assert!(!git_branch_only("s_other", &outside, &unsandboxed, &roots));
        assert!(git_branch_only("s_ended", &outside, &unsandboxed, &roots));
    }

    #[test]
    fn cards_are_polled_only_for_sessions_with_the_flag() {
        let mut on = info("s_on");
        on.permission_cards = true;
        assert!(cards_wanted(&[info("s_off")]).is_empty());
        assert_eq!(
            cards_wanted(&[info("s_off"), on]),
            HashSet::from(["s_on".to_string()])
        );
    }

    #[test]
    fn keys_reach_the_pane_unless_the_card_overlay_is_open() {
        let mut view = ViewState::new(Vec::new(), "local");
        let key = Action::Forward(b"y".to_vec());
        assert_eq!(route(&view, &key), Route::Other);
        view.set_cards_on(HashSet::from(["a".to_string()]));
        assert_eq!(route(&view, &key), Route::Other);
        view.open_permissions();
        assert_eq!(route(&view, &key), Route::Other);
    }

    fn created(id: &str, target: &str) -> Msg {
        Msg::Created {
            result: Ok(info(id)),
            dir: SplitDir::Right,
            target: target.into(),
        }
    }

    fn session_row(kind: StateKind) -> SessionRow {
        rows(&[SessionInfo {
            state: State {
                kind,
                since_ms: 0,
                detail: None,
                exit_code: None,
            },
            ..info("s1")
        }])
        .remove(0)
    }

    #[test]
    fn an_unrestricted_manager_row_carries_a_visible_marker() {
        let mut m = info("m1");
        m.manager = true;
        assert_eq!(rows(std::slice::from_ref(&m))[0].name, "m1");
        m.no_sandbox = true;
        assert!(rows(&[m])[0]
            .name
            .starts_with("UNRESTRICTED manager: no sandbox, bypass"));
    }

    #[test]
    fn only_an_exited_session_starts_a_resume() {
        let none = HashMap::new();
        assert_eq!(
            resume_step(Some(&session_row(StateKind::Exited)), &none),
            ResumeStep::Start
        );
        assert_eq!(
            resume_step(Some(&session_row(StateKind::Working)), &none),
            ResumeStep::Notice("only an exited session can be resumed")
        );
        assert_eq!(resume_step(None, &none), ResumeStep::Ignore);
    }

    #[test]
    fn a_second_resume_of_the_same_session_is_ignored() {
        let busy = HashMap::from([("s1".to_string(), Instant::now())]);
        assert_eq!(
            resume_step(Some(&session_row(StateKind::Exited)), &busy),
            ResumeStep::Ignore
        );
    }

    #[test]
    fn stop_and_remove_are_ignored_while_a_resume_runs() {
        let busy = HashMap::from([("s1".to_string(), Instant::now())]);
        for ctl in [Control::Stop, Control::Close] {
            assert!(blocked_by_resume(&busy, "s1", ctl));
            assert!(!blocked_by_resume(&busy, "s2", ctl));
            assert!(!blocked_by_resume(&HashMap::new(), "s1", ctl));
        }
        for ctl in [Control::Resume, Control::Interrupt] {
            assert!(!blocked_by_resume(&busy, "s1", ctl));
        }
        assert_eq!(control_of(Cmd::Stop), Some(Control::Stop));
        assert_eq!(control_of(Cmd::Remove), Some(Control::Close));
        assert_eq!(control_of(Cmd::Resume), None);
        assert_eq!(control_of(Cmd::Restart), Some(Control::Restart));
        assert_eq!(control_of(Cmd::Fork), Some(Control::Fork));
    }

    #[test]
    fn restart_picks_a_step_from_the_row_and_the_flags() {
        let row = session_row;
        assert_eq!(restart_step(None, false, false), RestartStep::Ignore);
        let working = row(StateKind::Working);
        assert_eq!(
            restart_step(Some(&working), true, false),
            RestartStep::Ignore
        );
        assert_eq!(
            restart_step(Some(&working), false, false),
            RestartStep::Confirm
        );
        assert_eq!(
            restart_step(Some(&row(StateKind::Exited)), false, false),
            RestartStep::Resume
        );
        for kind in [StateKind::Waiting, StateKind::Blocked, StateKind::Starting] {
            assert_eq!(
                restart_step(Some(&row(kind)), false, false),
                RestartStep::StopThenResume
            );
        }
        for kind in [StateKind::Working, StateKind::Exited, StateKind::Waiting] {
            assert_eq!(
                restart_step(Some(&row(kind)), false, true),
                RestartStep::Flagged
            );
        }
    }

    #[test]
    fn launch_facts_come_from_the_session_info() {
        let mut s = info("s1");
        s.profile = Some("claude-code".into());
        s.cwd = "/work/app".into();
        s.permission_mode = Some("bypass".into());
        s.agent_session_id = Some("0b8f3c52-94c5-4c0e-8e2c-0d1b2f3a4b5c".into());
        let l = Launch::of(&s);
        assert!(l.bypass() && l.flagged() && !l.no_sandbox());
        assert!(matches!(fork_step(&l), ForkStep::Fresh(_)));
        s.permission_mode = None;
        assert_eq!(fork_step(&Launch::of(&s)), ForkStep::Native);
        s.agent_session_id = None;
        assert_eq!(fork_step(&Launch::of(&s)), ForkStep::Native);
        s.no_sandbox = true;
        let ForkStep::Fresh(req) = fork_step(&Launch::of(&s)) else {
            panic!("expected a fresh fork");
        };
        assert_eq!(req.folder, "/work/app");
        assert!(!req.bypass && req.no_sandbox && req.task.is_none());
    }

    #[test]
    fn a_click_right_after_the_exit_is_not_a_resume() {
        let mut exited = session_row(StateKind::Exited);
        exited.state.since_ms = 10_000;
        assert!(just_exited(&exited, 10_000));
        assert!(just_exited(&exited, 10_499));
        assert!(!just_exited(&exited, 10_500));
        assert!(!just_exited(&exited, 60_000));
        let mut running = session_row(StateKind::Working);
        running.state.since_ms = 10_000;
        assert!(!just_exited(&running, 10_100));
    }

    #[test]
    fn resumed_notice_names_the_fallback_used() {
        assert_eq!(resumed_notice("a", Some("id")), "resumed a");
        assert_eq!(resumed_notice("a", Some("continue")), "resumed a");
        assert_eq!(resumed_notice("a", Some("fresh")), "resumed a (fresh)");
        assert_eq!(resumed_notice("a", Some("rerun")), "resumed a (rerun)");
        assert_eq!(resumed_notice("a", None), "resumed a");
    }

    #[test]
    fn a_palette_stop_asks_before_acting_and_a_session_entry_focuses() {
        let mut view = ViewState::new(rows(&[info("a"), info("b")]), "t");
        view.select("a");
        view.apply(Cmd::Palette);
        view.insert_palette_text(b"stop");
        let PaletteEdit::Run(PaletteEntry::Cmd(cmd)) = view.edit_palette(b"\r") else {
            panic!("expected a command entry");
        };
        assert_eq!(cmd, Cmd::Stop);
        assert!(view.palette.is_none());
        view.apply(cmd);
        assert!(view.confirm.is_some());
        view.confirm = None;
        view.apply(Cmd::Palette);
        view.insert_palette_text(b"b");
        let PaletteEdit::Run(entry @ PaletteEntry::Session(_)) = view.edit_palette(b"\r") else {
            panic!("expected a session entry");
        };
        assert_eq!(entry, PaletteEntry::Session("b".into()));
        view.open("b");
        assert_eq!(view.focused_session(), Some("b"));
    }

    #[test]
    fn a_session_kind_is_a_shell_an_agent_profile_or_unknown() {
        let mut i = info("n");
        i.argv = vec!["/bin/zsh".into(), "-l".into()];
        i.name = "sh-3".into();
        assert_eq!(session_kind(&i).as_deref(), Some("shell"));
        let mut i = info("n");
        i.profile = Some("claude".into());
        assert_eq!(session_kind(&i).as_deref(), Some("agent:claude"));
        i.profile = None;
        assert_eq!(session_kind(&i), None);
    }

    #[test]
    fn the_shell_attach_runs_in_is_not_listed() {
        let list = [info("s_aaaaaaaaaa"), info("s_bbbbbbbbbb")];
        let ids = |host| {
            rows_outside(&list, host)
                .into_iter()
                .map(|r| r.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(None), ["s_aaaaaaaaaa", "s_bbbbbbbbbb"]);
        assert_eq!(ids(Some("s_aaaaaaaaaa")), ["s_bbbbbbbbbb"]);
    }

    #[test]
    fn rows_carry_the_resumed_from_link() {
        let mut i = info("n");
        i.resumed_from = Some("o".into());
        assert_eq!(rows(&[i])[0].resumed_from.as_deref(), Some("o"));
    }

    #[test]
    fn drain_discards_every_in_flight_shell() {
        let (tx, rx) = mpsc::sync_channel(8);
        let mut creating = HashMap::from([
            ("a".to_string(), "sh-1".to_string()),
            ("b".to_string(), "sh-2".to_string()),
        ]);
        tx.send(created("s1", "a")).unwrap();
        tx.send(Msg::StdinClosed).unwrap();
        tx.send(Msg::Created {
            result: Err("boom".into()),
            dir: SplitDir::Down,
            target: "b".into(),
        })
        .unwrap();
        let mut killed = Vec::new();
        drain_creates(
            &mut creating,
            &mut false,
            &mut PastFlight::default(),
            &rx,
            Duration::from_secs(1),
            |i| killed.push(i.id),
        );
        assert!(creating.is_empty());
        assert_eq!(killed, vec!["s1"]);
    }

    #[test]
    fn drain_keeps_a_spawned_session_and_stops_waiting() {
        let (tx, rx) = mpsc::sync_channel(8);
        let mut creating = HashMap::new();
        let mut spawning = true;
        tx.send(Msg::Spawned {
            id: 1,
            result: Ok(info("s1")),
            req: NewRequest {
                kind: SpawnKind::Custom { line: "x".into() },
                folder: "/".into(),
                name: None,
                place: Place::Right,
                task: None,
                worktree: false,
                checkpoints: None,
                permission_cards: false,
                bypass: false,
                no_sandbox: false,
                host: None,
                pin: None,
            },
            target: "a".into(),
        })
        .unwrap();
        let mut killed = Vec::new();
        drain_creates(
            &mut creating,
            &mut spawning,
            &mut PastFlight::default(),
            &rx,
            Duration::from_secs(1),
            |i| killed.push(i.id),
        );
        assert!(!spawning);
        assert!(killed.is_empty());
    }

    #[test]
    fn drain_gives_up_on_a_spawn_that_never_answers() {
        let (_tx, rx) = mpsc::sync_channel(1);
        let mut spawning = true;
        let start = Instant::now();
        drain_creates(
            &mut HashMap::new(),
            &mut spawning,
            &mut PastFlight::default(),
            &rx,
            Duration::from_millis(100),
            |_| {},
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(spawning);
    }

    #[test]
    fn drain_kills_a_session_started_from_a_past_pick_and_stops_waiting() {
        let (tx, rx) = mpsc::sync_channel(8);
        let mut past = PastFlight {
            busy: true,
            ..PastFlight::default()
        };
        tx.send(Msg::PastStarted {
            result: Ok(info("s1")),
            fork: false,
        })
        .unwrap();
        let mut killed = Vec::new();
        drain_creates(
            &mut HashMap::new(),
            &mut false,
            &mut past,
            &rx,
            Duration::from_secs(1),
            |i| killed.push(i.id),
        );
        assert!(!past.busy);
        assert_eq!(killed, vec!["s1"]);
    }

    #[test]
    fn drain_stops_waiting_for_a_failed_past_start_and_a_finished_prepare() {
        for msg in [
            Msg::PastStarted {
                result: Err("no".into()),
                fork: true,
            },
            Msg::PastPrepared {
                result: Err(SpawnErr {
                    message: "no".into(),
                    hint: None,
                }),
                size: (80, 24),
            },
        ] {
            let (tx, rx) = mpsc::sync_channel(8);
            tx.send(msg).unwrap();
            let mut past = PastFlight {
                busy: true,
                ..PastFlight::default()
            };
            let mut killed = Vec::new();
            drain_creates(
                &mut HashMap::new(),
                &mut false,
                &mut past,
                &rx,
                Duration::from_secs(1),
                |i| killed.push(i.id),
            );
            assert!(!past.busy && killed.is_empty());
        }
    }

    #[test]
    fn a_pending_prompt_waits_for_waiting_no_trust_question_and_a_known_input_state() {
        use StateKind::{Exited, Waiting, Working};
        assert!(paste_ready(Waiting, false, None));
        assert!(!paste_ready(Waiting, true, None));
        assert!(!paste_ready(Working, false, None));
        assert!(paste_ready(Exited, false, None));
        assert!(!paste_ready(Waiting, false, Some(None)));
        assert!(paste_ready(Waiting, false, Some(Some(true))));
        assert!(paste_ready(Waiting, false, Some(Some(false))));
        assert!(!paste_ready(Waiting, true, Some(Some(true))));
    }

    #[test]
    fn an_existing_fork_always_registers_its_paste_and_an_overlay_fork_only_with_a_prefill() {
        assert!(keeps_fork_paste(false, "q"));
        assert!(keeps_fork_paste(false, ""));
        assert!(keeps_fork_paste(true, "q"));
        assert!(!keeps_fork_paste(true, ""));
    }

    #[test]
    fn drain_kills_a_fork_started_from_the_overlay_and_stops_waiting() {
        let (tx, rx) = mpsc::sync_channel(8);
        let mut past = PastFlight {
            busy: true,
            forks: HashSet::from(["src".to_string()]),
            ..PastFlight::default()
        };
        tx.send(Msg::Forked {
            source: "src".into(),
            prefill: String::new(),
            conversation: "c".into(),
            result: Ok(RestoredRun {
                session: info("f1"),
                resumed: false,
                via: None,
            }),
        })
        .unwrap();
        let mut killed = Vec::new();
        let start = Instant::now();
        drain_creates(
            &mut HashMap::new(),
            &mut false,
            &mut past,
            &rx,
            Duration::from_secs(5),
            |i| killed.push(i.id),
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(killed, vec!["f1"]);
        assert!(!past.busy && past.forks.is_empty());
    }

    #[test]
    fn drain_stops_waiting_for_an_overlay_resume_and_keeps_the_resumed_session() {
        let (tx, rx) = mpsc::sync_channel(8);
        let mut past = PastFlight {
            busy: true,
            resumes: HashSet::from(["old".to_string()]),
            ..PastFlight::default()
        };
        tx.send(Msg::Resumed {
            old: "old".into(),
            result: Ok(RestoredRun {
                session: info("new"),
                resumed: false,
                via: None,
            }),
        })
        .unwrap();
        let mut killed = Vec::new();
        let start = Instant::now();
        drain_creates(
            &mut HashMap::new(),
            &mut false,
            &mut past,
            &rx,
            Duration::from_secs(5),
            |i| killed.push(i.id),
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(killed.is_empty());
        assert!(!past.busy && past.resumes.is_empty());
    }

    #[test]
    fn a_finished_past_prepare_does_not_end_the_wait_for_a_dialog_spawn() {
        let (tx, rx) = mpsc::sync_channel(8);
        tx.send(Msg::PastPrepared {
            result: Err(SpawnErr {
                message: "no".into(),
                hint: None,
            }),
            size: (80, 24),
        })
        .unwrap();
        let mut spawning = true;
        let mut past = PastFlight {
            busy: true,
            ..PastFlight::default()
        };
        drain_creates(
            &mut HashMap::new(),
            &mut spawning,
            &mut past,
            &rx,
            Duration::from_millis(300),
            |_| {},
        );
        assert!(spawning);
        assert!(!past.busy);
    }

    #[test]
    fn a_dialog_spawn_does_not_end_the_wait_for_a_past_start() {
        let (tx, rx) = mpsc::sync_channel(8);
        tx.send(Msg::Spawned {
            id: 1,
            result: Ok(info("s1")),
            req: NewRequest {
                kind: SpawnKind::Custom { line: "x".into() },
                folder: "/".into(),
                name: None,
                place: Place::Right,
                task: None,
                worktree: false,
                checkpoints: None,
                permission_cards: false,
                bypass: false,
                no_sandbox: false,
                host: None,
                pin: None,
            },
            target: "a".into(),
        })
        .unwrap();
        let mut spawning = true;
        let mut past = PastFlight {
            busy: true,
            ..PastFlight::default()
        };
        drain_creates(
            &mut HashMap::new(),
            &mut spawning,
            &mut past,
            &rx,
            Duration::from_millis(300),
            |_| {},
        );
        assert!(!spawning);
        assert!(past.busy);
    }

    #[test]
    fn the_overlay_takes_keys_pastes_and_drops_and_swallows_the_mouse() {
        let key = Action::Forward(b"a".to_vec());
        let paste = Action::Paste {
            data: b"x".to_vec(),
            start: true,
            end: true,
        };
        for a in [key.clone(), paste, Action::Drop(b"/x".to_vec())] {
            assert_eq!(past_route(true, false, &a), PastRoute::Overlay);
            assert_eq!(past_route(false, false, &a), PastRoute::Pass);
            assert_eq!(past_route(true, true, &a), PastRoute::Pass);
        }
        assert_eq!(
            past_route(true, false, &Action::Scroll(ScrollKey::Up)),
            PastRoute::Swallow
        );
        assert_eq!(past_route(true, false, &Action::FocusOut), PastRoute::Pass);
    }

    #[test]
    fn any_command_but_the_toggle_closes_the_overlay() {
        for cmd in [
            Cmd::NewSession,
            Cmd::Detach,
            Cmd::Help,
            Cmd::Palette,
            Cmd::Stop,
        ] {
            assert_eq!(
                past_route(true, false, &Action::Cmd(cmd)),
                PastRoute::Close,
                "{cmd:?}"
            );
            assert_eq!(past_route(false, false, &Action::Cmd(cmd)), PastRoute::Pass);
        }
        assert_eq!(
            past_route(true, false, &Action::Cmd(Cmd::ResumePast)),
            PastRoute::Pass
        );
    }

    #[test]
    fn dialog_kinds_map_to_the_menu_agents() {
        assert_eq!(menu_agent("claude"), Some("claude-code"));
        assert_eq!(menu_agent("codex"), Some("codex"));
        for other in ["shell", "custom", "agent:foo", ""] {
            assert_eq!(menu_agent(other), None);
        }
        let mut v = ViewState::new(Vec::new(), "r");
        v.open_new_session("/".into(), installed_kinds(), "/".into());
        let mut d = v.new_session.clone().unwrap();
        d.kind = d.kinds.iter().position(|k| k.id == "codex").unwrap();
        assert_eq!(dialog_agent(&d), Some("codex"));
        d.kind = d.kinds.iter().position(|k| k.id == "shell").unwrap();
        assert_eq!(dialog_agent(&d), None);
    }

    #[test]
    fn drain_returns_at_once_when_nothing_is_in_flight() {
        let (_tx, rx) = mpsc::sync_channel(1);
        let mut creating = HashMap::new();
        let start = Instant::now();
        drain_creates(
            &mut creating,
            &mut false,
            &mut PastFlight::default(),
            &rx,
            Duration::from_secs(2),
            |_| {},
        );
        assert!(start.elapsed() < Duration::from_millis(200));
    }

    #[test]
    fn drain_gives_up_after_the_deadline() {
        let (_tx, rx) = mpsc::sync_channel(1);
        let mut creating = HashMap::from([("a".to_string(), "sh-1".to_string())]);
        let start = Instant::now();
        drain_creates(
            &mut creating,
            &mut false,
            &mut PastFlight::default(),
            &rx,
            Duration::from_millis(100),
            |_| {},
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(creating.len(), 1);
    }

    #[test]
    fn drain_discards_an_unnamed_dialog_shell_but_keeps_other_kinds() {
        let (tx, rx) = mpsc::sync_channel(8);
        let spawned = |id: &str, kind: SpawnKind, name: Option<&str>| Msg::Spawned {
            id: 1,
            result: Ok(info(id)),
            req: NewRequest {
                kind,
                folder: "/".into(),
                name: name.map(str::to_string),
                place: Place::Right,
                task: None,
                worktree: false,
                checkpoints: None,
                permission_cards: false,
                bypass: false,
                no_sandbox: false,
                host: None,
                pin: None,
            },
            target: "a".into(),
        };
        let mut killed = Vec::new();
        for (id, kind, name) in [
            ("shell", SpawnKind::Shell, None),
            ("named", SpawnKind::Shell, Some("mine")),
            ("custom", SpawnKind::Custom { line: "x".into() }, None),
            (
                "agent",
                SpawnKind::Agent {
                    profile: "codex".into(),
                },
                None,
            ),
        ] {
            tx.send(spawned(id, kind, name)).unwrap();
            let mut spawning = true;
            drain_creates(
                &mut HashMap::new(),
                &mut spawning,
                &mut PastFlight::default(),
                &rx,
                Duration::from_secs(1),
                |i| killed.push(i.id),
            );
        }
        assert_eq!(killed, vec!["shell"]);
    }

    fn one_session_view() -> ViewState {
        let mut v = ViewState::new(rows(&[info("s1")]), "");
        v.set_initial("s1");
        v
    }

    fn typed() -> Action {
        Action::Forward(b"a".to_vec())
    }

    #[test]
    fn rows_carry_the_human_seconds() {
        let mut i = info("s1");
        i.human_s = Some(125);
        assert_eq!(rows(&[i]).remove(0).you, Some(125));
        assert_eq!(rows(&[info("s2")]).remove(0).you, None);
    }

    #[test]
    fn attention_follows_the_focused_session_and_drops_to_none_in_overlays() {
        let mut v = one_session_view();
        assert_eq!(attention_target(&v), Some("s1"));
        v.help = true;
        assert_eq!(attention_target(&v), None);
        v.help = false;
        v.sidebar_focus = Some(SidebarItem::Session("s1".into()));
        assert_eq!(attention_target(&v), None);
    }

    #[test]
    fn attention_leaves_the_panes_of_a_hidden_tab() {
        let mut v = ViewState::new(rows(&[info("a"), info("b"), info("c")]), "t");
        v.width = 140;
        v.apply(Cmd::Split);
        assert_eq!(v.panes(), ["a", "b"]);
        v.open("c");
        assert_eq!(attention_target(&v), Some("c"));
        v.apply(Cmd::NextTab);
        assert!(matches!(attention_target(&v), Some("a" | "b")));
    }

    #[test]
    fn input_forwarded_to_a_session_is_not_a_user_action() {
        let mut v = one_session_view();
        assert!(!is_user_action(&v, &typed()));
        assert!(!is_user_action(&v, &Action::FocusIn));
        assert!(!is_user_action(&v, &Action::FocusOut));
        assert!(is_user_action(&v, &Action::Cmd(Cmd::Palette)));
        assert!(is_user_action(&v, &Action::Scroll(ScrollKey::PageUp)));
        v.help = true;
        assert!(is_user_action(&v, &typed()));
    }

    fn dialog_kinds() -> Vec<KindOpt> {
        let k = |id: &str, spawn, bypass| KindOpt {
            id: id.into(),
            label: id.into(),
            spawn,
            bypass,
        };
        vec![
            k(
                "claude-code",
                SpawnKind::Agent {
                    profile: "claude-code".into(),
                },
                true,
            ),
            k(
                "codex",
                SpawnKind::Agent {
                    profile: "codex".into(),
                },
                false,
            ),
            k("shell", SpawnKind::Shell, false),
        ]
    }

    fn gate(
        _: bool,
        _: bool,
    ) -> std::result::Result<tmgr_runner::attach::PrivAsk, (String, Option<String>)> {
        Err(("unused".into(), None))
    }

    fn dialog_view(path: Option<&Path>) -> ViewState {
        let mut v = ViewState::new(Vec::new(), "r");
        v.priv_gate = Some(gate);
        open_with_memory(&mut v, "/".into(), dialog_kinds(), "/".into(), path);
        v
    }

    fn started(kind: SpawnKind, task: Option<&str>) -> NewRequest {
        NewRequest {
            kind,
            folder: "/".into(),
            name: None,
            place: Place::Right,
            task: task.map(str::to_string),
            worktree: true,
            checkpoints: Some(true),
            permission_cards: true,
            bypass: true,
            no_sandbox: true,
            host: None,
            pin: None,
        }
    }

    fn claude() -> SpawnKind {
        SpawnKind::Agent {
            profile: "claude-code".into(),
        }
    }

    #[test]
    fn a_started_dialog_agent_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attach-new.toml");
        let mut v = dialog_view(Some(&path));
        v.new_session.as_mut().unwrap().permission_cards = true;
        save_dialog_memory(
            Some(&path),
            v.new_session.as_ref(),
            true,
            &started(claude(), None),
        );
        assert_eq!(
            load_dialog(&path),
            DialogMemory {
                agent: "claude-code".into(),
                bypass: true,
                no_sandbox: true,
                worktree: Some(true),
                permission_cards: Some(true),
                checkpoints: Some(true),
            }
        );
    }

    #[test]
    fn a_start_that_dropped_the_cards_keeps_the_dialog_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attach-new.toml");
        let mut v = dialog_view(Some(&path));
        v.new_session.as_mut().unwrap().permission_cards = true;
        let mut req = started(claude(), None);
        req.permission_cards = false;
        save_dialog_memory(Some(&path), v.new_session.as_ref(), true, &req);
        assert_eq!(load_dialog(&path).permission_cards, Some(true));
    }

    #[test]
    fn task_shell_failed_and_non_dialog_starts_leave_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attach-new.toml");
        let v = dialog_view(Some(&path));
        let dialog = v.new_session.as_ref();
        save_dialog_memory(Some(&path), dialog, true, &started(claude(), Some("TM-1")));
        save_dialog_memory(Some(&path), dialog, true, &started(SpawnKind::Shell, None));
        save_dialog_memory(Some(&path), dialog, false, &started(claude(), None));
        save_dialog_memory(Some(&path), None, true, &started(claude(), None));
        save_dialog_memory(None, dialog, true, &started(claude(), None));
        assert!(!path.exists());
        save_dialog_memory(Some(&path), dialog, true, &started(claude(), None));
        let before = std::fs::read(&path).unwrap();
        save_dialog_memory(Some(&path), dialog, true, &started(SpawnKind::Shell, None));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn the_next_dialog_shows_what_the_last_start_used() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attach-new.toml");
        let mut v = dialog_view(Some(&path));
        {
            let ns = v.new_session.as_ref().unwrap();
            assert!(!ns.bypass && !ns.worktree && !ns.permission_cards);
        }
        v.new_session.as_mut().unwrap().permission_cards = true;
        save_dialog_memory(
            Some(&path),
            v.new_session.as_ref(),
            true,
            &started(claude(), None),
        );
        v.new_session = None;
        open_with_memory(&mut v, "/".into(), dialog_kinds(), "/".into(), Some(&path));
        let ns = v.new_session.as_ref().unwrap();
        assert!(ns.bypass && ns.no_sandbox);
        assert!(ns.worktree && ns.permission_cards && ns.checkpoints);
    }

    #[test]
    fn a_failed_start_reopens_with_the_privileges_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attach-new.toml");
        save_dialog(
            &path,
            &DialogMemory {
                agent: "claude-code".into(),
                bypass: true,
                no_sandbox: true,
                ..DialogMemory::default()
            },
        )
        .unwrap();
        let v = dialog_view(Some(&path));
        let base = v.new_session.clone().unwrap();
        assert!(base.bypass && base.no_sandbox);
        let again = dialog_for(&base, &started(claude(), None));
        assert!(!again.bypass && !again.no_sandbox);
    }

    #[test]
    fn a_missing_or_unreadable_file_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attach-new.toml");
        let v = dialog_view(Some(&path));
        let ns = v.new_session.as_ref().unwrap();
        assert!(!ns.bypass && !ns.no_sandbox && ns.error_hint.is_none());
        std::fs::write(&path, "agent = [").unwrap();
        let v = dialog_view(Some(&path));
        assert!(v.new_session.as_ref().unwrap().error_hint.is_none());
        let v = dialog_view(None);
        assert!(v.new_session.as_ref().unwrap().error_hint.is_none());
    }

    struct EmptyScreens;

    impl tmgr_runner::attach::ScreenSource for EmptyScreens {
        fn snapshot(&self, _: &str) -> Option<&tmgr_ipc::api::Snapshot> {
            None
        }
        fn dropped(&self, _: &str) -> u64 {
            0
        }
    }

    fn render_lines(v: &ViewState, cols: u16, rows: u16) -> Vec<String> {
        let mut term =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows)).unwrap();
        term.draw(|f| render(f, v, &EmptyScreens)).unwrap();
        let buf = term.backend().buffer();
        (0..rows)
            .map(|y| {
                (0..cols)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    fn sample_rows() -> Vec<SessionRow> {
        let row = |id: &str, name: &str| SessionRow {
            id: id.into(),
            name: name.into(),
            state: State {
                kind: StateKind::Working,
                since_ms: 0,
            },
            age: "1m".into(),
            you: None,
            esc: false,
            resumed_from: None,
        };
        vec![
            row("s1", "very-long-mobile-session-name-alpha"),
            row("s2", "backend-api"),
        ]
    }

    #[test]
    fn narrow_viewport_starts_full_width_and_toggles_fullscreen_sessions_list() {
        let area = Rect::new(0, 0, 50, 24);
        let mut v = ViewState::new(sample_rows(), "local");
        v.width = 50;
        v.apply_prefs(&LayoutPrefs {
            sidebar: Some(true),
            sidebar_width: Some(40),
            ..LayoutPrefs::default()
        });
        v.set_initial("s1");

        let lay = layout(area, &v);
        assert!(lay.sidebar.is_none());
        assert_eq!(lay.panes.len(), 1);
        assert_eq!(lay.panes[0].outer.width, 50);

        v.apply(Cmd::Sidebar);
        assert!(v.enter_sidebar(area));
        let lay = layout(area, &v);
        assert_eq!(lay.sidebar.map(|r| r.width), Some(50));
        assert!(lay.panes.is_empty());

        let edit = v.edit_sidebar(area, b"j\r");
        assert_eq!(edit, SidebarEdit::Select("s2".into()));
        assert!(v.sidebar_focus.is_none());
        let lay = layout(area, &v);
        assert!(lay.sidebar.is_none());
        assert_eq!(lay.panes.len(), 1);
        assert_eq!(lay.panes[0].outer.width, 50);
        assert_eq!(v.focused_session(), Some("s2"));

        v.apply(Cmd::Sidebar);
        assert!(v.enter_sidebar(area));
        assert_eq!(v.edit_sidebar(area, b"\x1b"), SidebarEdit::Leave);
        assert!(v.sidebar_focus.is_none());
        assert!(layout(area, &v).sidebar.is_none());

        v.apply(Cmd::Sidebar);
        assert!(v.enter_sidebar(area));
        v.apply(Cmd::Sidebar);
        assert!(v.sidebar_focus.is_none());
        assert!(layout(area, &v).sidebar.is_none());
    }

    #[test]
    fn narrow_footer_stays_compact_and_single_line_safe_at_50_cols() {
        let mut v = ViewState::new(sample_rows(), "local");
        v.width = 50;
        v.set_initial("s1");
        v.questions.push(tmgr_runner::questions::Entry {
            id: "q1".into(),
            session_id: "s1".into(),
            session_name: "very-long-mobile-session-name-alpha".into(),
            kind: tmgr_runner::questions::Kind::Question,
            text: "Ship it?".into(),
            status: tmgr_runner::questions::Status::Open,
            created_ms: 0,
            updated_ms: 0,
            context_id: None,
            context_line: None,
            context: Vec::new(),
        });

        let lines = render_lines(&v, 50, 20);
        let footer = lines.last().unwrap();
        assert_eq!(footer.chars().count(), 50);
        assert!(footer.contains("?1"), "footer: {footer:?}");
        assert!(footer.contains("^]b list"), "footer: {footer:?}");

        v.apply(Cmd::Sidebar);
        let lines = render_lines(&v, 50, 20);
        let footer = lines.last().unwrap();
        assert!(footer.contains("^]b back"), "footer: {footer:?}");
    }

    #[test]
    fn narrow_modals_clamp_cleanly_at_45_and_50_cols_without_panicking() {
        for cols in [40u16, 45, 50] {
            let mut v = ViewState::new(sample_rows(), "local");
            v.width = cols;
            v.set_initial("s1");

            v.help = true;
            let lines = render_lines(&v, cols, 24);
            assert!(lines.iter().any(|l| l.contains("Keys")));
            assert!(lines
                .iter()
                .find(|l| l.contains("Keys"))
                .unwrap()
                .starts_with(' '));
            v.help = false;

            v.open_templates();
            let lines = render_lines(&v, cols, 24);
            assert!(lines.iter().any(|l| l.contains("Templates")));
            assert!(lines
                .iter()
                .find(|l| l.contains("Templates"))
                .unwrap()
                .starts_with(' '));
            v.palette = None;

            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("attach-new.toml");
            let mut nv = dialog_view(Some(&path));
            nv.width = cols;
            let lines = render_lines(&nv, cols, 28);
            assert!(lines.iter().any(|l| l.contains("New session")));
            assert!(lines
                .iter()
                .find(|l| l.contains("New session"))
                .unwrap()
                .starts_with(' '));

            v.open_past_prompt(TypedPrompt::new(
                vec!["Resume session with --no-sandbox".into()],
                tmgr_runner::attach::PrivAsk {
                    warnings: vec!["warning: no sandbox enabled".into()],
                    prompt: "Type no-sandbox to continue:".into(),
                    expect: "no-sandbox".into(),
                    mask: false,
                    cooldown: false,
                },
            ));
            let lines = render_lines(&v, cols, 24);
            assert!(lines.iter().any(|l| l.contains("Confirm")));
            assert!(lines
                .iter()
                .find(|l| l.contains("Confirm"))
                .unwrap()
                .starts_with(' '));
        }
    }

    #[test]
    fn desktop_120_col_layout_remains_side_by_side_unchanged() {
        let area = Rect::new(0, 0, 120, 30);
        let mut v = ViewState::new(sample_rows(), "local");
        v.width = 120;
        v.set_initial("s1");

        let lay = layout(area, &v);
        let sb = lay.sidebar.expect("desktop sidebar should be shown");
        assert_eq!(lay.panes.len(), 1);
        assert_eq!(sb.width + lay.panes[0].outer.width, 120);

        assert!(v.enter_sidebar(area));
        let edit = v.edit_sidebar(area, b"j\r");
        assert_eq!(edit, SidebarEdit::Select("s2".into()));
        assert!(layout(area, &v).sidebar.is_some());
        assert_eq!(v.focused_session(), Some("s2"));
    }

    #[test]
    fn narrow_navigation_preserves_saved_desktop_sidebar_preference() {
        for saved in [Some(false), Some(true)] {
            let narrow = Rect::new(0, 0, 50, 24);
            let wide = Rect::new(0, 0, 120, 30);
            let mut v = ViewState::new(sample_rows(), "local");
            v.width = 50;
            v.apply_prefs(&LayoutPrefs {
                sidebar: saved,
                sidebar_width: Some(40),
                ..LayoutPrefs::default()
            });
            v.set_initial("s1");

            assert!(layout(narrow, &v).sidebar.is_none());
            v.apply(Cmd::Sidebar);
            assert!(v.enter_sidebar(narrow));
            assert_eq!(v.edit_sidebar(narrow, b"j\r"), SidebarEdit::Select("s2".into()));
            assert!(layout(narrow, &v).sidebar.is_none());

            assert_eq!(v.prefs().sidebar, saved);
            v.set_width(120);
            assert_eq!(layout(wide, &v).sidebar.is_some(), saved.unwrap());
        }
    }

    #[test]
    fn resizing_across_narrow_breakpoint_reconciles_sidebar_and_focus() {
        let wide = Rect::new(0, 0, 120, 30);
        let narrow = Rect::new(0, 0, 50, 24);
        let mut v = ViewState::new(sample_rows(), "local");
        v.set_width(120);
        v.set_initial("s1");

        assert!(v.enter_sidebar(wide));
        assert!(v.sidebar_focus.is_some());
        v.set_width(50);
        assert!(!v.sidebar_shown());
        assert!(v.sidebar_focus.is_none());
        assert!(layout(narrow, &v).sidebar.is_none());

        v.apply(Cmd::Sidebar);
        assert!(v.enter_sidebar(narrow));
        assert!(v.sidebar_shown());
        v.sidebar = Some(false);
        v.set_width(120);
        assert!(!v.sidebar_shown());
        assert!(v.sidebar_focus.is_none());
        v.set_width(50);
        assert!(!v.sidebar_shown());
        assert!(layout(narrow, &v).sidebar.is_none());
    }
}
