use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use super::backend::{ChatMessage, HistoryParams, LifecycleOp, LifecycleOpts, ManagerBackend, RoomInfo, RoomKind, RoomRef, SearchParams, SendParams, SlashCommand, StopOutcome, MAX_HISTORY};
use super::local::{rename_error, LocalPort};
use super::relay::port::{DialogRunner, RelayPort};

pub struct CompositeBackend {
  local: Arc<dyn LocalPort>,
  relay: Arc<dyn RelayPort>,
  retry_wait: Duration,
  retry_step: Duration,
}

const MENTION_LOCAL_ONLY: &str = "mentions work only between chats on this machine";

pub fn without_mention(mut m: ChatMessage) -> ChatMessage {
  m.mention = None;
  m
}


#[derive(Clone, Copy)]
enum Route {
  Local,
  Relay,
}

impl CompositeBackend {
  pub fn new(local: Arc<dyn LocalPort>, relay: Arc<dyn RelayPort>) -> Self {
    Self { local, relay, retry_wait: Duration::from_secs(6), retry_step: Duration::from_millis(250) }
  }

  fn route(&self, room: &RoomRef) -> Result<Route, String> {
    if self.local.machine().is_ok_and(|m| m == room.machine) {
      Ok(Route::Local)
    } else if self.relay.owns(room) {
      Ok(Route::Relay)
    } else {
      Err("unknown room".into())
    }
  }

  fn dialog_challenge(&self, route: Route, room: &RoomRef, dialog_id: &str) -> Option<tmgr_ipc::chat::DialogPresence> {
    let rooms = match route {
      Route::Local => self.local.rooms(),
      Route::Relay => self.relay.rooms(),
    }
    .ok()?;
    rooms.into_iter().find(|r| r.room == *room).and_then(|r| r.active_dialog).filter(|d| d.dialog_id == dialog_id).and_then(|d| d.presence)
  }

  fn dialog_runner<'a>(route: Route, room: &'a RoomRef, local_self: Option<&'a tmgr_ipc::chat::RelaySelf>) -> DialogRunner<'a> {
    match route {
      Route::Relay => DialogRunner::Relay { machine: &room.machine },
      Route::Local => DialogRunner::Local { machine: &room.machine, self_info: local_self },
    }
  }

  fn local_relay_self(&self, route: Route) -> Option<tmgr_ipc::chat::RelaySelf> {
    matches!(route, Route::Local).then(|| self.local.relay_self().ok()).flatten()
  }

  fn send_dialog(&self, route: Route, room: &RoomRef, dialog_id: &str, option_index: Option<u8>, cancel: Option<bool>, presence: Option<tmgr_ipc::chat::DialogPresenceProof>) -> Result<(), String> {
    match route {
      Route::Local => self.local.resolve_dialog(room, dialog_id, option_index, cancel, presence),
      Route::Relay => {
        self.relay.resolve_dialog_rpc(room, dialog_id, option_index, cancel, presence)?;
        Ok(())
      }
    }
  }

  fn resolve_dialog_with_presence(&self, route: Route, room: &RoomRef, session: &str, dialog_id: &str, option: u8) -> Result<(), String> {
    let send = |proof| self.send_dialog(route, room, dialog_id, Some(option), None, proof);
    let Some(first) = self.dialog_challenge(route, room, dialog_id) else {
      return send(None);
    };
    let local_self = self.local_relay_self(route);
    if !self.relay.unlock_dialog_presence(Self::dialog_runner(route, room, local_self.as_ref()), &first)? {
      return send(None);
    }
    let live = self.dialog_challenge(route, room, dialog_id).unwrap_or(first);
    let local_self = self.local_relay_self(route);
    let err = match send(self.relay.sign_dialog_presence(Self::dialog_runner(route, room, local_self.as_ref()), &live, session, dialog_id, option)?) {
      Err(e) if e.contains("Touch ID") => e,
      done => return done,
    };
    match self.rotated_challenge(route, room, dialog_id, &live) {
      Some(next) => {
        let local_self = self.local_relay_self(route);
        send(self.relay.sign_dialog_presence_unlocked(Self::dialog_runner(route, room, local_self.as_ref()), &next, session, dialog_id, option)?)
      }
      None => Err(err),
    }
  }

  fn rotated_challenge(&self, route: Route, room: &RoomRef, dialog_id: &str, live: &tmgr_ipc::chat::DialogPresence) -> Option<tmgr_ipc::chat::DialogPresence> {
    let mut waited = Duration::ZERO;
    loop {
      let next = self.dialog_challenge(route, room, dialog_id)?;
      if next.nonce != live.nonce || next.exp_ms != live.exp_ms {
        return Some(next);
      }
      if matches!(route, Route::Local) || waited >= self.retry_wait {
        return None;
      }
      std::thread::sleep(self.retry_step);
      waited += self.retry_step;
    }
  }

  fn route_machine(&self, machine: &str) -> Route {
    if self.local.machine().is_ok_and(|m| m == machine) {
      Route::Local
    } else {
      Route::Relay
    }
  }
}

fn static_commands(kind: RoomKind) -> Vec<SlashCommand> {
  let cmd = |name: &str, description: &str, args: Option<&str>, group: &str, dangerous| SlashCommand {
    name: name.into(),
    description: description.into(),
    args: args.map(Into::into),
    group: group.into(),
    dangerous,
  };
  // STUB: commands list until runner exposes one
  match kind {
    RoomKind::Manager => vec![
      cmd("/summary", "Morning summary of all sessions", None, "TMGR", false),
      cmd("/ask", "Ask a session a question", Some("@session <question>"), "TMGR", false),
      cmd("/stop", "Stop a session", Some("@session"), "TMGR", true),
    ],
    RoomKind::Session => vec![
      cmd("/compact", "Compact the conversation", Some("[instructions]"), "Agent built-ins", false),
      cmd("/clear", "Clear conversation history", None, "Agent built-ins", true),
      cmd("/model", "Switch model", Some("<name>"), "Agent built-ins", false),
    ],
  }
}

impl ManagerBackend for CompositeBackend {
  fn rooms(&self) -> Result<Vec<RoomInfo>, String> {
    let local = self.local.rooms();
    let relay = self.relay.rooms();
    if let (Err(e), Err(_)) = (&local, &relay) {
      return Err(e.clone());
    }
    let mut rooms = local.unwrap_or_default();
    let own = self.local.machine().ok();
    if let Some(own) = &own {
      rooms.iter_mut().filter(|r| &r.room.machine != own).for_each(|r| r.local = false);
    }
    for r in &mut rooms {
      if r.local {
        r.switch_available = r.room.kind == RoomKind::Session;
        r.can_stop = r.room.kind == RoomKind::Session;
        r.can_dismiss_questions = true;
        r.can_resolve_dialog = r.room.kind == RoomKind::Session;
        r.can_interrupt = r.room.kind == RoomKind::Session && r.agent.as_deref().is_some_and(tmgr_ipc::session_ctrl::interrupt_agent);
        r.can_pty = match r.room.kind {
          RoomKind::Session => true,
          RoomKind::Manager => r.manager_running == Some(true) && r.state.as_deref() != Some("exited"),
        };
        r.set_lifecycle_flags(true);
      }
    }
    let pinned = |r: &RoomInfo| r.room.kind == RoomKind::Manager && own.as_deref() == Some(r.room.machine.as_str());
    rooms.sort_by_key(|r| !pinned(r));
    rooms.extend(relay.unwrap_or_default().into_iter().map(|r| RoomInfo { local: false, cwd: None, mention: None, unrestricted: false, last: r.last.map(without_mention), ..r }));
    let mut seen: Vec<RoomRef> = vec![];
    rooms.retain(|r| {
      let fresh = !seen.contains(&r.room);
      if fresh {
        seen.push(r.room.clone());
      }
      fresh
    });
    let mut local_self: Option<Option<tmgr_ipc::chat::RelaySelf>> = None;
    for r in &mut rooms {
      let Some(d) = r.active_dialog.as_mut() else {
        continue;
      };
      let Some(p) = d.presence.as_ref() else {
        continue;
      };
      let route = if own.as_deref() == Some(r.room.machine.as_str()) { Route::Local } else { Route::Relay };
      let self_info = match route {
        Route::Relay => None,
        Route::Local => local_self.get_or_insert_with(|| self.local.relay_self().ok()).as_ref(),
      };
      if !self.relay.can_confirm_dialog(Self::dialog_runner(route, &r.room, self_info), p) {
        d.presence = None;
      }
    }
    Ok(rooms)
  }

  fn history(&self, params: HistoryParams) -> Result<Vec<ChatMessage>, String> {
    match self.route(&params.room)? {
      Route::Local => self.local.history(&params),
      Route::Relay => self.relay.history(&params).map(|rows| rows.into_iter().map(without_mention).collect()),
    }
  }

  fn send(&self, params: SendParams) -> Result<ChatMessage, String> {
    match self.route(&params.room)? {
      Route::Local => self.local.send(params),
      Route::Relay if params.mention.is_some() => Err(MENTION_LOCAL_ONLY.into()),
      Route::Relay => self.relay.send(params).map(without_mention),
    }
  }

  fn search(&self, params: SearchParams) -> Result<Vec<ChatMessage>, String> {
    if let Some(room) = &params.room {
      return match self.route(room)? {
        Route::Local => self.local.search(&params),
        Route::Relay => self.relay.search(&params).map(|rows| rows.into_iter().map(without_mention).collect()),
      };
    }
    let local = self.local.search(&params);
    let relay = self.relay.search(&params);
    if let (Err(e), Err(_)) = (&local, &relay) {
      return Err(e.clone());
    }
    let mut hits = local.unwrap_or_default();
    hits.extend(relay.unwrap_or_default().into_iter().map(without_mention));
    hits.sort_by(|a, b| b.ts_ms.cmp(&a.ts_ms).then_with(|| b.id.cmp(&a.id)));
    let mut seen = HashSet::new();
    hits.retain(|m| seen.insert(m.id.clone()));
    hits.truncate(params.limit.unwrap_or(50).min(MAX_HISTORY) as usize);
    Ok(hits)
  }

  fn commands(&self, room: &RoomRef) -> Result<Vec<SlashCommand>, String> {
    self.route(room)?;
    Ok(static_commands(room.kind))
  }

  fn queued(&self, room: &RoomRef) -> Result<Vec<String>, String> {
    match self.route(room)? {
      Route::Local => self.local.queued(room),
      Route::Relay => Ok(vec![]),
    }
  }

  fn queued_why(&self, room: &RoomRef) -> Result<HashMap<String, String>, String> {
    match self.route(room)? {
      Route::Local => self.local.queued_why(room),
      Route::Relay => Ok(HashMap::new()),
    }
  }

  fn cancel(&self, room: &RoomRef, id: &str) -> Result<bool, String> {
    match self.route(room)? {
      Route::Local => self.local.cancel(room, id),
      Route::Relay => Err("only this machine's queued messages can be cancelled here".into()),
    }
  }

  fn stop(&self, room: &RoomRef, force: bool) -> Result<StopOutcome, String> {
    match self.route(room)? {
      Route::Local => self.local.stop(room, force),
      Route::Relay => {
        let op = if force { tmgr_ipc::session_ctrl::SessionCtrlOp::ForceStop } else { tmgr_ipc::session_ctrl::SessionCtrlOp::Stop };
        let res = self.relay.session_ctrl_rpc(room, op, None)?;
        let exited = res.exited.ok_or_else(|| "malformed stop response from remote runner".to_owned())?;
        Ok(StopOutcome { exited })
      }
    }
  }

  fn remove(&self, room: &RoomRef) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.remove(room),
      Route::Relay => {
        self.relay.session_ctrl_rpc(room, tmgr_ipc::session_ctrl::SessionCtrlOp::Close, None)?;
        Ok(())
      }
    }
  }

  fn rename(&self, room: &RoomRef, name: &str) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.rename(room, name),
      Route::Relay => self.relay.rename_rpc(room, name).map_err(rename_error),
    }
  }

  fn interrupt(&self, room: &RoomRef) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.interrupt(room),
      Route::Relay => {
        self.relay.session_ctrl_rpc(room, tmgr_ipc::session_ctrl::SessionCtrlOp::Interrupt, None)?;
        Ok(())
      }
    }
  }

  fn lifecycle(&self, room: &RoomRef, op: LifecycleOp, opts: LifecycleOpts) -> Result<RoomRef, String> {
    match self.route(room)? {
      Route::Local => self.local.lifecycle(room, op, opts),
      Route::Relay => {
        let wire = match op {
          LifecycleOp::Resume => tmgr_ipc::session_ctrl::SessionCtrlOp::Resume,
          LifecycleOp::Restart => tmgr_ipc::session_ctrl::SessionCtrlOp::Restart,
          LifecycleOp::Fork => tmgr_ipc::session_ctrl::SessionCtrlOp::Fork,
        };
        let res = self.relay.lifecycle_rpc(room, wire, opts.no_sandbox.then_some(true), opts.bypass.then_some(true))?;
        let session = res.session.ok_or_else(|| "malformed response from remote runner".to_owned())?;
        Ok(RoomRef { kind: RoomKind::Session, machine: room.machine.clone(), session: Some(session) })
      }
    }
  }

  fn mention_inject(&self, room: &RoomRef, mention_id: &str, confirmed_risky: bool) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.mention_inject(room, mention_id, confirmed_risky),
      Route::Relay => Err(MENTION_LOCAL_ONLY.into()),
    }
  }

  fn poll_answer(&self, room: &RoomRef, card_id: &str, picks: &[tmgr_ipc::chat::PollPick]) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.poll_answer(card_id, picks),
      Route::Relay => self.relay.answer_poll(card_id, picks),
    }
  }

  fn blob_put(&self, room: &RoomRef, sha256: &str, bytes: &[u8]) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.blob_put(sha256, bytes),
      Route::Relay => self.relay.blob_put(room, sha256, bytes),
    }
  }

  fn blob_get(&self, room: &RoomRef, sha256: &str) -> Result<Vec<u8>, String> {
    match self.route(room)? {
      Route::Local => self.local.blob_get(sha256),
      Route::Relay => Err("files from other machines can't be previewed yet".into()),
    }
  }

  fn submit_draft(&self, room: &RoomRef, expected_fingerprint: &str) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.submit_draft(room, expected_fingerprint),
      Route::Relay => Err("Draft actions are available for local runner sessions only".into()),
    }
  }

  fn clear_draft(&self, room: &RoomRef, expected_fingerprint: &str) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.clear_draft(room, expected_fingerprint),
      Route::Relay => Err("Draft actions are available for local runner sessions only".into()),
    }
  }

  fn dismiss_question(&self, room: &RoomRef, question_id: &str) -> Result<(), String> {
    match self.route(room)? {
      Route::Local => self.local.dismiss_question(room, question_id),
      Route::Relay => {
        self.relay.session_ctrl_rpc(room, tmgr_ipc::session_ctrl::SessionCtrlOp::DismissQuestion, Some(question_id))?;
        Ok(())
      }
    }
  }

  fn dismiss_all_questions(&self, room: &RoomRef) -> Result<usize, String> {
    match self.route(room)? {
      Route::Local => self.local.dismiss_all_questions(room),
      Route::Relay => {
        let res = self.relay.session_ctrl_rpc(room, tmgr_ipc::session_ctrl::SessionCtrlOp::DismissAllQuestions, None)?;
        let dismissed = res.dismissed.ok_or_else(|| "malformed dismiss response from remote runner".to_owned())?;
        Ok(dismissed as usize)
      }
    }
  }

  fn resolve_dialog(&self, room: &RoomRef, dialog_id: &str, option_index: Option<u8>, cancel: Option<bool>) -> Result<(), String> {
    let route = self.route(room)?;
    match (option_index, room.session.as_deref()) {
      (Some(option), Some(session)) if cancel != Some(true) => self.resolve_dialog_with_presence(route, room, session, dialog_id, option),
      _ => self.send_dialog(route, room, dialog_id, option_index, cancel, None),
    }
  }

  fn artifact_list(&self, room: &RoomRef) -> Result<Vec<tmgr_ipc::artifacts::ArtifactSummary>, String> {
    match self.route(room)? {
      Route::Local => self.local.artifact_list(room),
      Route::Relay => {
        let v = self.relay.artifact_rpc(room, tmgr_ipc::artifacts::ArtifactRpcOp::List, serde_json::json!({}))?;
        let res: tmgr_ipc::artifacts::ArtifactListResult = serde_json::from_value(v).map_err(|e| format!("bad artifact list reply: {e}"))?;
        Ok(res.artifacts)
      }
    }
  }

  fn artifact_read(&self, room: &RoomRef, name: &str, version: Option<u32>) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    match self.route(room)? {
      Route::Local => self.local.artifact_read(room, name, version),
      Route::Relay => {
        let v = self.relay.artifact_rpc(room, tmgr_ipc::artifacts::ArtifactRpcOp::Read, serde_json::json!({ "name": name, "version": version }))?;
        serde_json::from_value(v).map_err(|e| format!("bad artifact read reply: {e}"))
      }
    }
  }

  fn artifact_write(
    &self,
    room: &RoomRef,
    name: &str,
    content: &str,
    mime: Option<&str>,
    summary: Option<&str>,
    expected_version: Option<u32>,
  ) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    match self.route(room)? {
      Route::Local => self.local.artifact_write(room, name, content, mime, summary, expected_version),
      Route::Relay => {
        let v = self.relay.artifact_rpc(
          room,
          tmgr_ipc::artifacts::ArtifactRpcOp::Write,
          serde_json::json!({
            "name": name,
            "content": content,
            "mime": mime,
            "summary": summary,
            "expected_version": expected_version,
          }),
        )?;
        serde_json::from_value(v).map_err(|e| format!("bad artifact write reply: {e}"))
      }
    }
  }

  fn artifact_versions(&self, room: &RoomRef, name: &str) -> Result<tmgr_ipc::artifacts::ArtifactVersionsResult, String> {
    match self.route(room)? {
      Route::Local => self.local.artifact_versions(room, name),
      Route::Relay => {
        let v = self.relay.artifact_rpc(room, tmgr_ipc::artifacts::ArtifactRpcOp::Versions, serde_json::json!({ "name": name }))?;
        serde_json::from_value(v).map_err(|e| format!("bad artifact versions reply: {e}"))
      }
    }
  }

  fn artifact_rollback(&self, room: &RoomRef, name: &str, target_version: u32, expected_version: Option<u32>, summary: Option<&str>) -> Result<tmgr_ipc::artifacts::ArtifactDocument, String> {
    match self.route(room)? {
      Route::Local => self.local.artifact_rollback(room, name, target_version, expected_version, summary),
      Route::Relay => {
        let v = self.relay.artifact_rpc(
          room,
          tmgr_ipc::artifacts::ArtifactRpcOp::Rollback,
          serde_json::json!({
            "name": name,
            "target_version": target_version,
            "expected_version": expected_version,
            "summary": summary,
          }),
        )?;
        serde_json::from_value(v).map_err(|e| format!("bad artifact rollback reply: {e}"))
      }
    }
  }

  fn folder_projects(&self, machine: &str) -> Result<tmgr_ipc::folders::FolderProjectsResult, String> {
    let v = match self.route_machine(machine) {
      Route::Local => self.local.folder_op(tmgr_ipc::api::method::FOLDERS_PROJECTS, serde_json::json!({}))?,
      Route::Relay => self.relay.folder_rpc(machine, tmgr_ipc::folders::FolderRpcOp::Projects, serde_json::json!({}))?,
    };
    serde_json::from_value(v).map_err(|e| format!("bad folder projects reply: {e}"))
  }

  fn folder_browse(&self, machine: &str, dir: &str) -> Result<tmgr_ipc::folders::FolderBrowseResult, String> {
    let args = serde_json::json!({ "dir": dir });
    let v = match self.route_machine(machine) {
      Route::Local => self.local.folder_op(tmgr_ipc::api::method::FOLDERS_BROWSE, args)?,
      Route::Relay => self.relay.folder_rpc(machine, tmgr_ipc::folders::FolderRpcOp::Browse, args)?,
    };
    serde_json::from_value(v).map_err(|e| format!("bad folder browse reply: {e}"))
  }

  fn folder_worktrees(&self, machine: &str, repo: Option<&str>) -> Result<tmgr_ipc::folders::FolderWorktreesResult, String> {
    let args = serde_json::json!({ "repo": repo });
    let v = match self.route_machine(machine) {
      Route::Local => self.local.folder_op(tmgr_ipc::api::method::FOLDERS_WORKTREES, args)?,
      Route::Relay => self.relay.folder_rpc(machine, tmgr_ipc::folders::FolderRpcOp::Worktrees, args)?,
    };
    serde_json::from_value(v).map_err(|e| format!("bad folder worktrees reply: {e}"))
  }

  fn folder_pin(&self, machine: &str, path: &str) -> Result<tmgr_ipc::folders::FolderPinResult, String> {
    let args = serde_json::json!({ "path": path });
    let v = match self.route_machine(machine) {
      Route::Local => self.local.folder_op(tmgr_ipc::api::method::FOLDERS_PIN, args)?,
      Route::Relay => self.relay.folder_rpc(machine, tmgr_ipc::folders::FolderRpcOp::Pin, args)?,
    };
    serde_json::from_value(v).map_err(|e| format!("bad folder pin reply: {e}"))
  }

  fn folder_unpin(&self, machine: &str, path: &str) -> Result<tmgr_ipc::folders::FolderPinResult, String> {
    let args = serde_json::json!({ "path": path });
    let v = match self.route_machine(machine) {
      Route::Local => self.local.folder_op(tmgr_ipc::api::method::FOLDERS_UNPIN, args)?,
      Route::Relay => self.relay.folder_rpc(machine, tmgr_ipc::folders::FolderRpcOp::Unpin, args)?,
    };
    serde_json::from_value(v).map_err(|e| format!("bad folder unpin reply: {e}"))
  }

  fn folder_mkdir(&self, machine: &str, parent: &str, name: &str) -> Result<tmgr_ipc::folders::FolderMkdirResult, String> {
    let args = serde_json::json!({ "parent": parent, "name": name });
    let v = match self.route_machine(machine) {
      Route::Local => self.local.folder_op(tmgr_ipc::api::method::FOLDERS_MKDIR, args)?,
      Route::Relay => self.relay.folder_rpc(machine, tmgr_ipc::folders::FolderRpcOp::Mkdir, args)?,
    };
    serde_json::from_value(v).map_err(|e| format!("bad folder mkdir reply: {e}"))
  }

  fn folder_create_worktree(&self, machine: &str, repo: &str, branch: &str) -> Result<tmgr_ipc::folders::FolderCreateWorktreeResult, String> {
    let args = serde_json::json!({ "repo": repo, "branch": branch });
    let v = match self.route_machine(machine) {
      Route::Local => self.local.folder_op(tmgr_ipc::api::method::FOLDERS_CREATE_WORKTREE, args)?,
      Route::Relay => self.relay.folder_rpc(machine, tmgr_ipc::folders::FolderRpcOp::CreateWorktree, args)?,
    };
    serde_json::from_value(v).map_err(|e| format!("bad folder create worktree reply: {e}"))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::manager::backend::Author;
  use crate::manager::relay::port::{NoRelay, TrustState};
  use std::sync::Mutex;

  const ME: &str = "mx_me";
  const FAR: &str = "mx_far";

  fn room(kind: RoomKind, machine: &str, session: Option<&str>) -> RoomRef {
    RoomRef { kind, machine: machine.into(), session: session.map(Into::into) }
  }

  fn info(r: RoomRef) -> RoomInfo {
    RoomInfo {
      room: r,
      title: "t".into(),
      agent: None,
      state: None,
      context_pct: None,
      context_tokens: None,
      model: None,
      effort: None,
      effort_options: None,
      last: None,
      local: true,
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
      cwd: None,
    }
  }

  fn msg(id: &str, ts: u64, r: RoomRef) -> ChatMessage {
    ChatMessage {
      v: 1,
      id: id.into(),
      room: r,
      author: Author { kind: "owner".into(), id: "o".into(), machine: None, agent: None },
      ts_ms: ts,
      kind: "text".into(),
      body_md: "x".into(),
      attachments: vec![],
      reply_to: None,
      decision: None,
      user_turn: false,
      mention: None,
      poll: None,
      secret_drop: None,
      artifact: None,
      dialog_ref: None,
    }
  }

  fn params(r: RoomRef) -> SendParams {
    SendParams { room: r, body_md: "hi".into(), reply_to: None, attachments: vec![], id: None, ts_ms: None, mention: None }
  }

  #[derive(Default)]
  struct FakeLocal {
    down: bool,
    rooms: Vec<RoomInfo>,
    hits: Vec<ChatMessage>,
    queue: Vec<String>,
    calls: Mutex<Vec<&'static str>>,
    relay_self: Option<tmgr_ipc::chat::RelaySelf>,
    dialog_sent: Mutex<Vec<Option<String>>>,
  }

  impl FakeLocal {
    fn note(&self, c: &'static str) {
      self.calls.lock().unwrap().push(c);
    }
    fn up(&self) -> Result<(), String> {
      if self.down {
        Err("Agent runner is not running".into())
      } else {
        Ok(())
      }
    }
  }

  impl LocalPort for FakeLocal {
    fn machine(&self) -> Result<String, String> {
      self.up().map(|_| ME.to_owned())
    }
    fn rooms(&self) -> Result<Vec<RoomInfo>, String> {
      self.up().map(|_| self.rooms.clone())
    }
    fn history(&self, p: &HistoryParams) -> Result<Vec<ChatMessage>, String> {
      self.note("history");
      self.up().map(|_| vec![msg("l1", 1, p.room.clone())])
    }
    fn search(&self, _: &SearchParams) -> Result<Vec<ChatMessage>, String> {
      self.up().map(|_| self.hits.clone())
    }
    fn send(&self, p: SendParams) -> Result<ChatMessage, String> {
      self.note("send");
      self.up().map(|_| msg("ls", 9, p.room))
    }
    fn queued_why(&self, _: &RoomRef) -> Result<HashMap<String, String>, String> {
      self.note("queued_why");
      Ok(HashMap::from([("q1".to_owned(), "turn".to_owned())]))
    }

    fn queued(&self, _: &RoomRef) -> Result<Vec<String>, String> {
      self.note("queued");
      self.up().map(|_| self.queue.clone())
    }
    fn cancel(&self, _: &RoomRef, _: &str) -> Result<bool, String> {
      self.note("cancel");
      self.up().map(|_| true)
    }
    fn stop(&self, _: &RoomRef, force: bool) -> Result<StopOutcome, String> {
      self.note(if force { "force" } else { "stop" });
      self.up().map(|_| StopOutcome { exited: true })
    }
    fn remove(&self, _: &RoomRef) -> Result<(), String> {
      self.note("remove");
      self.up()
    }
    fn rename(&self, _: &RoomRef, _: &str) -> Result<(), String> {
      self.note("rename");
      self.up()
    }
    fn interrupt(&self, _: &RoomRef) -> Result<(), String> {
      self.note("interrupt");
      self.up()
    }
    fn lifecycle(&self, room: &RoomRef, _: LifecycleOp, _: LifecycleOpts) -> Result<RoomRef, String> {
      self.note("lifecycle");
      self.up().map(|()| RoomRef { session: Some("s_newlocal".into()), ..room.clone() })
    }
    fn mention_inject(&self, _: &RoomRef, _: &str, _: bool) -> Result<(), String> {
      self.note("inject");
      self.up()
    }
    fn blob_put(&self, _: &str, _: &[u8]) -> Result<(), String> {
      self.note("blob");
      self.up()
    }
    fn poll_answer(&self, _: &str, _: &[tmgr_ipc::chat::PollPick]) -> Result<(), String> {
      self.note("poll");
      self.up()
    }
    fn submit_draft(&self, _: &RoomRef, _: &str) -> Result<(), String> {
      self.note("submit_draft");
      self.up()
    }
    fn clear_draft(&self, _: &RoomRef, _: &str) -> Result<(), String> {
      self.note("clear_draft");
      self.up()
    }
    fn dismiss_question(&self, _: &RoomRef, _: &str) -> Result<(), String> {
      self.note("dismiss_question");
      self.up()
    }
    fn dismiss_all_questions(&self, _: &RoomRef) -> Result<usize, String> {
      self.note("dismiss_all_questions");
      self.up().map(|()| 2)
    }
    fn relay_self(&self) -> Result<tmgr_ipc::chat::RelaySelf, String> {
      self.relay_self.clone().ok_or_else(|| "no relay identity".to_owned())
    }
    fn resolve_dialog(&self, _: &RoomRef, _: &str, _: Option<u8>, _: Option<bool>, presence: Option<tmgr_ipc::chat::DialogPresenceProof>) -> Result<(), String> {
      self.dialog_sent.lock().unwrap().push(presence.map(|p| p.sig));
      self.up()
    }
  }

  #[derive(Default)]
  struct FakeRelay {
    rooms: Vec<RoomInfo>,
    hits: Vec<ChatMessage>,
    calls: Mutex<Vec<&'static str>>,
    renamed: Mutex<Vec<String>>,
    rename_err: Option<String>,
    ctrl_ops: Mutex<Vec<tmgr_ipc::session_ctrl::SessionCtrlOp>>,
    ctrl_session: Option<String>,
    ctrl_on: bool,
    dialog_sent: Mutex<Vec<Option<String>>>,
    rotate_after_refusal: Mutex<Option<Vec<RoomInfo>>>,
    rotated: Mutex<Option<Vec<RoomInfo>>>,
    signed_nonces: Mutex<Vec<String>>,
    unlocked_signs: Mutex<usize>,
    rotate_delay: usize,
    delay_left: Mutex<usize>,
    bound_fp: Option<String>,
    bound_device: Option<String>,
    trusted_runner: Option<(String, String)>,
    can_confirm_calls: Mutex<usize>,
  }

  impl FakeRelay {
    fn expected_fp(&self, runner: DialogRunner<'_>) -> Option<String> {
      match runner {
        DialogRunner::Relay { .. } => self.bound_fp.clone(),
        DialogRunner::Local { machine, self_info } => {
          let me = self_info?;
          let trusted = self.trusted_runner.as_ref().is_some_and(|(d, f)| d == &me.device_id && f == &me.fp);
          let bound_ok = self.bound_device.as_deref().is_none_or(|b| b == me.device_id);
          (me.id == machine && trusted && bound_ok).then(|| me.fp.clone())
        }
      }
    }
  }

  impl RelayPort for FakeRelay {
    fn session_ctrl_rpc(&self, _: &RoomRef, op: tmgr_ipc::session_ctrl::SessionCtrlOp, _: Option<&str>) -> Result<tmgr_ipc::session_ctrl::SessionCtrlRes, String> {
      if !self.ctrl_on {
        return Err("chat sync is not set up".into());
      }
      self.ctrl_ops.lock().unwrap().push(op);
      Ok(match &self.ctrl_session {
        Some(s) => tmgr_ipc::session_ctrl::SessionCtrlRes::ok_lifecycle("req", s.as_str()),
        None => tmgr_ipc::session_ctrl::SessionCtrlRes::ok_close("req"),
      })
    }
    fn rename_rpc(&self, _: &RoomRef, name: &str) -> Result<(), String> {
      self.renamed.lock().unwrap().push(name.to_owned());
      self.rename_err.clone().map_or(Ok(()), Err)
    }
    fn rooms(&self) -> Result<Vec<RoomInfo>, String> {
      let mut delay = self.delay_left.lock().unwrap();
      if *delay > 0 {
        *delay -= 1;
        return Ok(self.rooms.clone());
      }
      Ok(self.rotated.lock().unwrap().clone().unwrap_or_else(|| self.rooms.clone()))
    }
    fn resolve_dialog_rpc(&self, _: &RoomRef, _: &str, _: Option<u8>, _: Option<bool>, presence: Option<tmgr_ipc::chat::DialogPresenceProof>) -> Result<tmgr_ipc::session_ctrl::SessionCtrlRes, String> {
      self.dialog_sent.lock().unwrap().push(presence.map(|p| p.sig));
      if let Some(next) = self.rotate_after_refusal.lock().unwrap().take() {
        *self.rotated.lock().unwrap() = Some(next);
        *self.delay_left.lock().unwrap() = self.rotate_delay;
        return Err("the Touch ID confirmation expired; answer again".into());
      }
      Ok(tmgr_ipc::session_ctrl::SessionCtrlRes::ok_close("req"))
    }
    fn unlock_dialog_presence(&self, runner: DialogRunner<'_>, c: &tmgr_ipc::chat::DialogPresence) -> Result<bool, String> {
      if !c.fps.iter().any(|f| f == "d") {
        return Ok(false);
      }
      super::super::relay::port::verify_dialog_runner(self.expected_fp(runner).as_deref(), runner.machine(), c)?;
      self.calls.lock().unwrap().push("unlock");
      Ok(true)
    }
    fn sign_dialog_presence(&self, runner: DialogRunner<'_>, c: &tmgr_ipc::chat::DialogPresence, _: &str, _: &str, _: u8) -> Result<Option<tmgr_ipc::chat::DialogPresenceProof>, String> {
      if !c.fps.iter().any(|f| f == "d") {
        return Ok(None);
      }
      super::super::relay::port::verify_dialog_runner(self.expected_fp(runner).as_deref(), runner.machine(), c)?;
      self.calls.lock().unwrap().push("sign");
      self.signed_nonces.lock().unwrap().push(c.nonce.clone());
      Ok(Some(tmgr_ipc::chat::DialogPresenceProof { device_fp: "d".repeat(64), sig: c.nonce.clone() }))
    }
    fn can_confirm_dialog(&self, runner: DialogRunner<'_>, c: &tmgr_ipc::chat::DialogPresence) -> bool {
      *self.can_confirm_calls.lock().unwrap() += 1;
      c.fps.iter().any(|f| f == "d") && super::super::relay::port::verify_dialog_runner(self.expected_fp(runner).as_deref(), runner.machine(), c).is_ok()
    }
    fn bound_runner_fp(&self, _: &str) -> Option<String> {
      self.bound_fp.clone()
    }
    fn is_trusted_runner(&self, device: &str, fp: &str) -> bool {
      self.trusted_runner.as_ref().is_some_and(|(d, f)| d == device && f == fp)
    }
    fn sign_dialog_presence_unlocked(&self, runner: DialogRunner<'_>, c: &tmgr_ipc::chat::DialogPresence, _: &str, _: &str, _: u8) -> Result<Option<tmgr_ipc::chat::DialogPresenceProof>, String> {
      if !c.fps.iter().any(|f| f == "d") {
        return Ok(None);
      }
      super::super::relay::port::verify_dialog_runner(self.expected_fp(runner).as_deref(), runner.machine(), c)?;
      *self.unlocked_signs.lock().unwrap() += 1;
      self.signed_nonces.lock().unwrap().push(c.nonce.clone());
      Ok(Some(tmgr_ipc::chat::DialogPresenceProof { device_fp: "d".repeat(64), sig: c.nonce.clone() }))
    }
    fn blob_put(&self, _: &RoomRef, _: &str, _: &[u8]) -> Result<(), String> {
      self.calls.lock().unwrap().push("blob");
      Ok(())
    }
    fn history(&self, p: &HistoryParams) -> Result<Vec<ChatMessage>, String> {
      self.calls.lock().unwrap().push("history");
      Ok(vec![msg("r1", 1, p.room.clone())])
    }
    fn search(&self, _: &SearchParams) -> Result<Vec<ChatMessage>, String> {
      Ok(self.hits.clone())
    }
    fn send(&self, p: SendParams) -> Result<ChatMessage, String> {
      self.calls.lock().unwrap().push("send");
      Ok(msg("rs", 9, p.room))
    }
    fn owns(&self, r: &RoomRef) -> bool {
      self.rooms.iter().any(|i| &i.room == r)
    }
    fn answer_poll(&self, _: &str, _: &[tmgr_ipc::chat::PollPick]) -> Result<(), String> {
      self.calls.lock().unwrap().push("poll");
      Ok(())
    }
    fn trust_state(&self) -> Result<TrustState, String> {
      NoRelay.trust_state()
    }
    fn decide_join(&self, _: &str, _: bool) -> Result<(), String> {
      Ok(())
    }
    fn revoke(&self, _: &str) -> Result<(), String> {
      Ok(())
    }
    fn reset_identity(&self) -> Result<(), String> {
      Ok(())
    }
    fn poll_once(&self) -> Result<Vec<ChatMessage>, String> {
      Ok(vec![])
    }
  }

  fn mine() -> RoomRef {
    room(RoomKind::Manager, ME, None)
  }
  fn far_mgr() -> RoomRef {
    room(RoomKind::Manager, FAR, None)
  }
  fn far_sess() -> RoomRef {
    room(RoomKind::Session, FAR, Some("s1"))
  }

  fn build(local: FakeLocal, relay: FakeRelay) -> (CompositeBackend, Arc<FakeLocal>, Arc<FakeRelay>) {
    let (l, r) = (Arc::new(local), Arc::new(relay));
    (CompositeBackend::new(l.clone(), r.clone()), l, r)
  }

  fn relay_with_far() -> FakeRelay {
    FakeRelay { rooms: vec![info(far_mgr()), info(far_sess())], ..Default::default() }
  }

  #[test]
  fn own_manager_room_is_pinned_first_then_relay_rooms() {
    let sess = room(RoomKind::Session, ME, Some("a"));
    let local = FakeLocal { rooms: vec![info(sess.clone()), info(mine())], ..Default::default() };
    let (c, ..) = build(local, relay_with_far());
    let rooms: Vec<RoomRef> = c.rooms().unwrap().into_iter().map(|r| r.room).collect();
    assert_eq!(rooms, vec![mine(), sess, far_mgr(), far_sess()]);
  }

  #[test]
  fn rooms_are_deduped_by_room_ref() {
    let local = FakeLocal { rooms: vec![info(mine())], ..Default::default() };
    let relay = FakeRelay { rooms: vec![info(mine()), info(far_mgr())], ..Default::default() };
    let (c, ..) = build(local, relay);
    assert_eq!(c.rooms().unwrap().len(), 2);
  }

  #[test]
  fn only_relay_rooms_are_marked_not_local() {
    let local = FakeLocal { rooms: vec![info(mine())], ..Default::default() };
    let (c, ..) = build(local, relay_with_far());
    let flags: Vec<(RoomRef, bool)> = c.rooms().unwrap().into_iter().map(|r| (r.room, r.local)).collect();
    assert_eq!(flags, vec![(mine(), true), (far_mgr(), false), (far_sess(), false)]);
  }

  #[test]
  fn a_room_of_another_machine_in_the_local_list_is_not_marked_local() {
    let local = FakeLocal { rooms: vec![info(mine()), info(far_mgr()), info(far_sess())], ..Default::default() };
    let (c, ..) = build(local, FakeRelay::default());
    let flags: Vec<(RoomRef, bool)> = c.rooms().unwrap().into_iter().map(|r| (r.room, r.local)).collect();
    assert_eq!(flags, vec![(mine(), true), (far_mgr(), false), (far_sess(), false)]);
  }

  #[test]
  fn room_info_without_the_local_field_deserializes_as_local() {
    let r: RoomInfo = serde_json::from_str(r#"{"room":{"kind":"manager","machine":"m"},"title":"t"}"#).unwrap();
    assert!(r.local);
  }

  #[test]
  fn local_down_still_lists_relay_rooms() {
    let (c, ..) = build(FakeLocal { down: true, ..Default::default() }, relay_with_far());
    assert_eq!(c.rooms().unwrap().len(), 2);
  }

  #[test]
  fn history_routes_by_machine() {
    let (c, l, r) = build(FakeLocal::default(), relay_with_far());
    let h = |room| HistoryParams { room, before: None, limit: None };
    assert_eq!(c.history(h(mine())).unwrap()[0].id, "l1");
    assert_eq!(c.history(h(far_sess())).unwrap()[0].id, "r1");
    assert_eq!(*l.calls.lock().unwrap(), ["history"]);
    assert_eq!(*r.calls.lock().unwrap(), ["history"]);
  }

  #[test]
  fn poll_answers_route_by_machine() {
    let (c, l, r) = build(FakeLocal::default(), relay_with_far());
    let picks = [tmgr_ipc::chat::PollPick { question_idx: 0, choices: vec![0], other: None }];
    c.poll_answer(&mine(), "poll_x", &picks).unwrap();
    c.poll_answer(&far_mgr(), "poll_x", &picks).unwrap();
    assert_eq!(*l.calls.lock().unwrap(), ["poll"]);
    assert_eq!(*r.calls.lock().unwrap(), ["poll"]);
    let other = room(RoomKind::Manager, "mx_none", None);
    assert_eq!(c.poll_answer(&other, "poll_x", &picks).unwrap_err(), "unknown room");
  }

  #[test]
  fn unknown_remote_room_is_an_error() {
    let (c, ..) = build(FakeLocal::default(), FakeRelay::default());
    let other = room(RoomKind::Session, "mx_none", Some("z"));
    assert_eq!(c.history(HistoryParams { room: other.clone(), before: None, limit: None }).unwrap_err(), "unknown room");
    assert!(c.send(params(other.clone())).is_err());
    assert!(c.commands(&other).is_err());
  }

  #[test]
  fn blobs_go_to_the_runner_that_owns_the_room() {
    let (c, l, r) = build(FakeLocal::default(), relay_with_far());
    c.blob_put(&mine(), "sha", b"x").unwrap();
    assert_eq!(l.calls.lock().unwrap().as_slice(), ["blob"]);
    assert!(r.calls.lock().unwrap().is_empty());
    c.blob_put(&far_mgr(), "sha", b"x").unwrap();
    assert_eq!(l.calls.lock().unwrap().len(), 1);
    assert_eq!(r.calls.lock().unwrap().as_slice(), ["blob"]);
  }

  #[test]
  fn blobs_still_go_to_the_relay_when_the_local_runner_is_down() {
    let (c, l, r) = build(FakeLocal { down: true, ..Default::default() }, relay_with_far());
    c.blob_put(&far_mgr(), "sha", b"x").unwrap();
    assert!(l.calls.lock().unwrap().is_empty());
    assert_eq!(r.calls.lock().unwrap().as_slice(), ["blob"]);
  }

  #[test]
  fn send_goes_to_the_owning_side() {
    let (c, l, r) = build(FakeLocal::default(), relay_with_far());
    assert_eq!(c.send(params(far_sess())).unwrap().id, "rs");
    assert_eq!(c.send(params(mine())).unwrap().id, "ls");
    assert_eq!(*r.calls.lock().unwrap(), ["send"]);
    assert_eq!(*l.calls.lock().unwrap(), ["send"]);
  }

  #[test]
  fn local_down_makes_local_room_unreachable() {
    let (c, ..) = build(FakeLocal { down: true, ..Default::default() }, relay_with_far());
    assert!(c.send(params(mine())).is_err());
  }

  #[test]
  fn unscoped_search_merges_dedupes_sorts_and_limits() {
    let local = FakeLocal { hits: vec![msg("a", 1, mine()), msg("dup", 5, mine())], ..Default::default() };
    let relay = FakeRelay { hits: vec![msg("dup", 5, far_mgr()), msg("b", 9, far_mgr()), msg("c", 3, far_mgr())], ..relay_with_far() };
    let (c, ..) = build(local, relay);
    let q = |limit| SearchParams { query: "x".into(), room: None, limit };
    let ids: Vec<String> = c.search(q(None)).unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(ids, ["b", "dup", "c", "a"]);
    assert_eq!(c.search(q(Some(2))).unwrap().len(), 2);
  }

  #[test]
  fn scoped_search_goes_to_one_side_and_survives_local_down() {
    let relay = FakeRelay { hits: vec![msg("b", 9, far_mgr())], ..relay_with_far() };
    let (c, ..) = build(FakeLocal { down: true, ..Default::default() }, relay);
    let scoped = SearchParams { query: "x".into(), room: Some(far_mgr()), limit: None };
    assert_eq!(c.search(scoped).unwrap().len(), 1);
    let all = SearchParams { query: "x".into(), room: None, limit: None };
    assert_eq!(c.search(all).unwrap().len(), 1);
  }

  #[test]
  fn queue_is_read_and_cancelled_only_on_this_machine() {
    let local = FakeLocal { queue: vec!["q1".into()], ..Default::default() };
    let (c, l, r) = build(local, relay_with_far());
    assert_eq!(c.queued(&mine()).unwrap(), ["q1"]);
    assert!(c.cancel(&mine(), "q1").unwrap());
    assert!(c.queued(&far_sess()).unwrap().is_empty());
    assert!(c.cancel(&far_sess(), "q1").is_err());
    assert_eq!(*l.calls.lock().unwrap(), ["queued", "cancel"]);
    assert!(r.calls.lock().unwrap().is_empty());
  }

  #[test]
  fn queue_reasons_come_only_from_this_machine() {
    let (c, l, _) = build(FakeLocal::default(), relay_with_far());
    assert_eq!(c.queued_why(&mine()).unwrap()["q1"], "turn");
    assert!(c.queued_why(&far_sess()).unwrap().is_empty());
    assert_eq!(*l.calls.lock().unwrap(), ["queued_why"]);
  }

  #[test]
  fn commands_depend_on_room_kind() {
    let (c, ..) = build(FakeLocal::default(), relay_with_far());
    assert!(c.commands(&mine()).unwrap().iter().any(|x| x.name == "/summary"));
    assert!(c.commands(&far_sess()).unwrap().iter().any(|x| x.name == "/compact"));
  }

  #[test]
  fn stop_and_remove_are_local_only() {
    let (c, l, _) = build(FakeLocal::default(), relay_with_far());
    let mine_sess = room(RoomKind::Session, ME, Some("s_abcdefghij"));
    assert!(c.stop(&mine_sess, false).unwrap().exited);
    assert!(c.stop(&mine_sess, true).unwrap().exited);
    c.remove(&mine_sess).unwrap();
    assert_eq!(*l.calls.lock().unwrap(), ["stop", "force", "remove"]);
    assert!(c.stop(&far_sess(), false).is_err());
    assert!(c.stop(&far_sess(), true).is_err());
    let unknown = room(RoomKind::Session, "mx_none", Some("z"));
    assert_eq!(c.remove(&unknown).unwrap_err(), "unknown room");
    assert_eq!(l.calls.lock().unwrap().len(), 3);
  }

  #[test]
  fn rename_routes_local_and_relay_by_machine() {
    let (c, l, r) = build(FakeLocal::default(), relay_with_far());
    c.rename(&room(RoomKind::Session, ME, Some("s_abcdefghij")), "x").unwrap();
    c.rename(&far_sess(), "far name").unwrap();
    assert_eq!(*l.calls.lock().unwrap(), ["rename"]);
    assert_eq!(*r.renamed.lock().unwrap(), ["far name"]);
  }

  #[test]
  fn interrupt_routes_local_to_the_runner_and_far_rooms_over_the_relay() {
    let (c, l, _) = build(FakeLocal::default(), relay_with_far());
    c.interrupt(&room(RoomKind::Session, ME, Some("s_abcdefghij"))).unwrap();
    assert_eq!(*l.calls.lock().unwrap(), ["interrupt"]);
    assert!(c.interrupt(&far_sess()).is_err());
    assert_eq!(l.calls.lock().unwrap().len(), 1);
  }

  #[test]
  fn lifecycle_routes_local_to_the_runner_and_far_rooms_over_the_relay() {
    use tmgr_ipc::session_ctrl::SessionCtrlOp as Wire;
    let relay = FakeRelay { ctrl_on: true, ctrl_session: Some("s_newfar".into()), ..relay_with_far() };
    let (c, l, r) = build(FakeLocal::default(), relay);
    let mine_sess = room(RoomKind::Session, ME, Some("s_abcdefghij"));
    assert_eq!(c.lifecycle(&mine_sess, LifecycleOp::Restart, LifecycleOpts::default()).unwrap().session.as_deref(), Some("s_newlocal"));
    assert_eq!(*l.calls.lock().unwrap(), ["lifecycle"]);
    assert!(r.ctrl_ops.lock().unwrap().is_empty());
    for (op, wire) in [(LifecycleOp::Resume, Wire::Resume), (LifecycleOp::Restart, Wire::Restart), (LifecycleOp::Fork, Wire::Fork)] {
      let got = c.lifecycle(&far_sess(), op, LifecycleOpts::default()).unwrap();
      assert_eq!(got, room(RoomKind::Session, FAR, Some("s_newfar")));
      assert_eq!(r.ctrl_ops.lock().unwrap().last(), Some(&wire));
    }
    assert_eq!(l.calls.lock().unwrap().len(), 1);
  }

  #[test]
  fn relay_lifecycle_without_a_session_in_the_reply_is_malformed() {
    let (c, ..) = build(FakeLocal::default(), FakeRelay { ctrl_on: true, ..relay_with_far() });
    assert_eq!(c.lifecycle(&far_sess(), LifecycleOp::Resume, LifecycleOpts::default()).unwrap_err(), "malformed response from remote runner");
  }

  #[test]
  fn remove_of_a_far_room_goes_over_the_relay_as_close() {
    let (c, l, r) = build(FakeLocal::default(), FakeRelay { ctrl_on: true, ..relay_with_far() });
    c.remove(&far_sess()).unwrap();
    assert_eq!(*r.ctrl_ops.lock().unwrap(), [tmgr_ipc::session_ctrl::SessionCtrlOp::Close]);
    assert!(l.calls.lock().unwrap().is_empty());
  }

  #[test]
  fn local_rooms_get_lifecycle_flags_from_their_state_and_agent() {
    let flags = |r: &RoomInfo| (r.can_resume, r.can_restart, r.can_fork, r.can_close);
    let mut running = info(room(RoomKind::Session, ME, Some("a")));
    running.agent = Some("claude-code".into());
    running.state = Some("working".into());
    let mut exited = info(room(RoomKind::Session, ME, Some("b")));
    exited.agent = Some("cursor-agent".into());
    exited.state = Some("exited".into());
    let local = FakeLocal { rooms: vec![info(mine()), running, exited], ..Default::default() };
    let (c, ..) = build(local, FakeRelay::default());
    let rooms = c.rooms().unwrap();
    let by = |s: &str| rooms.iter().find(|r| r.room.session.as_deref() == Some(s)).unwrap();
    assert_eq!(flags(by("a")), (false, true, true, false));
    assert_eq!(flags(by("b")), (true, false, false, true));
    assert_eq!(flags(rooms.iter().find(|r| r.room.kind == RoomKind::Manager).unwrap()), (false, false, false, false));
  }

  #[test]
  fn relay_rename_errors_become_readable() {
    let relay = FakeRelay { rename_err: Some("a session is already named \"x\"".into()), ..relay_with_far() };
    let (c, ..) = build(FakeLocal::default(), relay);
    assert_eq!(c.rename(&far_sess(), "x").unwrap_err(), "Another chat already has this name.");
  }

  fn forged(id: &str) -> ChatMessage {
    ChatMessage {
      mention: Some(crate::manager::backend::MentionRef { id: id.into(), target: mine(), target_title: "t".into(), state: "answered".into(), hop: 1, reason: None }),
      ..msg(id, 1, far_mgr())
    }
  }

  #[test]
  fn relay_rows_never_carry_a_mention() {
    let relay = FakeRelay { hits: vec![forged("r1")], ..relay_with_far() };
    let (c, ..) = build(FakeLocal::default(), relay);
    assert!(c.search(SearchParams { query: "x".into(), room: None, limit: None }).unwrap().iter().all(|m| m.mention.is_none()));
    assert!(c.search(SearchParams { query: "x".into(), room: Some(far_mgr()), limit: None }).unwrap().iter().all(|m| m.mention.is_none()));
    assert!(without_mention(forged("r2")).mention.is_none());
  }

  #[test]
  fn relay_rooms_never_advertise_mention_targets() {
    let target = crate::manager::backend::MentionTarget { ok: true, reason: None, risky: false };
    let relay = FakeRelay { rooms: vec![RoomInfo { mention: Some(target), unrestricted: true, ..info(far_sess()) }], ..Default::default() };
    let (c, ..) = build(FakeLocal::default(), relay);
    let rooms = c.rooms().unwrap();
    assert!(rooms[0].mention.is_none() && !rooms[0].unrestricted);
  }

  #[test]
  fn relay_room_previews_never_carry_a_mention() {
    let relay = FakeRelay { rooms: vec![RoomInfo { last: Some(forged("r1")), ..info(far_sess()) }], ..Default::default() };
    let (c, ..) = build(FakeLocal::default(), relay);
    let rooms = c.rooms().unwrap();
    assert!(rooms[0].last.as_ref().is_some_and(|m| m.mention.is_none()));
  }

  #[test]
  fn mentions_and_injection_are_local_only() {
    let (c, l, r) = build(FakeLocal::default(), relay_with_far());
    let req = crate::manager::backend::MentionReq { target: mine(), confirmed_risky: false };
    assert!(c.send(SendParams { mention: Some(req.clone()), ..params(far_mgr()) }).is_err());
    c.send(SendParams { mention: Some(req), ..params(mine()) }).unwrap();
    c.mention_inject(&mine(), "m_1", true).unwrap();
    assert!(c.mention_inject(&far_sess(), "m_1", true).is_err());
    assert_eq!(*l.calls.lock().unwrap(), ["send", "inject"]);
    assert!(r.calls.lock().unwrap().is_empty());
  }

  #[test]
  fn draft_actions_route_to_local_and_refuse_remote_rooms() {
    let (c, l, r) = build(FakeLocal::default(), relay_with_far());
    c.submit_draft(&mine(), "0123456789abcdef").unwrap();
    c.clear_draft(&mine(), "0123456789abcdef").unwrap();
    assert!(c.submit_draft(&far_sess(), "0123456789abcdef").is_err());
    assert!(c.clear_draft(&far_sess(), "0123456789abcdef").is_err());
    assert_eq!(*l.calls.lock().unwrap(), ["submit_draft", "clear_draft"]);
    assert!(r.calls.lock().unwrap().is_empty());
  }

  #[test]
  fn question_actions_route_to_local_and_refuse_remote_rooms() {
    let (c, l, r) = build(FakeLocal::default(), relay_with_far());
    c.dismiss_question(&mine(), "0123456789ab").unwrap();
    assert_eq!(c.dismiss_all_questions(&mine()).unwrap(), 2);
    assert!(c.dismiss_question(&far_sess(), "0123456789ab").is_err());
    assert!(c.dismiss_all_questions(&far_sess()).is_err());
    assert_eq!(*l.calls.lock().unwrap(), ["dismiss_question", "dismiss_all_questions"]);
    assert!(r.calls.lock().unwrap().is_empty());
  }

  fn dialog_room(nonce: &str, fps: &[&str]) -> RoomInfo {
    dialog_room_on(far_sess(), FAR, &runner_fp(), nonce, fps)
  }

  fn runner_fp() -> String {
    "c".repeat(64)
  }

  fn dialog_room_on(r: RoomRef, runner_id: &str, fp: &str, nonce: &str, fps: &[&str]) -> RoomInfo {
    let mut i = info(r);
    i.active_dialog = Some(tmgr_ipc::chat::InteractiveDialog {
      dialog_id: "0123456789abcdef".into(),
      title: "t".into(),
      body: None,
      warning: None,
      question: "q".into(),
      options: vec![],
      cancelable: true,
      dangerous: true,
      presence: Some(tmgr_ipc::chat::DialogPresence { runner_id: runner_id.into(), runner_fp: fp.into(), nonce: nonce.into(), exp_ms: 9, fps: fps.iter().map(|f| (*f).to_owned()).collect() }),
    });
    i
  }

  const DID: &str = "0123456789abcdef";

  #[test]
  fn a_dialog_answer_is_signed_from_the_backend_challenge_and_cancel_is_not() {
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room("n1", &["d"])], bound_fp: Some(runner_fp()), ..Default::default() };
    let (c, _, r) = build(FakeLocal::default(), relay);
    c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap();
    c.resolve_dialog(&far_sess(), DID, None, Some(true)).unwrap();
    assert_eq!(*r.dialog_sent.lock().unwrap(), vec![Some("n1".to_owned()), None]);
    assert_eq!(*r.calls.lock().unwrap(), ["unlock", "sign"]);
  }

  #[test]
  fn a_dialog_answer_without_a_challenge_or_without_this_desktop_goes_unsigned() {
    let relay = FakeRelay { rooms: vec![info(far_mgr()), info(far_sess())], ..Default::default() };
    let (c, _, r) = build(FakeLocal::default(), relay);
    c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap();
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room("n1", &["e"])], ..Default::default() };
    let (c, _, r2) = build(FakeLocal::default(), relay);
    c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap();
    assert_eq!(*r.dialog_sent.lock().unwrap(), vec![None]);
    assert_eq!(*r2.dialog_sent.lock().unwrap(), vec![None]);
    assert!(r2.signed_nonces.lock().unwrap().is_empty());
  }

  #[test]
  fn a_presence_refusal_retries_once_with_the_rotated_challenge() {
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room("n1", &["d"])], rotate_after_refusal: Mutex::new(Some(vec![info(far_mgr()), dialog_room("n2", &["d"])])), bound_fp: Some(runner_fp()), ..Default::default() };
    let (c, _, r) = build(FakeLocal::default(), relay);
    c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap();
    assert_eq!(*r.dialog_sent.lock().unwrap(), vec![Some("n1".to_owned()), Some("n2".to_owned())]);
    assert_eq!(*r.calls.lock().unwrap(), ["unlock", "sign"]);
    assert_eq!(*r.unlocked_signs.lock().unwrap(), 1);
  }

  #[test]
  fn a_retry_waits_for_the_relay_to_deliver_the_rotated_challenge() {
    let relay = FakeRelay {
      rooms: vec![info(far_mgr()), dialog_room("n1", &["d"])],
      bound_fp: Some(runner_fp()),
      rotate_after_refusal: Mutex::new(Some(vec![info(far_mgr()), dialog_room("n2", &["d"])])),
      rotate_delay: 3,
      ..Default::default()
    };
    let (mut c, _, r) = build(FakeLocal::default(), relay);
    c.retry_step = Duration::from_millis(5);
    c.retry_wait = Duration::from_millis(500);
    c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap();
    assert_eq!(*r.dialog_sent.lock().unwrap(), vec![Some("n1".to_owned()), Some("n2".to_owned())]);
    assert_eq!(*r.unlocked_signs.lock().unwrap(), 1);
  }

  #[test]
  fn rooms_keep_the_challenge_only_when_this_desktop_can_confirm() {
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room("n1", &["d"])], ..far_bound() };
    let (c, _, _) = build(FakeLocal::default(), relay);
    assert!(c.rooms().unwrap().iter().find_map(|r| r.active_dialog.as_ref()).unwrap().presence.is_some());
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room("n1", &["e"])], ..far_bound() };
    let (c, _, r) = build(FakeLocal::default(), relay);
    assert!(c.rooms().unwrap().iter().find_map(|r| r.active_dialog.as_ref()).unwrap().presence.is_none());
    assert!(r.rooms().unwrap().iter().find_map(|r| r.active_dialog.as_ref()).unwrap().presence.is_some());
  }

  #[test]
  fn rooms_strip_presence_when_the_runner_check_fails() {
    let relay_cases = [
      (dialog_room_on(far_sess(), "mx_0a", &runner_fp(), "n1", &["d"]), Some(runner_fp())),
      (dialog_room_on(far_sess(), FAR, &"e".repeat(64), "n1", &["d"]), Some(runner_fp())),
      (dialog_room("n1", &["d"]), None),
    ];
    for (room, bound_fp) in relay_cases {
      let relay = FakeRelay { rooms: vec![info(far_mgr()), room], bound_fp, ..Default::default() };
      let (c, _, _) = build(FakeLocal::default(), relay);
      assert!(c.rooms().unwrap().iter().find_map(|r| r.active_dialog.as_ref()).unwrap().presence.is_none());
    }

    let ok_local = FakeLocal { rooms: vec![info(mine()), dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"])], relay_self: local_self(&runner_fp()), ..Default::default() };
    let (c, _, _) = build(ok_local, local_trusted());
    assert!(c.rooms().unwrap().iter().find_map(|r| r.active_dialog.as_ref()).unwrap().presence.is_some());

    let local_cases = [
      (dialog_room_on(my_sess(), FAR, &runner_fp(), "n1", &["d"]), local_self(&runner_fp()), local_trusted()),
      (dialog_room_on(my_sess(), ME, &"e".repeat(64), "n1", &["d"]), local_self(&runner_fp()), local_trusted()),
      (dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"]), None, local_trusted()),
      (dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"]), local_self(&runner_fp()), FakeRelay::default()),
      (dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"]), local_self(&runner_fp()), FakeRelay { bound_device: Some("dev-other".into()), ..local_trusted() }),
    ];
    for (room, relay_self, relay) in local_cases {
      let local = FakeLocal { rooms: vec![info(mine()), room], relay_self, ..Default::default() };
      let (c, _, _) = build(local, relay);
      assert!(c.rooms().unwrap().iter().find_map(|r| r.active_dialog.as_ref()).unwrap().presence.is_none());
    }
  }

  #[test]
  fn resolve_dialog_checks_runner_on_unlock_without_a_separate_can_confirm_call() {
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room_on(far_sess(), "mx_0a", &runner_fp(), "n1", &["d"])], ..far_bound() };
    let (c, _, r) = build(FakeLocal::default(), relay);
    assert!(c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap_err().contains("runner"));
    assert_eq!(*r.can_confirm_calls.lock().unwrap(), 0);
    assert!(r.calls.lock().unwrap().is_empty());
  }

  #[test]
  fn a_presence_refusal_with_an_unchanged_challenge_is_returned() {
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room("n1", &["d"])], rotate_after_refusal: Mutex::new(Some(vec![info(far_mgr()), dialog_room("n1", &["d"])])), bound_fp: Some(runner_fp()), ..Default::default() };
    let (mut c, _, r) = build(FakeLocal::default(), relay);
    c.retry_wait = Duration::from_millis(30);
    c.retry_step = Duration::from_millis(5);
    assert!(c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap_err().contains("Touch ID"));
    assert_eq!(r.dialog_sent.lock().unwrap().len(), 1);
  }

  fn far_bound() -> FakeRelay {
    FakeRelay { bound_fp: Some(runner_fp()), ..Default::default() }
  }

  #[test]
  fn a_relay_challenge_for_another_runner_is_refused_before_touch_id() {
    let cases = [
      (dialog_room_on(far_sess(), "mx_0a", &runner_fp(), "n1", &["d"]), Some(runner_fp())),
      (dialog_room_on(far_sess(), FAR, &"e".repeat(64), "n1", &["d"]), Some(runner_fp())),
      (dialog_room("n1", &["d"]), None),
    ];
    for (room, bound_fp) in cases {
      let relay = FakeRelay { rooms: vec![info(far_mgr()), room], bound_fp, ..Default::default() };
      let (c, _, r) = build(FakeLocal::default(), relay);
      let e = c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap_err();
      assert!(e.contains("runner"), "{e}");
      assert!(r.calls.lock().unwrap().is_empty());
      assert!(r.dialog_sent.lock().unwrap().is_empty());
      assert!(r.signed_nonces.lock().unwrap().is_empty());
    }
  }

  #[test]
  fn a_rotated_relay_challenge_for_another_runner_is_not_signed() {
    let rotated = vec![info(far_mgr()), dialog_room_on(far_sess(), "mx_0a", &runner_fp(), "n2", &["d"])];
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room("n1", &["d"])], rotate_after_refusal: Mutex::new(Some(rotated)), ..far_bound() };
    let (c, _, r) = build(FakeLocal::default(), relay);
    assert!(c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap_err().contains("runner"));
    assert_eq!(*r.dialog_sent.lock().unwrap(), vec![Some("n1".to_owned())]);
    assert_eq!(*r.unlocked_signs.lock().unwrap(), 0);
  }

  #[test]
  fn a_relay_challenge_that_turns_foreign_after_touch_id_is_not_signed() {
    let foreign = vec![info(far_mgr()), dialog_room_on(far_sess(), "mx_0a", &runner_fp(), "n1", &["d"])];
    let relay = FakeRelay { rooms: vec![info(far_mgr()), dialog_room("n1", &["d"])], rotated: Mutex::new(Some(foreign)), delay_left: Mutex::new(1), ..far_bound() };
    let (c, _, r) = build(FakeLocal::default(), relay);
    assert!(c.resolve_dialog(&far_sess(), DID, Some(0), None).unwrap_err().contains("runner"));
    assert_eq!(*r.calls.lock().unwrap(), ["unlock"]);
    assert!(r.dialog_sent.lock().unwrap().is_empty());
  }

  fn my_sess() -> RoomRef {
    room(RoomKind::Session, ME, Some("s1"))
  }

  fn local_self(fp: &str) -> Option<tmgr_ipc::chat::RelaySelf> {
    Some(tmgr_ipc::chat::RelaySelf { id: ME.into(), device_id: "dev-me".into(), fp: fp.into() })
  }

  fn local_trusted() -> FakeRelay {
    FakeRelay { trusted_runner: Some(("dev-me".into(), runner_fp())), ..Default::default() }
  }

  #[test]
  fn a_local_challenge_for_this_runner_is_signed() {
    let local = FakeLocal { rooms: vec![info(mine()), dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"])], relay_self: local_self(&runner_fp()), ..Default::default() };
    let (c, l, r) = build(local, local_trusted());
    c.resolve_dialog(&my_sess(), DID, Some(0), None).unwrap();
    assert_eq!(*l.dialog_sent.lock().unwrap(), vec![Some("n1".to_owned())]);
    assert_eq!(*r.calls.lock().unwrap(), ["unlock", "sign"]);
  }

  #[test]
  fn a_local_challenge_for_another_runner_is_refused_before_touch_id() {
    let other_self = Some(tmgr_ipc::chat::RelaySelf { id: FAR.into(), device_id: "dev-me".into(), fp: runner_fp() });
    let cases = [
      (dialog_room_on(my_sess(), FAR, &runner_fp(), "n1", &["d"]), local_self(&runner_fp()), local_trusted()),
      (dialog_room_on(my_sess(), ME, &"e".repeat(64), "n1", &["d"]), local_self(&runner_fp()), local_trusted()),
      (dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"]), None, local_trusted()),
      (dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"]), other_self, local_trusted()),
      (dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"]), local_self(&runner_fp()), FakeRelay::default()),
      (dialog_room_on(my_sess(), ME, &runner_fp(), "n1", &["d"]), local_self(&runner_fp()), FakeRelay { bound_device: Some("dev-other".into()), ..local_trusted() }),
    ];
    for (room, relay_self, relay) in cases {
      let local = FakeLocal { rooms: vec![info(mine()), room], relay_self, ..Default::default() };
      let (c, l, r) = build(local, relay);
      let e = c.resolve_dialog(&my_sess(), DID, Some(0), None).unwrap_err();
      assert!(e.contains("runner"), "{e}");
      assert!(r.calls.lock().unwrap().is_empty());
      assert!(l.dialog_sent.lock().unwrap().is_empty());
    }
  }

  #[test]
  fn stored_rooms_without_drafts_strips_active_dialog_for_persistence() {
    let dialog = tmgr_ipc::chat::InteractiveDialog {
      dialog_id: "0123456789abcdef".into(),
      title: "Bash command".into(),
      body: Some("rm -rf ./tmp".into()),
      warning: Some("Dangerous rm".into()),
      question: "Do you want to proceed?".into(),
      options: vec![tmgr_ipc::chat::InteractiveDialogOption {
        index: 0,
        key: "1".into(),
        label: "Yes".into(),
        selected: true,
      }],
      cancelable: true,
      dangerous: true,
      presence: None,
    };
    let stored = crate::manager::relay::rooms::StoredRooms {
      from: "runner-1".into(),
      from_fp: None,
      index: crate::manager::relay::rooms::RoomsIndex {
        v: 1,
        machine: "mx_0123456789abcdef".into(),
        machine_label: "Studio".into(),
        role: "top".into(),
        followers: vec![],
        rooms: vec![crate::manager::relay::rooms::IndexRoom {
          room: RoomRef { kind: RoomKind::Session, machine: "mx_0123456789abcdef".into(), session: Some("s_abcdefghij".into()) },
          title: "dev".into(),
          state: Some("blocked".into()),
          context_pct: None,
          last_ts: Some(100),
          agent: Some("claude-code".into()),
          context_tokens: None,
          model: None,
          effort: None,
          effort_options: None,
          switch_available: false,
          terminal_draft: None,
          questions: vec![],
          artifact_count: None,
          active_dialog: Some(dialog),
          capture_blocked: None,
          limit_hit: None,
          switch_bypass: false,
      no_sandbox: false,
      bypass: false,
          manager_running: None,
          handoff_from: None,
        }],
        activity: true,
        blob: true,
        artifacts: true,
        session_ctrl: true,
        session_rename: false,
        session_interrupt: false,
        session_lifecycle: false,
        switch_models: Default::default(),
        folders: true,
        can_pty: false,
        manager_pty: false,
      },
    };
    assert!(stored.index.is_valid());
    let stripped = stored.without_drafts();
    assert!(stripped.index.rooms[0].active_dialog.is_none());
  }
}
