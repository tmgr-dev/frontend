use super::attach_links::{
    followers, Dialer, Hub, LinkMsg, LinkState, SshDialer, StartReply, Target,
};
use super::remote_attach::age;
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tmgr_ipc::api::{limits, Snapshot};
use tmgr_ipc::proto::valid_session_id;
use tmgr_link::store::Paths;
use tmgr_runner::attach::{
    prefs_without_ids, AgentTitle, Cmd, Control, HostScope, LayoutPrefs, Machine, MachineState,
    RemoteFolderReply, RemoteFolderReq, ScrollText, SessionRow, ViewState,
};
use tmgr_runner::client::ScreenCache;
use tmgr_runner::sanitize::sanitize_text;

const SAY_EVERY: Duration = Duration::from_secs(5);
const QUEUE: usize = 256;

#[derive(Default)]
pub(super) struct Applied {
    pub dirty: bool,
    pub notice: Option<String>,
    pub changed: Option<String>,
    pub moved: Option<Moved>,
    pub folders: Option<Folders>,
}

pub(super) struct Moved {
    pub old: String,
    pub new: Option<String>,
    pub fork: bool,
}

pub(super) struct Folders {
    pub link: String,
    pub req: RemoteFolderReq,
    pub result: Result<RemoteFolderReply, String>,
}

fn said(link: &str, text: &str) -> String {
    let text = sanitize_text(text);
    if text.starts_with(link) {
        text.into_owned()
    } else {
        format!("{link}: {text}")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Sent {
    Local,
    Handled(Option<String>),
}

pub(super) struct Remote {
    hub: Option<Hub>,
    states: Vec<(String, LinkState)>,
    inputs: HashMap<String, bool>,
    sizes: HashMap<String, (u16, u16)>,
    said: HashMap<String, Instant>,
    over: HashSet<String>,
}

pub(super) fn machine_state(state: &LinkState) -> Option<MachineState> {
    Some(match state {
        LinkState::Connecting => MachineState::Connecting,
        LinkState::Online { latency_ms } => MachineState::Online {
            latency_ms: *latency_ms,
        },
        LinkState::Busy => MachineState::Busy,
        LinkState::Refused(why) => MachineState::Refused(why.clone()),
        LinkState::Offline => MachineState::Offline,
        LinkState::NoAccess => MachineState::NoAccess,
        LinkState::HostKeyChanged => MachineState::HostKeyChanged,
        LinkState::Removed => return None,
    })
}

pub(super) fn local_rows(rows: &[SessionRow]) -> Vec<SessionRow> {
    rows.iter()
        .filter(|r| valid_session_id(&r.id))
        .cloned()
        .collect()
}

pub(super) fn attention_session(target: Option<&str>) -> Option<&str> {
    target.filter(|id| valid_session_id(id))
}

pub(super) fn prefs_for_runner(prefs: LayoutPrefs) -> LayoutPrefs {
    prefs_without_ids(prefs, |id| !valid_session_id(id))
}

pub(super) type Sized = (String, u16, u16);

pub(super) fn split_sizes(panes: Vec<Sized>) -> (Vec<Sized>, Vec<Sized>) {
    panes.into_iter().partition(|p| valid_session_id(&p.0))
}

fn allows(cmd: Cmd) -> bool {
    matches!(
        cmd,
        Cmd::Detach
            | Cmd::NextSession
            | Cmd::PrevSession
            | Cmd::Split
            | Cmd::FocusOther
            | Cmd::FocusPrev
            | Cmd::Focus(_)
            | Cmd::Resize(_)
            | Cmd::Zoom
            | Cmd::Sidebar
            | Cmd::SidebarNarrower
            | Cmd::SidebarWider
            | Cmd::Group
            | Cmd::ScrollMode
            | Cmd::Help
            | Cmd::Picker
            | Cmd::Stop
            | Cmd::Palette
            | Cmd::NewSession
            | Cmd::NextTab
            | Cmd::PrevTab
            | Cmd::RenameTab
            | Cmd::CloseTab
            | Cmd::NeedsYou
            | Cmd::Broadcast
            | Cmd::BroadcastMark
            | Cmd::Prompts
            | Cmd::Layouts
            | Cmd::Filter
            | Cmd::Reconnect
            | Cmd::Search
            | Cmd::CopyMode
            | Cmd::Rename
            | Cmd::Remove
            | Cmd::Restart
            | Cmd::Fork
            | Cmd::Resume
            | Cmd::Templates
            | Cmd::Chat
            | Cmd::Permissions
    )
}

fn refused_why(cmd: Cmd, link: &str) -> String {
    match cmd {
        Cmd::SplitRight | Cmd::SplitDown => {
            format!(
                "a split opens a shell on this machine, not on {link}; use tmgr shell --on {link}"
            )
        }
        Cmd::ResumePast => {
            format!("past conversations are listed from this machine only, not {link}")
        }
        Cmd::Questions => format!("questions are read from local transcripts, not {link}"),
        Cmd::Subagents => format!("subagents are read from local transcripts, not {link}"),
        Cmd::OpenTask => format!("task links are not available for {link} sessions"),
        Cmd::Git => format!("git status reads this machine's folders, not {link}"),
        Cmd::Checkpoints => format!("checkpoints are read from this machine, not {link}"),
        Cmd::Summary => format!("summaries are read from local transcripts, not {link}"),
        Cmd::Export => format!("export reads local transcripts, not {link}"),
        Cmd::Notes => format!("notes are not kept for {link} sessions yet"),
        Cmd::Watch => format!("watch runs a command on this machine, not on {link}"),
        _ => format!("not available for {link} sessions"),
    }
}

pub(super) fn scroll_text(session: &str, snap: &Snapshot, prev: Option<&ScrollText>) -> ScrollText {
    let rows = usize::from(snap.rows);
    let cols = usize::from(snap.cols);
    let full = snap.scroll_max.saturating_add(rows);
    let keep = full.min(limits::MAX_TEXT_LINES as usize);
    let base = full - keep;
    let mut text = ScrollText {
        session: session.to_string(),
        lines: vec![String::new(); keep],
        cols,
        wrapped: vec![false; keep],
        scroll_max: snap.scroll_max,
        rows,
    };
    if let Some(p) =
        prev.filter(|p| p.session == session && p.cols == cols && p.scroll_max <= snap.scroll_max)
    {
        let old_base = (p.scroll_max + p.rows).saturating_sub(p.lines.len());
        for i in 0..keep {
            if let Some(j) = (base + i)
                .checked_sub(old_base)
                .filter(|j| *j < p.lines.len())
            {
                text.lines[i] = p.lines[j].clone();
                text.wrapped[i] = p.wrapped.get(j).copied().unwrap_or(false);
            }
        }
    }
    let top = snap.scroll_max.saturating_sub(snap.scroll_offset);
    for (i, line) in snap.lines.iter().take(rows).enumerate() {
        let Some(at) = (top + i).checked_sub(base).filter(|a| *a < keep) else {
            continue;
        };
        let raw: String = line.spans.iter().map(|s| s.t.as_str()).collect();
        text.lines[at] = sanitize_text(raw.trim_end()).into_owned();
        text.wrapped[at] = false;
    }
    text
}

fn link_of(id: &str) -> &str {
    id.split_once('/').map_or("linked", |(l, _)| l)
}

impl Remote {
    pub(super) fn off() -> Remote {
        Remote {
            hub: None,
            states: Vec::new(),
            inputs: HashMap::new(),
            sizes: HashMap::new(),
            said: HashMap::new(),
            over: HashSet::new(),
        }
    }

    pub(super) fn start(
        wrap: impl Fn(LinkMsg) -> bool + Send + 'static,
    ) -> (Remote, Option<String>) {
        let links = Paths::from_env().map(|p| followers(&p)).unwrap_or_default();
        if links.is_empty() {
            return (Remote::off(), None);
        }
        match SshDialer::new() {
            Ok(dialer) => (Remote::start_with(Arc::new(dialer), links, wrap), None),
            Err(e) => (
                Remote::off(),
                Some(format!(
                    "linked machines unavailable: {}",
                    sanitize_text(&e.message)
                )),
            ),
        }
    }

    pub(super) fn start_with(
        dialer: Arc<dyn Dialer>,
        links: Vec<String>,
        wrap: impl Fn(LinkMsg) -> bool + Send + 'static,
    ) -> Remote {
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let hub = Hub::start(dialer, links.clone(), tx);
        std::thread::spawn(move || {
            for msg in rx {
                if !wrap(msg) {
                    break;
                }
            }
        });
        Remote::with_hub(hub, &links)
    }

    pub(super) fn with_hub(hub: Hub, links: &[String]) -> Remote {
        let mut remote = Remote::off();
        remote.states = links
            .iter()
            .filter(|l| tmgr_link::grammar::link_name(l).is_ok())
            .map(|l| (l.clone(), LinkState::Connecting))
            .collect();
        remote.hub = Some(hub);
        remote
    }

    pub(super) fn shutdown(&mut self) {
        if let Some(hub) = self.hub.take() {
            hub.shutdown();
        }
    }

    pub(super) fn route<'a>(&self, id: &'a str) -> Target<'a> {
        match &self.hub {
            Some(hub) => hub.target_of(id),
            None if valid_session_id(id) => Target::Local(id),
            None => Target::Unknown,
        }
    }

    fn say(&mut self, key: String, text: String) -> Option<String> {
        let now = Instant::now();
        if self
            .said
            .get(&key)
            .is_some_and(|at| now.duration_since(*at) < SAY_EVERY)
        {
            return None;
        }
        self.said.insert(key, now);
        Some(text)
    }

    pub(super) fn merge(
        &self,
        view: &mut ViewState,
        local: Vec<SessionRow>,
    ) -> (Vec<SessionRow>, bool) {
        let Some(hub) = &self.hub else {
            return (local, false);
        };
        let mut rows = local;
        let mut remote = HashMap::new();
        let mut machines = Vec::new();
        let mut titles: HashMap<String, AgentTitle> = HashMap::new();
        for (link, state) in &self.states {
            let Some(state) = machine_state(state) else {
                continue;
            };
            machines.push(Machine {
                name: link.clone(),
                state,
            });
            for row in hub.rows(link) {
                remote.insert(row.id.clone(), link.clone());
                rows.push(row);
            }
            titles.extend(hub.titles(link));
        }
        let mut changed = view.machines != machines || view.remote != remote;
        for id in remote.keys() {
            match titles.remove(id) {
                Some(t) if view.titles.get(id) != Some(&t) => {
                    view.titles.insert(id.clone(), t);
                    changed = true;
                }
                None => changed |= view.titles.remove(id).is_some(),
                _ => {}
            }
        }
        view.machines = machines;
        view.remote = remote;
        (rows, changed)
    }

    pub(super) fn sync(&self, view: &mut ViewState, cache: &mut ScreenCache, area: Rect) -> bool {
        let (rows, meta) = self.merge(view, local_rows(&view.sessions));
        if rows == view.sessions {
            return meta;
        }
        for old in &view.sessions {
            if !rows.iter().any(|r| r.id == old.id) {
                cache.remove(&old.id);
            }
        }
        view.sessions_changed(area, rows);
        true
    }

    pub(super) fn on_link(
        &mut self,
        msg: LinkMsg,
        view: &mut ViewState,
        cache: &mut ScreenCache,
        area: Rect,
    ) -> Applied {
        let mut fx = Applied::default();
        match msg {
            LinkMsg::State { link, state } => {
                let Some((_, slot)) = self.states.iter_mut().find(|(l, _)| *l == link) else {
                    return fx;
                };
                *slot = state;
                fx.dirty = self.sync(view, cache, area);
                self.drop_stale_confirm(view, &mut fx);
            }
            LinkMsg::Runs { link, runs } => {
                if self.states.iter().any(|(l, _)| *l == link) {
                    let prefix = format!("{link}/");
                    let listed = |id: &str| {
                        id.strip_prefix(&prefix)
                            .is_none_or(|run| runs.iter().any(|r| r.id == run))
                    };
                    self.inputs.retain(|id, _| listed(id));
                    self.sizes.retain(|id, _| listed(id));
                    fx.dirty = self.sync(view, cache, area);
                    self.drop_stale_confirm(view, &mut fx);
                }
            }
            LinkMsg::Opened { id, input } => {
                if matches!(self.route(&id), Target::Remote { .. }) {
                    self.inputs.insert(id, input);
                    fx.dirty = true;
                }
            }
            LinkMsg::Screen(push, _permit) => {
                if !matches!(self.route(&push.session), Target::Remote { .. }) {
                    return fx;
                }
                fx.changed = cache.apply_push(*push);
                fx.dirty = fx.changed.is_some();
            }
            LinkMsg::Event(ev, _permit) => {
                if !matches!(self.route(&ev.session), Target::Remote { .. }) {
                    return fx;
                }
                if let Some(row) = view.sessions.iter_mut().find(|r| r.id == ev.session) {
                    row.age = age(ev.state.since_ms);
                    row.state = ev.state;
                    fx.dirty = true;
                }
            }
            LinkMsg::Notice { link, id, text } => {
                let source = id
                    .and_then(|id| view.sessions.iter().find(|r| r.id == id))
                    .map_or_else(
                        || link.clone(),
                        |r| format!("{link}/{}", sanitize_text(&r.name)),
                    );
                fx.notice = Some(format!("{source}: {}", sanitize_text(&text)));
            }
            LinkMsg::StreamClosed { id, why, reopen } => {
                self.inputs.remove(&id);
                self.sizes.remove(&id);
                if !reopen {
                    let why = sanitize_text(&why);
                    let link = link_of(&id);
                    let own = why
                        .strip_prefix(link)
                        .is_some_and(|rest| rest.starts_with(": ") || rest.starts_with(' '));
                    fx.notice = Some(if own {
                        why.into_owned()
                    } else {
                        format!("{link}: {why}")
                    });
                }
            }
            LinkMsg::Renamed { id, name, result } => {
                let link = link_of(&id).to_string();
                fx.notice = Some(match result {
                    Ok(()) => {
                        view.rename_done(&id, &name);
                        fx.dirty = true;
                        format!("renamed to {} on {link}", sanitize_text(&name))
                    }
                    Err(e) => format!("{link}: {}", sanitize_text(&e)),
                });
            }
            LinkMsg::Pasted { id, result } => {
                let link = link_of(&id).to_string();
                fx.notice = Some(match result {
                    Ok(()) => format!("pasted the image into {link}"),
                    Err(e) => format!("{link}: {}", sanitize_text(&e)),
                });
            }
            LinkMsg::Removed { id, result } => {
                let link = link_of(&id).to_string();
                fx.notice = Some(match result {
                    Ok(()) => format!("removed from {link}"),
                    Err(e) => said(&link, &e),
                });
            }
            LinkMsg::Resumed {
                id,
                restart,
                result,
            } => {
                let link = link_of(&id).to_string();
                let name = view
                    .sessions
                    .iter()
                    .find(|r| r.id == id)
                    .map_or_else(|| id.clone(), |r| sanitize_text(&r.name).into_owned());
                let verb = if restart { "restarted" } else { "resumed" };
                fx.notice = Some(match &result {
                    Ok(_) => format!("{verb} {name} on {link}"),
                    Err(e) => said(&link, e),
                });
                fx.moved = Some(Moved {
                    old: id,
                    new: result.ok(),
                    fork: false,
                });
            }
            LinkMsg::Forked { id, result } => {
                let link = link_of(&id).to_string();
                fx.notice = Some(match &result {
                    Ok(_) => format!("forked on {link}"),
                    Err(e) => said(&link, e),
                });
                fx.moved = Some(Moved {
                    old: id,
                    new: result.ok(),
                    fork: true,
                });
            }
            LinkMsg::Folders { link, req, result } => {
                fx.folders = Some(Folders { link, req, result });
            }
            LinkMsg::Halted { id, result } => {
                let link = link_of(&id).to_string();
                let name = view
                    .sessions
                    .iter()
                    .find(|r| r.id == id)
                    .map_or_else(|| id.clone(), |r| r.name.clone());
                fx.notice = Some(match result {
                    Ok(()) => format!("stopped {} on {link}", sanitize_text(&name)),
                    Err(e) => format!("{link}: {}", sanitize_text(&e)),
                });
            }
        }
        fx
    }

    fn drop_stale_confirm(&self, view: &mut ViewState, fx: &mut Applied) {
        let Some(c) = view.confirm.as_ref() else {
            return;
        };
        let Some((link, _)) = c.session.split_once('/') else {
            return;
        };
        let up = self
            .states
            .iter()
            .any(|(l, s)| l == link && !matches!(s, LinkState::Removed | LinkState::NoAccess));
        if up && view.sessions.iter().any(|r| r.id == c.session) {
            return;
        }
        fx.notice = Some(format!("{} is gone", sanitize_text(&c.name)));
        fx.dirty = true;
        view.confirm = None;
    }

    pub(super) fn send(&mut self, id: &str, data: &[u8]) -> Sent {
        match self.route(id) {
            Target::Local(_) => Sent::Local,
            Target::Remote { link, .. } => {
                let Some(hub) = &self.hub else {
                    return Sent::Handled(None);
                };
                let note = match hub.input(id, data) {
                    Ok(()) => return Sent::Handled(None),
                    Err("read-only on this machine") => format!("read-only on {link}"),
                    Err("not attached" | "not attached yet") => format!("not connected to {link}"),
                    Err(e) => format!("{link}: {e}"),
                };
                Sent::Handled(self.say(format!("input:{link}"), note))
            }
            Target::Unknown => Sent::Handled(self.say(
                "input:gone".into(),
                "that session is no longer available".into(),
            )),
        }
    }

    pub(super) fn stop(&self, id: &str) -> Option<Option<String>> {
        match self.route(id) {
            Target::Local(_) => None,
            Target::Remote { link, run } => Some(
                self.hub
                    .as_ref()
                    .and_then(|h| h.halt(&link, &run).err())
                    .map(|e| format!("{link}: {e}")),
            ),
            Target::Unknown => Some(Some("that session is no longer available".into())),
        }
    }

    pub(super) fn rename(&self, id: &str, name: &str) -> Option<Option<String>> {
        match self.route(id) {
            Target::Local(_) => None,
            Target::Remote { link, run } => Some(
                self.hub
                    .as_ref()
                    .and_then(|h| h.rename(&link, &run, name).err())
                    .map(|e| format!("{link}: {e}")),
            ),
            Target::Unknown => Some(Some("that session is no longer available".into())),
        }
    }

    pub(super) fn remove(&self, id: &str) -> Option<Option<String>> {
        match self.route(id) {
            Target::Local(_) => None,
            Target::Remote { link, run } => Some(
                self.hub
                    .as_ref()
                    .and_then(|h| h.remove(&link, &run).err())
                    .map(|e| format!("{link}: {e}")),
            ),
            Target::Unknown => Some(Some("that session is no longer available".into())),
        }
    }

    pub(super) fn resume(
        &self,
        id: &str,
        restart: bool,
        size: (u16, u16),
    ) -> Option<Option<String>> {
        match self.route(id) {
            Target::Local(_) => None,
            Target::Remote { link, run } => Some(
                self.hub
                    .as_ref()
                    .and_then(|h| h.resume(&link, &run, restart, size).err())
                    .map(|e| format!("{link}: {e}")),
            ),
            Target::Unknown => Some(Some("that session is no longer available".into())),
        }
    }

    pub(super) fn fork(&self, id: &str) -> Option<Option<String>> {
        match self.route(id) {
            Target::Local(_) => None,
            Target::Remote { link, run } => Some(
                self.hub
                    .as_ref()
                    .and_then(|h| h.fork(&link, &run).err())
                    .map(|e| format!("{link}: {e}")),
            ),
            Target::Unknown => Some(Some("that session is no longer available".into())),
        }
    }

    pub(super) fn folders(&self, link: &str, req: RemoteFolderReq) -> Option<String> {
        match &self.hub {
            Some(hub) => hub.folders(link, req).err().map(|e| format!("{link}: {e}")),
            None => Some("no linked machines (tmgr link)".into()),
        }
    }

    pub(super) fn paste_image(
        &mut self,
        id: &str,
        image: Vec<u8>,
        bracketed: bool,
    ) -> Option<String> {
        let Target::Remote { link, run } = self.route(id) else {
            return None;
        };
        if self.inputs.get(id) != Some(&true) {
            return self.say(format!("input:{link}"), format!("read-only on {link}"));
        }
        if image.len() > tmgr_link::paste::MAX_IMAGE {
            return Some("the image is larger than 10 MB".into());
        }
        if tmgr_link::paste::image_ext(&image).is_none() {
            return Some("the clipboard image is not a PNG, JPEG, GIF or WebP".into());
        }
        match self
            .hub
            .as_ref()
            .map(|h| h.paste_image(&link, &run, image, bracketed))
        {
            Some(Err(e)) => Some(format!("{link}: {e}")),
            _ => Some(format!("sending the image to {link}")),
        }
    }

    pub(super) fn scroll(&self, id: &str, offset: u32) -> bool {
        match self.route(id) {
            Target::Local(_) => false,
            Target::Remote { .. } => {
                if let Some(hub) = &self.hub {
                    hub.scroll(id, offset);
                }
                true
            }
            Target::Unknown => true,
        }
    }

    pub(super) fn link_of_id(&self, id: &str) -> Option<String> {
        match self.route(id) {
            Target::Remote { link, .. } => Some(link),
            _ => None,
        }
    }

    pub(super) fn input_allowed(&self, id: &str) -> Option<bool> {
        self.inputs.get(id).copied()
    }

    pub(super) fn scopes(&self) -> HashMap<String, HostScope> {
        let Some(hub) = &self.hub else {
            return HashMap::new();
        };
        self.states
            .iter()
            .filter_map(|(link, _)| {
                let s = hub.scope(link)?;
                Some((
                    link.clone(),
                    HostScope {
                        repos: s.repos,
                        agents: s.agents,
                        remote_control: s.remote_control,
                        allow_bypass: s.allow_bypass,
                        allow_no_sandbox: s.allow_no_sandbox,
                        supports_permission_cards: s.supports_permission_cards,
                        supports_checkpoints: s.supports_checkpoints,
                    },
                ))
            })
            .collect()
    }

    pub(super) fn start_run(
        &self,
        link: &str,
        params: serde_json::Value,
    ) -> mpsc::Receiver<StartReply> {
        match &self.hub {
            Some(hub) => hub.start_run(link, params),
            None => {
                let (tx, rx) = mpsc::channel();
                let _ = tx.send(Err("no linked machines (tmgr link)".into()));
                rx
            }
        }
    }

    pub(super) fn row(&self, id: &str) -> Option<SessionRow> {
        let link = self.link_of_id(id)?;
        self.hub
            .as_ref()?
            .rows(&link)
            .into_iter()
            .find(|r| r.id == id)
    }

    pub(super) fn is_remote(&self, id: &str) -> bool {
        matches!(self.route(id), Target::Remote { .. })
    }

    pub(super) fn reconnect(&self) -> String {
        match &self.hub {
            Some(hub) => {
                hub.retry_all();
                "reconnecting linked machines".into()
            }
            None => "no linked machines (tmgr link)".into(),
        }
    }

    pub(super) fn control_gate(&self, id: &str, ctl: Control) -> Option<String> {
        match self.route(id) {
            Target::Local(_) => None,
            Target::Remote { .. } => match ctl {
                Control::Stop
                | Control::Interrupt
                | Control::Resume
                | Control::Close
                | Control::Restart
                | Control::Fork => None,
            },
            Target::Unknown => Some("that session is no longer available".into()),
        }
    }

    pub(super) fn cmd_gate(&self, cmd: Cmd, focused: Option<&str>) -> Option<String> {
        let id = focused?;
        let link = match self.route(id) {
            Target::Local(_) => return None,
            Target::Remote { link, .. } => link,
            Target::Unknown if id.contains('/') => link_of(id).to_string(),
            Target::Unknown => return None,
        };
        if allows(cmd) {
            None
        } else {
            Some(refused_why(cmd, &link))
        }
    }

    pub(super) fn tick(&mut self, panes: &[Sized]) -> Vec<String> {
        let Some(hub) = &self.hub else {
            return Vec::new();
        };
        let mut notes = Vec::new();
        let visible: Vec<String> = panes
            .iter()
            .filter(|p| matches!(hub.target_of(&p.0), Target::Remote { .. }))
            .map(|p| p.0.clone())
            .collect();
        let wants = hub.want_streams(&visible);
        for id in &wants.close {
            hub.close(id);
            self.inputs.remove(id);
            self.sizes.remove(id);
        }
        for (id, link, run) in &wants.open {
            let Some(&(_, cols, rows)) = panes.iter().find(|p| p.0 == *id) else {
                continue;
            };
            match hub.open(id, link, run, cols, rows) {
                Ok(()) => {
                    self.sizes.insert(id.clone(), (cols, rows));
                }
                Err("the machine is not online" | "try again in a moment") => {}
                Err(e) => notes.push(format!("{link}: {e}")),
            }
        }
        let over: HashSet<String> = wants.over_budget.iter().cloned().collect();
        for id in &over {
            if !self.over.contains(id) {
                notes.push(format!("too many remote panes on {}", link_of(id)));
            }
        }
        self.over = over;
        for (id, cols, rows) in panes {
            if self.inputs.get(id) == Some(&true) && self.sizes.get(id) != Some(&(*cols, *rows)) {
                hub.resize(id, *cols, *rows);
                self.sizes.insert(id.clone(), (*cols, *rows));
            }
        }
        notes
            .into_iter()
            .filter_map(|n| self.say(format!("tick:{n}"), n))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::attach_links::tests::{
        fast, hello_with, push, state, Fake, FakeDialer, A, B, C, LOCAL, NEW, PARITY_METHODS,
    };
    use super::super::attach_links::REFUSED_AUDIT;
    use super::super::attach_links::{DialErr, Permit};
    use super::*;
    use serde_json::json;
    use std::sync::mpsc::Receiver;
    use tmgr_core::error::Kind;
    use tmgr_ipc::api::{Attr, Color, Line, Snapshot, Span};
    use tmgr_ipc::api::{EventMsg, StateKind};
    use tmgr_ipc::proto::ServerMsg;
    use tmgr_link::attach::{encode_event, encode_screen, Outgoing};
    use tmgr_runner::attach::{Confirm, LayoutPrefs, Node, TabPrefs};
    use tmgr_runner::attach::{Finish, Gran, MouseSel};

    const AREA: Rect = Rect {
        x: 0,
        y: 0,
        width: 120,
        height: 30,
    };

    fn row(id: &str) -> SessionRow {
        SessionRow {
            id: id.into(),
            name: format!("name {id}"),
            state: state(StateKind::Working),
            age: "1m".into(),
            you: None,
            esc: false,
            resumed_from: None,
        }
    }

    struct Rig {
        fake: Arc<Fake>,
        remote: Remote,
        rx: Receiver<LinkMsg>,
        view: ViewState,
        cache: ScreenCache,
        notes: Vec<String>,
        panes: Vec<Sized>,
        moved: Vec<Moved>,
        folders: Vec<Folders>,
    }

    fn rig(links: &[&str], setup: impl FnOnce(&Fake)) -> Rig {
        let fake = Arc::new(Fake::default());
        setup(&fake);
        let (tx, rx) = mpsc::sync_channel(512);
        let names: Vec<String> = links.iter().map(|l| l.to_string()).collect();
        let hub = Hub::start_with(
            Arc::new(FakeDialer(Arc::clone(&fake))),
            names.clone(),
            tx,
            fast(),
        );
        let mut view = ViewState::new(vec![row(LOCAL)], "test");
        view.width = 120;
        Rig {
            fake,
            remote: Remote::with_hub(hub, &names),
            rx,
            view,
            cache: ScreenCache::new(),
            notes: Vec::new(),
            panes: Vec::new(),
            moved: Vec::new(),
            folders: Vec::new(),
        }
    }

    impl Rig {
        fn apply(&mut self, msg: LinkMsg) {
            let fx = self
                .remote
                .on_link(msg, &mut self.view, &mut self.cache, AREA);
            self.notes.extend(fx.notice);
            self.moved.extend(fx.moved);
            self.folders.extend(fx.folders);
        }

        fn until(&mut self, what: &str, mut ok: impl FnMut(&mut Rig) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if ok(self) {
                    return;
                }
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                if let Ok(msg) = self.rx.recv_timeout(Duration::from_millis(10)) {
                    self.apply(msg);
                }
            }
        }

        fn settle(&mut self, wait: Duration) {
            let end = Instant::now() + wait;
            while Instant::now() < end {
                if let Ok(msg) = self.rx.recv_timeout(Duration::from_millis(10)) {
                    self.apply(msg);
                }
            }
        }

        fn rows(&mut self, n: usize) {
            self.until("rows", |r| r.view.sessions.len() == n);
        }

        fn pane(&mut self, link: &str, run: &str) -> String {
            let id = format!("{link}/{run}");
            self.panes.push((id.clone(), 80, 24));
            self.until("pane open", |r| {
                let panes = r.panes.clone();
                r.remote.tick(&panes);
                r.remote.inputs.contains_key(&id)
            });
            id
        }

        fn written(&self, link: &str, run: &str) -> Vec<Outgoing> {
            self.fake.written(link, run)
        }

        fn typed(&self, link: &str, run: &str) -> Vec<Outgoing> {
            self.written(link, run)
                .into_iter()
                .filter(|o| matches!(o, Outgoing::Input(_)))
                .collect()
        }
    }

    fn mstate(view: &ViewState, name: &str) -> Option<MachineState> {
        view.machines
            .iter()
            .find(|m| m.name == name)
            .map(|m| m.state.clone())
    }

    fn two_links(f: &Fake) {
        f.set_runs("spark", &[A, B]);
        f.set_runs("lab", &[C]);
        f.with("spark", |l| l.input = true);
        f.with("lab", |l| l.input = true);
    }

    #[test]
    fn a_refused_link_maps_to_a_refused_machine_with_its_reason() {
        assert_eq!(
            machine_state(&LinkState::Refused(REFUSED_AUDIT.into())),
            Some(MachineState::Refused(REFUSED_AUDIT.into()))
        );
    }

    #[test]
    fn the_merged_list_is_namespaced_and_a_down_machine_keeps_its_rows_greyed() {
        let mut r = rig(&["spark", "lab"], two_links);
        r.rows(4);
        r.until("online", |r| {
            r.view
                .machines
                .iter()
                .all(|m| matches!(m.state, MachineState::Online { .. }))
                && r.view.machines.len() == 2
        });
        let mut ids: Vec<&str> = r.view.sessions.iter().map(|s| s.id.as_str()).collect();
        ids.sort_unstable();
        let want = [
            format!("lab/{C}"),
            LOCAL.to_string(),
            format!("spark/{A}"),
            format!("spark/{B}"),
        ];
        assert_eq!(ids, want.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(r.view.machine_of(&format!("spark/{A}")), Some("spark"));
        assert_eq!(r.view.machine_of(LOCAL), None);
        r.fake.with("lab", |l| l.list_err = Some(Kind::Link));
        r.until("lab offline", |r| {
            mstate(&r.view, "lab") == Some(MachineState::Offline)
        });
        assert!(r.view.machine_dimmed("lab"));
        assert!(!r.view.machine_dimmed("spark"));
        assert_eq!(r.view.sessions.len(), 4);
    }

    fn set_title(r: &Rig, run: &str, title: Option<&str>, auto: bool) {
        r.fake.with("spark", |l| {
            let item = l.runs.iter_mut().find(|v| v["id"] == run).unwrap();
            match title {
                Some(t) => {
                    item["title"] = serde_json::json!(t);
                    item["title_auto"] = serde_json::json!(auto);
                }
                None => {
                    item.as_object_mut().unwrap().remove("title");
                    item.as_object_mut().unwrap().remove("title_auto");
                }
            }
        });
    }

    fn remote_title(r: &Rig, run: &str) -> Option<(String, bool)> {
        let id = format!("spark/{run}");
        let row = r.view.sessions.iter().find(|s| s.id == id)?;
        r.view.agent_title(row).map(|t| (t.text.clone(), t.auto))
    }

    #[test]
    fn a_remote_title_shows_like_a_local_one_follows_changes_and_clears() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A, B]);
            f.with("spark", |l| {
                l.runs[0]["title"] = serde_json::json!("Fix the login\u{1b}[31m bug");
                l.runs[0]["title_auto"] = serde_json::json!(true);
            });
        });
        r.until("title", |r| remote_title(r, A).is_some());
        let (text, auto) = remote_title(&r, A).unwrap();
        assert!(auto && !text.contains('\u{1b}'), "{text:?}");
        assert!(text.starts_with("Fix the login"));
        assert_eq!(remote_title(&r, B), None);
        assert!(r.view.agent_title(&r.view.sessions[0]).is_none());
        set_title(&r, A, Some("Mine"), false);
        r.until("changed", |r| {
            remote_title(r, A) == Some(("Mine".into(), false))
        });
        set_title(&r, A, None, false);
        r.until("cleared", |r| {
            r.view.sessions.len() == 3 && remote_title(r, A).is_none()
        });
        assert!(r.view.titles.is_empty());
    }

    #[test]
    fn a_follower_without_titles_leaves_default_names_and_a_long_title_is_capped() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        r.settle(Duration::from_millis(100));
        assert_eq!(remote_title(&r, A), None);
        set_title(&r, A, Some(&"y".repeat(500)), true);
        r.until("capped", |r| remote_title(r, A).is_some());
        assert_eq!(remote_title(&r, A).unwrap().0.chars().count(), 64);
        set_title(&r, A, Some("   "), true);
        r.until("blank dropped", |r| remote_title(r, A).is_none());
    }

    #[test]
    fn remote_input_reaches_only_that_links_stream_and_local_input_stays_local() {
        let mut r = rig(&["spark", "lab"], |f| {
            f.set_runs("spark", &[A]);
            f.set_runs("lab", &[A]);
            f.with("spark", |l| l.input = true);
            f.with("lab", |l| l.input = true);
        });
        r.rows(3);
        let id = r.pane("spark", A);
        r.pane("lab", A);
        assert_eq!(r.remote.send(&id, b"hi"), Sent::Handled(None));
        r.until("input written", |r| !r.typed("spark", A).is_empty());
        assert_eq!(r.typed("spark", A), vec![Outgoing::Input("hi".into())]);
        r.settle(Duration::from_millis(100));
        assert!(r.typed("lab", A).is_empty());
        assert_eq!(r.remote.send(LOCAL, b"x"), Sent::Local);
        r.settle(Duration::from_millis(100));
        assert_eq!(r.typed("spark", A).len(), 1);
        assert!(r.typed("lab", A).is_empty());
    }

    #[test]
    fn a_prompt_bytes_reach_a_writable_stream_and_a_read_only_one_is_known_before_pasting() {
        let mut r = rig(&["spark", "lab"], |f| {
            f.set_runs("spark", &[A]);
            f.set_runs("lab", &[A]);
            f.with("spark", |l| l.input = true);
        });
        r.rows(3);
        let id = format!("spark/{A}");
        assert_eq!(r.remote.input_allowed(&id), None);
        let writable = r.pane("spark", A);
        let read_only = r.pane("lab", A);
        assert_eq!(r.remote.input_allowed(&writable), Some(true));
        assert_eq!(r.remote.input_allowed(&read_only), Some(false));
        assert_eq!(r.remote.link_of_id(&writable).as_deref(), Some("spark"));
        assert_eq!(r.remote.link_of_id(LOCAL), None);
        let bytes = tmgr_runner::attach::paste_bytes("Work on TM-1: x", true);
        assert_eq!(r.remote.send(&writable, &bytes), Sent::Handled(None));
        r.until("prompt written", |r| !r.typed("spark", A).is_empty());
        let typed = r.typed("spark", A);
        let Outgoing::Input(text) = &typed[0] else {
            panic!("not input");
        };
        assert!(text.contains("Work on TM-1: x") && text.starts_with("\x1b[200~"));
        r.settle(Duration::from_millis(100));
        assert!(r.typed("lab", A).is_empty());
    }

    #[test]
    fn a_started_run_gets_its_row_at_once_and_routes_to_its_machine() {
        let mut r = rig(&["spark"], |f| {
            f.with("spark", |l| {
                l.start = Some(Ok(crate::cmd::runner::attach_links::tests::run_json(B)))
            });
        });
        r.until("online", |r| {
            matches!(mstate(&r.view, "spark"), Some(MachineState::Online { .. }))
        });
        let run = r
            .remote
            .start_run("spark", json!({"agent": "codex"}))
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let id = format!("spark/{}", run.id);
        assert!(r.remote.row(&id).is_some());
        let area = AREA;
        r.remote.sync(&mut r.view, &mut r.cache, area);
        assert!(r.view.sessions.iter().any(|s| s.id == id));
        assert!(r.remote.is_remote(&id));
        let refused = r
            .remote
            .start_run("lab", json!({"agent": "codex"}))
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(refused.is_err());
    }

    #[test]
    fn mixed_peers_each_take_their_own_route() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| l.input = true);
        });
        r.rows(2);
        let id = r.pane("spark", A);
        let routes: Vec<Sent> = [LOCAL, id.as_str(), LOCAL]
            .iter()
            .map(|p| r.remote.send(p, b"y"))
            .collect();
        assert_eq!(routes, vec![Sent::Local, Sent::Handled(None), Sent::Local]);
        r.until("remote got it once", |r| r.typed("spark", A).len() == 1);
    }

    #[test]
    fn stopping_a_remote_run_halts_it_on_the_right_link_only() {
        let mut r = rig(&["spark", "lab"], |f| {
            f.set_runs("spark", &[A]);
            f.set_runs("lab", &[A]);
        });
        r.rows(3);
        assert_eq!(r.remote.stop(&format!("lab/{A}")), Some(None));
        r.until("halt", |r| !r.fake.calls("lab", "runs.halt").is_empty());
        assert_eq!(r.fake.calls("lab", "runs.halt")[0]["run"], A);
        r.until("notice", |r| {
            r.notes.iter().any(|n| n.starts_with("stopped"))
        });
        assert!(r.fake.calls("spark", "runs.halt").is_empty());
        assert!(r.notes.iter().any(|n| n.ends_with("on lab")));
        assert_eq!(r.remote.stop(LOCAL), None);
    }

    #[test]
    fn unknown_ids_and_unlinked_machines_are_refused_and_nothing_is_sent() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| l.input = true);
        });
        r.rows(2);
        r.pane("spark", A);
        for bad in [
            format!("ghost/{A}"),
            format!("spark/{B}"),
            format!("spark/../{A}"),
            "garbage".to_string(),
            String::new(),
        ] {
            assert!(
                matches!(r.remote.send(&bad, b"z"), Sent::Handled(_)),
                "{bad:?}"
            );
            assert!(r.remote.stop(&bad).is_some_and(|n| n.is_some()), "{bad:?}");
            assert!(r.remote.control_gate(&bad, Control::Stop).is_some());
            assert!(r.remote.scroll(&bad, 3));
        }
        r.fake.with("spark", |l| {
            l.dial.push_back(Err(DialErr::Removed));
            l.list_err = Some(Kind::Link);
        });
        r.until("unlinked", |r| r.view.machines.is_empty());
        assert_eq!(r.view.sessions.len(), 1);
        let gone = format!("spark/{A}");
        assert!(matches!(r.remote.send(&gone, b"z"), Sent::Handled(_)));
        assert!(r.remote.stop(&gone).is_some_and(|n| n.is_some()));
        r.settle(Duration::from_millis(100));
        assert!(r.fake.calls("spark", "runs.halt").is_empty());
        assert!(r.typed("spark", A).is_empty());
    }

    #[test]
    fn a_read_only_run_gets_a_rate_limited_notice_and_no_input() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        let id = r.pane("spark", A);
        assert_eq!(
            r.remote.send(&id, b"hi"),
            Sent::Handled(Some("read-only on spark".into()))
        );
        assert_eq!(r.remote.send(&id, b"hi"), Sent::Handled(None));
        r.settle(Duration::from_millis(100));
        assert!(r.typed("spark", A).is_empty());
    }

    #[test]
    fn input_before_the_stream_is_up_says_not_connected() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        assert_eq!(
            r.remote.send(&format!("spark/{A}"), b"hi"),
            Sent::Handled(Some("not connected to spark".into()))
        );
    }

    #[test]
    fn a_forbidden_halt_shows_the_followers_answer() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| l.halt_err = Some(Kind::Forbidden));
        });
        r.rows(2);
        assert_eq!(r.remote.stop(&format!("spark/{A}")), Some(None));
        r.until("refusal", |r| {
            r.notes
                .iter()
                .any(|n| n.starts_with("spark:") && n.contains("scripted failure"))
        });
        assert!(!r.notes.iter().any(|n| n.starts_with("stopped")));
    }

    #[test]
    fn renaming_a_remote_session_goes_over_the_link_and_updates_the_row() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        let id = format!("spark/{A}");
        assert_eq!(r.remote.rename(&id, "web"), Some(None));
        r.until("renamed", |r| {
            r.notes.iter().any(|n| n.starts_with("renamed to web"))
        });
        assert_eq!(
            r.fake.calls("spark", "runs.rename"),
            vec![json!({"run": A, "name": "web"})]
        );
        assert_eq!(
            r.view.sessions.iter().find(|s| s.id == id).unwrap().name,
            "web"
        );
        assert_eq!(r.remote.rename(LOCAL, "web"), None);
        assert!(matches!(r.remote.rename("ghost/s_x", "web"), Some(Some(_))));
    }

    #[test]
    fn a_refused_remote_rename_shows_the_followers_answer_and_keeps_the_name() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| l.act_err = Some(Kind::Forbidden));
        });
        r.rows(2);
        let id = format!("spark/{A}");
        let before = r
            .view
            .sessions
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .name
            .clone();
        assert_eq!(r.remote.rename(&id, "web"), Some(None));
        r.until("refusal", |r| {
            r.notes
                .iter()
                .any(|n| n.starts_with("spark:") && n.contains("scripted failure"))
        });
        assert_eq!(
            r.view.sessions.iter().find(|s| s.id == id).unwrap().name,
            before
        );
    }

    fn png(n: usize) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
        v.resize(n, 9);
        v
    }

    fn decoded(calls: &[serde_json::Value]) -> Vec<u8> {
        use base64::Engine;
        calls
            .iter()
            .flat_map(|c| {
                base64::engine::general_purpose::STANDARD
                    .decode(c["data"].as_str().unwrap())
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn a_clipboard_image_goes_over_the_link_in_chunks_to_the_focused_remote_pane() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| l.input = true);
        });
        r.rows(2);
        let id = r.pane("spark", A);
        let img = png(600_000);
        let note = r.remote.paste_image(&id, img.clone(), true).unwrap();
        assert_eq!(note, "sending the image to spark");
        r.until("pasted", |r| {
            r.notes.iter().any(|n| n.starts_with("pasted the image"))
        });
        let calls = r.fake.calls("spark", "runs.paste_image");
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|c| c["run"] == A && c["total"] == 600_000));
        assert_eq!(calls[0]["offset"], 0);
        assert_eq!(calls[1]["offset"], 512 * 1024);
        assert_eq!(calls[0]["bracketed"], true);
        assert_eq!(decoded(&calls), img);
        assert_eq!(r.remote.paste_image(LOCAL, png(10), true), None);
    }

    #[test]
    fn an_image_that_is_too_big_not_an_image_or_for_a_read_only_pane_is_never_sent() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        let id = r.pane("spark", A);
        assert_eq!(
            r.remote.paste_image(&id, png(100), false),
            Some("read-only on spark".into())
        );
        r.fake.with("spark", |l| l.input = true);
        let mut w = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| l.input = true);
        });
        w.rows(2);
        let id = w.pane("spark", A);
        assert_eq!(
            w.remote
                .paste_image(&id, png(10 * 1024 * 1024 + 1), false)
                .unwrap(),
            "the image is larger than 10 MB"
        );
        assert!(w
            .remote
            .paste_image(&id, b"#!/bin/sh\nrm -rf ~\n".to_vec(), false)
            .unwrap()
            .contains("not a PNG"));
        w.settle(Duration::from_millis(150));
        assert!(w.fake.calls("spark", "runs.paste_image").is_empty());
        assert!(r.fake.calls("spark", "runs.paste_image").is_empty());
    }

    #[test]
    fn a_follower_refusing_the_image_shows_its_answer() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| {
                l.input = true;
                l.act_err = Some(Kind::Forbidden);
            });
        });
        r.rows(2);
        let id = r.pane("spark", A);
        r.remote.paste_image(&id, png(100), false);
        r.until("refusal", |r| {
            r.notes
                .iter()
                .any(|n| n.starts_with("spark:") && n.contains("scripted failure"))
        });
    }

    #[test]
    fn a_stream_lost_while_the_link_flaps_is_opened_again_after_it_is_back() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| l.input = true);
        });
        r.rows(2);
        let id = r.pane("spark", A);
        r.fake.hang_up("spark", A);
        r.until("closed", |r| !r.remote.inputs.contains_key(&id));
        r.fake.with("spark", |l| l.list_err = Some(Kind::Link));
        r.until("offline", |r| {
            mstate(&r.view, "spark") == Some(MachineState::Offline)
        });
        r.fake.with("spark", |l| l.list_err = None);
        r.until("online", |r| {
            matches!(mstate(&r.view, "spark"), Some(MachineState::Online { .. }))
        });
        r.pane("spark", A);
        assert!(r.remote.inputs[&id]);
    }

    #[test]
    fn panes_over_the_budget_say_so_once_and_a_resize_goes_to_the_stream() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A, B, C]);
            f.with("spark", |l| l.input = true);
        });
        r.rows(4);
        let (a, b) = (r.pane("spark", A), r.pane("spark", B));
        let c = format!("spark/{C}");
        let panes = [
            (a.clone(), 80, 24),
            (b.clone(), 80, 24),
            (c.clone(), 80, 24),
        ];
        let first = r.remote.tick(&panes);
        assert_eq!(first, vec!["too many remote panes on spark".to_string()]);
        assert!(r.remote.tick(&panes).is_empty());
        r.remote.tick(&[(a.clone(), 100, 30), (b.clone(), 80, 24)]);
        r.until("resize", |r| {
            r.written("spark", A).contains(&Outgoing::Resize {
                cols: 100,
                rows: 30,
            })
        });
    }

    #[test]
    fn scrolling_a_remote_pane_goes_to_its_stream_not_the_runner() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[A]);
            f.with("spark", |l| l.input = true);
        });
        r.rows(2);
        let id = r.pane("spark", A);
        assert!(r.remote.scroll(&id, 7));
        assert!(!r.remote.scroll(LOCAL, 7));
        r.until("scroll", |r| {
            r.written("spark", A).contains(&Outgoing::Scroll(7))
        });
    }

    #[test]
    fn a_follower_listing_a_local_session_id_cannot_touch_the_local_row_or_screen() {
        let mut r = rig(&["spark"], |f| {
            f.set_runs("spark", &[LOCAL]);
            f.with("spark", |l| l.input = true);
        });
        r.rows(2);
        r.cache.apply(&ServerMsg::Screen(
            serde_json::to_value(push_full(LOCAL)).unwrap(),
        ));
        let before = r.view.sessions.iter().find(|s| s.id == LOCAL).cloned();
        let id = r.pane("spark", LOCAL);
        assert_eq!(id, format!("spark/{LOCAL}"));
        r.fake.feed(
            "spark",
            LOCAL,
            &encode_event(&EventMsg {
                session: LOCAL.into(),
                state: state(StateKind::Exited),
                task: None,
                origin: None,
            }),
        );
        r.fake
            .feed("spark", LOCAL, &encode_screen(&push_full(LOCAL)));
        r.until("screen under the view id", |r| {
            r.cache.snapshot(&id).is_some()
        });
        assert_eq!(
            r.view.sessions.iter().find(|s| s.id == LOCAL).cloned(),
            before
        );
        assert!(r.cache.snapshot(LOCAL).is_some());
        let seeded = format!("{:?}", r.cache.snapshot(LOCAL));
        let mut owned = push(LOCAL);
        owned.lines[0].1.spans[0].t = "owned".into();
        r.apply(LinkMsg::Screen(Box::new(owned), Permit::none()));
        assert_eq!(format!("{:?}", r.cache.snapshot(LOCAL)), seeded);
        r.apply(LinkMsg::Event(
            EventMsg {
                session: LOCAL.into(),
                state: state(StateKind::Exited),
                task: None,
                origin: None,
            },
            Permit::none(),
        ));
        assert_eq!(
            r.view.sessions.iter().find(|s| s.id == LOCAL).cloned(),
            before
        );
    }

    fn push_full(session: &str) -> tmgr_ipc::api::ScreenPush {
        let mut p = push(session);
        p.full = true;
        p.snapshot = Some(tmgr_ipc::api::Snapshot {
            rows: 1,
            cols: 10,
            lines: p.lines.iter().map(|(_, l)| l.clone()).collect(),
            cursor: None,
            modes: tmgr_ipc::api::Modes {
                app_cursor: false,
                bracketed_paste: false,
                alt_screen: false,
                hide_cursor: false,
                mouse: Default::default(),
            },
            scroll_offset: 0,
            scroll_max: 0,
        });
        p
    }

    #[test]
    fn the_command_gate_lets_session_actions_through_and_refuses_local_only_ones_with_a_reason() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        let remote = format!("spark/{A}");
        for cmd in [
            Cmd::Export,
            Cmd::Notes,
            Cmd::Summary,
            Cmd::Git,
            Cmd::OpenTask,
            Cmd::Questions,
            Cmd::Subagents,
            Cmd::SplitRight,
            Cmd::SplitDown,
            Cmd::ResumePast,
            Cmd::Checkpoints,
            Cmd::Watch,
        ] {
            assert!(
                r.remote.cmd_gate(cmd, Some(&remote)).is_some(),
                "{cmd:?} must be refused"
            );
            assert_eq!(r.remote.cmd_gate(cmd, Some(LOCAL)), None, "{cmd:?}");
            assert_eq!(r.remote.cmd_gate(cmd, None), None);
        }
        for cmd in [
            Cmd::Zoom,
            Cmd::Stop,
            Cmd::Detach,
            Cmd::Broadcast,
            Cmd::BroadcastMark,
            Cmd::Group,
            Cmd::Filter,
            Cmd::Help,
            Cmd::Palette,
            Cmd::ScrollMode,
            Cmd::NextSession,
            Cmd::NextTab,
            Cmd::NewSession,
            Cmd::Reconnect,
            Cmd::Prompts,
            Cmd::Search,
            Cmd::CopyMode,
            Cmd::Rename,
            Cmd::Remove,
            Cmd::Resume,
            Cmd::Restart,
            Cmd::Fork,
            Cmd::Templates,
            Cmd::Chat,
            Cmd::Permissions,
        ] {
            assert_eq!(r.remote.cmd_gate(cmd, Some(&remote)), None, "{cmd:?}");
        }
        assert!(r
            .remote
            .cmd_gate(Cmd::SplitRight, Some(&remote))
            .unwrap()
            .contains("shell on this machine"));
        assert!(r.remote.cmd_gate(Cmd::Export, Some("ghost/s_x")).is_some());
        assert_eq!(r.remote.control_gate(&remote, Control::Stop), None);
        assert_eq!(r.remote.control_gate(&remote, Control::Interrupt), None);
        for ctl in [
            Control::Close,
            Control::Resume,
            Control::Restart,
            Control::Fork,
        ] {
            assert_eq!(r.remote.control_gate(&remote, ctl), None, "{ctl:?}");
            assert!(r.remote.control_gate("spark/s_nope", ctl).is_some());
        }
        assert_eq!(r.remote.control_gate(LOCAL, Control::Restart), None);
        assert_eq!(r.remote.control_gate(LOCAL, Control::Fork), None);
        assert_eq!(r.remote.control_gate(LOCAL, Control::Close), None);
    }

    fn snap(lines: &[&str], max: usize, offset: usize) -> Snapshot {
        Snapshot {
            rows: lines.len() as u16,
            cols: 20,
            lines: lines
                .iter()
                .map(|t| Line {
                    spans: vec![Span {
                        a: Attr {
                            fg: Color::Default,
                            bg: Color::Default,
                            flags: 0,
                        },
                        t: format!("{t}   "),
                    }],
                })
                .collect(),
            cursor: None,
            modes: tmgr_ipc::api::Modes {
                app_cursor: false,
                bracketed_paste: false,
                alt_screen: false,
                hide_cursor: false,
                mouse: Default::default(),
            },
            scroll_offset: offset,
            scroll_max: max,
        }
    }

    #[test]
    fn remote_text_puts_the_visible_rows_where_the_selection_looks_for_them() {
        let t = scroll_text("spark/s_a", &snap(&["alpha", "beta"], 3, 1), None);
        assert_eq!(t.lines, ["", "", "alpha", "beta", ""]);
        assert_eq!((t.scroll_max, t.rows, t.cols), (3, 2, 20));
        let live = scroll_text("spark/s_a", &snap(&["gamma", "delta"], 3, 0), Some(&t));
        assert_eq!(live.lines, ["", "", "alpha", "gamma", "delta"]);
        let other = scroll_text("spark/s_b", &snap(&["x", "y"], 3, 0), Some(&t));
        assert_eq!(other.lines, ["", "", "", "x", "y"]);
    }

    #[test]
    fn wide_characters_and_tabs_survive_into_the_text_and_select_by_cell() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        let id = format!("spark/{A}");
        let t = scroll_text(&id, &snap(&["\u{65e5}\u{672c}\u{8a9e} a\tb"], 0, 0), None);
        assert_eq!(t.lines, ["\u{65e5}\u{672c}\u{8a9e} a?b"]);
        r.view.set_scroll_text(t, 1);
        r.view.msel = Some(MouseSel {
            session: id.clone(),
            anchor: (0, 2),
            head: (0, 3),
            press_cell: (0, 0),
            pointer: (0, 0),
            moved: true,
            held: false,
            gran: Gran::Cell,
            deferred: None,
            finish: Finish::Pending,
            last_scroll: None,
        });
        assert!(r.view.finish_msel());
        assert_eq!(r.view.take_copied().as_deref(), Some("\u{672c}"));
    }

    #[test]
    fn a_hostile_scroll_max_cannot_force_a_huge_text() {
        let max = 4_000_000_000usize;
        let t = scroll_text("spark/s_a", &snap(&["x", "y"], max, 0), None);
        assert_eq!(
            t.lines.len(),
            tmgr_ipc::api::limits::MAX_TEXT_LINES as usize
        );
        assert_eq!(t.lines.last().unwrap(), "y");
        let again = scroll_text("spark/s_a", &snap(&["x", "z"], max, 0), Some(&t));
        assert_eq!(again.lines.len(), t.lines.len());
        assert_eq!(&again.lines[again.lines.len() - 2..], ["x", "z"]);
        let far = scroll_text("spark/s_a", &snap(&["gone"], max, max), None);
        assert!(far.lines.iter().all(|l| l.is_empty()));
    }

    #[test]
    fn a_selection_on_a_remote_pane_copies_the_text_of_the_leaders_grid() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        let id = format!("spark/{A}");
        let text = scroll_text(&id, &snap(&["one two", "three four"], 0, 0), None);
        r.view.set_scroll_text(text, 2);
        let sel = |anchor, head, gran| MouseSel {
            session: id.clone(),
            anchor,
            head,
            press_cell: (0, 0),
            pointer: (0, 0),
            moved: true,
            held: false,
            gran,
            deferred: None,
            finish: Finish::Pending,
            last_scroll: None,
        };
        r.view.msel = Some(sel((0, 4), (1, 4), Gran::Cell));
        assert!(r.view.finish_msel());
        assert_eq!(r.view.take_copied().as_deref(), Some("two\nthree"));
        r.view.msel = Some(sel((1, 6), (1, 6), Gran::Word));
        assert!(r.view.finish_msel());
        assert_eq!(r.view.take_copied().as_deref(), Some("four"));
        r.view.msel = Some(sel((0, 0), (0, 0), Gran::Line));
        assert!(r.view.finish_msel());
        assert_eq!(r.view.take_copied().as_deref(), Some("one two"));
    }

    #[test]
    fn reconnect_retries_every_link_or_says_there_are_none() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        assert_eq!(r.remote.reconnect(), "reconnecting linked machines");
        assert_eq!(Remote::off().reconnect(), "no linked machines (tmgr link)");
    }

    #[test]
    fn without_links_only_valid_local_ids_route_anywhere() {
        let mut off = Remote::off();
        assert_eq!(off.send(LOCAL, b"x"), Sent::Local);
        assert!(matches!(
            off.send("spark/s_aaaaaaaaaa", b"x"),
            Sent::Handled(Some(_))
        ));
        assert!(off.tick(&[]).is_empty());
        assert!(off.scroll("spark/s_aaaaaaaaaa", 1));
    }

    #[test]
    fn nothing_with_a_slash_reaches_the_runner_side() {
        let remote = "spark/s_aaaaaaaaaa".to_string();
        let (local, linked) = split_sizes(vec![
            (LOCAL.into(), 80, 24),
            (remote.clone(), 80, 24),
            ("x/y".into(), 1, 1),
        ]);
        assert_eq!(local, vec![(LOCAL.to_string(), 80, 24)]);
        assert!(linked.iter().all(|p| p.0.contains('/')));
        assert_eq!(attention_session(Some(&remote)), None);
        assert_eq!(attention_session(Some(LOCAL)), Some(LOCAL));
        assert_eq!(attention_session(None), None);
        let ids = vec![LOCAL.to_string(), remote.clone()];
        assert_eq!(
            super::super::attach_links::split_local(&ids),
            vec![LOCAL.to_string()]
        );
        let rows = local_rows(&[row(LOCAL), row(&remote)]);
        assert_eq!(rows.len(), 1);
        let prefs = LayoutPrefs {
            panes: ids.clone(),
            focus: 1,
            tree: Some(Node::leaf(&remote)),
            shells: vec![remote.clone()],
            tabs: vec![TabPrefs {
                tree: Node::leaf(&remote),
                focus: remote.clone(),
                name: None,
            }],
            ..LayoutPrefs::default()
        };
        let out = prefs_for_runner(prefs);
        let json = serde_json::to_string(&out).unwrap();
        assert!(!json.contains('/'), "{json}");
        assert_eq!(out.panes, vec![LOCAL.to_string()]);
    }

    #[test]
    fn a_machine_going_away_removes_its_header_and_rows() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        r.apply(LinkMsg::State {
            link: "spark".into(),
            state: LinkState::Removed,
        });
        assert!(r.view.machines.is_empty());
        assert!(r.view.remote.is_empty());
    }

    #[test]
    fn a_relinked_machine_comes_back_after_it_was_removed() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        r.apply(LinkMsg::State {
            link: "spark".into(),
            state: LinkState::Removed,
        });
        assert!(r.view.machines.is_empty());
        assert_eq!(r.view.sessions.len(), 1);
        r.apply(LinkMsg::State {
            link: "spark".into(),
            state: LinkState::Online { latency_ms: 5 },
        });
        assert_eq!(r.view.machines.len(), 1);
        assert_eq!(r.view.sessions.len(), 2);
    }

    #[test]
    fn follower_text_names_its_source() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A]));
        r.rows(2);
        let id = format!("spark/{A}");
        r.apply(LinkMsg::StreamClosed {
            id: id.clone(),
            why: "boom".into(),
            reopen: false,
        });
        r.apply(LinkMsg::StreamClosed {
            id: id.clone(),
            why: "spark closed the connection".into(),
            reopen: false,
        });
        r.apply(LinkMsg::StreamClosed {
            id: id.clone(),
            why: "sparkle: revoked".into(),
            reopen: false,
        });
        r.apply(LinkMsg::Notice {
            link: "spark".into(),
            id: Some(id),
            text: "hi".into(),
        });
        r.apply(LinkMsg::Notice {
            link: "spark".into(),
            id: None,
            text: "yo".into(),
        });
        assert_eq!(
            r.notes,
            vec![
                "spark: boom".to_string(),
                "spark closed the connection".to_string(),
                "spark: sparkle: revoked".to_string(),
                format!("spark/run {A}: hi"),
                "spark: yo".to_string(),
            ]
        );
    }

    #[test]
    fn a_stop_confirmation_is_cancelled_when_its_run_or_machine_goes_away() {
        let mut r = rig(&["spark"], |f| f.set_runs("spark", &[A, B]));
        r.rows(3);
        let ask = |r: &mut Rig, run: &str| {
            r.view.confirm = Some(Confirm {
                session: format!("spark/{run}"),
                name: format!("name {run}"),
                remove: false,
                restart: false,
            });
        };
        ask(&mut r, A);
        r.fake.set_runs("spark", &[B]);
        r.until("row gone", |r| r.view.sessions.len() == 2);
        assert!(r.view.confirm.is_none());
        assert!(
            r.notes.contains(&format!("name {A} is gone")),
            "{:?}",
            r.notes
        );
        ask(&mut r, B);
        r.apply(LinkMsg::State {
            link: "spark".into(),
            state: LinkState::NoAccess,
        });
        assert!(r.view.confirm.is_none());
        assert!(
            r.notes.contains(&format!("name {B} is gone")),
            "{:?}",
            r.notes
        );
        ask(&mut r, B);
        r.apply(LinkMsg::State {
            link: "spark".into(),
            state: LinkState::Removed,
        });
        assert!(r.view.confirm.is_none());
        r.view.confirm = Some(Confirm {
            session: LOCAL.into(),
            name: "mine".into(),
            remove: false,
            restart: false,
        });
        r.apply(LinkMsg::State {
            link: "spark".into(),
            state: LinkState::Offline,
        });
        assert!(r.view.confirm.is_some());
    }

    fn parity(f: &Fake) {
        f.set_runs("lab", &[A]);
        f.with("lab", |l| {
            l.input = true;
            l.hello = Some(hello_with(&PARITY_METHODS));
        });
    }

    fn wait_moved(r: &mut Rig) {
        r.until("reply", |r| !r.moved.is_empty());
    }

    #[test]
    fn closing_a_remote_session_calls_runs_remove_on_the_follower() {
        let mut r = rig(&["lab"], parity);
        r.rows(2);
        assert_eq!(r.remote.remove(&format!("lab/{A}")), Some(None));
        r.until("removed", |r| {
            r.notes.iter().any(|n| n.contains("removed from lab"))
        });
        assert_eq!(r.fake.calls("lab", "runs.remove").len(), 1);
        r.rows(1);
    }

    #[test]
    fn resume_and_restart_of_a_remote_run_move_focus_to_the_new_id() {
        for restart in [false, true] {
            let mut r = rig(&["lab"], parity);
            r.rows(2);
            let old = format!("lab/{A}");
            assert_eq!(r.remote.resume(&old, restart, (100, 30)), Some(None));
            wait_moved(&mut r);
            let method = if restart {
                "runs.restart"
            } else {
                "runs.resume"
            };
            let calls = r.fake.calls("lab", method);
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0]["run"], A);
            assert_eq!(calls[0]["cols"], 100);
            assert_eq!(calls[0]["rows"], 30);
            let m = &r.moved[0];
            assert_eq!(m.old, old);
            assert_eq!(m.new.as_deref(), Some(format!("lab/{NEW}").as_str()));
            assert!(r.view.sessions.iter().any(|s| s.id == format!("lab/{NEW}")));
        }
    }

    #[test]
    fn fork_of_a_remote_run_adds_a_new_row() {
        let mut r = rig(&["lab"], parity);
        r.rows(2);
        assert_eq!(r.remote.fork(&format!("lab/{A}")), Some(None));
        wait_moved(&mut r);
        assert_eq!(r.fake.calls("lab", "runs.fork").len(), 1);
        assert!(r.moved[0].fork);
        r.rows(3);
    }

    #[test]
    fn an_old_follower_gets_an_update_hint_and_no_call() {
        let mut r = rig(&["lab"], |f| {
            f.set_runs("lab", &[A]);
            f.with("lab", |l| {
                l.hello = Some(hello_with(&["runs.list", "runs.halt"]))
            });
        });
        r.rows(2);
        let id = format!("lab/{A}");
        assert_eq!(r.remote.resume(&id, false, (80, 24)), Some(None));
        wait_moved(&mut r);
        assert!(r.moved[0].new.is_none());
        assert!(
            r.notes
                .iter()
                .any(|n| n.contains("update tmgr on lab to 1.0.246")),
            "{:?}",
            r.notes
        );
        assert_eq!(r.remote.folders("lab", RemoteFolderReq::Projects), None);
        r.until("folders", |r| !r.folders.is_empty());
        assert!(r.folders[0]
            .result
            .as_ref()
            .unwrap_err()
            .contains("update tmgr on lab to 1.0.246"));
        for m in ["runs.resume", "runs.remove", "folders.projects"] {
            assert!(r.fake.calls("lab", m).is_empty(), "{m}");
        }
    }

    #[test]
    fn an_offline_link_answers_resume_with_a_refusal_instead_of_hanging() {
        let mut r = rig(&["lab"], |f| {
            f.set_runs("lab", &[A]);
            f.with("lab", |l| {
                l.hello = Some(hello_with(&PARITY_METHODS));
                l.dial.push_back(Ok(()));
            });
        });
        r.rows(2);
        r.fake.with("lab", |l| {
            for _ in 0..50 {
                l.dial.push_back(Err(DialErr::Offline("down".into())));
            }
            l.list_err = Some(Kind::Link);
        });
        r.until("offline", |r| {
            matches!(mstate(&r.view, "lab"), Some(MachineState::Offline))
        });
        assert_eq!(
            r.remote.resume(&format!("lab/{A}"), false, (80, 24)),
            Some(None)
        );
        wait_moved(&mut r);
        assert!(r.moved[0].new.is_none());
        assert!(r.fake.calls("lab", "runs.resume").is_empty());
    }

    #[test]
    fn folder_requests_map_the_follower_replies_and_need_no_listed_run() {
        let mut r = rig(&["lab"], |f| {
            f.with("lab", |l| l.hello = Some(hello_with(&PARITY_METHODS)));
        });
        r.until("online", |r| {
            matches!(mstate(&r.view, "lab"), Some(MachineState::Online { .. }))
        });
        let reqs = [
            RemoteFolderReq::Projects,
            RemoteFolderReq::Browse("/work/app".into()),
            RemoteFolderReq::Worktrees,
            RemoteFolderReq::Pin("/work/x".into()),
            RemoteFolderReq::Unpin("/work/x".into()),
        ];
        for req in &reqs {
            assert_eq!(r.remote.folders("lab", req.clone()), None);
        }
        r.until("replies", |r| r.folders.len() == reqs.len());
        let got = |n: usize| r.folders[n].result.clone().unwrap();
        match got(0) {
            RemoteFolderReply::Projects(d) => {
                assert_eq!(d.pins, vec!["/work/pinned".to_string()]);
                assert_eq!(d.recents.len(), 1);
                assert_eq!(d.recents[0].path, "/work/app");
                assert!(d.recents[0].live);
                assert_eq!(d.recents[0].last_ms, 7);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            got(1),
            RemoteFolderReply::Browse {
                dir: "/work/app".into(),
                entries: vec!["src".into()]
            }
        );
        match got(2) {
            RemoteFolderReply::Worktrees(w) => {
                assert_eq!(w[0].path, "/work/app-wt");
                assert_eq!(w[0].parent, "app");
                assert_eq!(w[0].branch, "feat");
                assert!(w[0].dirty);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(got(3), RemoteFolderReply::Pins(vec!["/work/x".into()]));
        assert_eq!(r.fake.calls("lab", "folders.browse")[0]["dir"], "/work/app");
        assert_eq!(r.fake.calls("lab", "folders.projects").len(), 1);
    }
}
