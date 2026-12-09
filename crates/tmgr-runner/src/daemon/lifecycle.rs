use super::*;
use tmgr_ipc::chat::{RoomKind, RoomRef};

const RESTART_RETRY_MS: u64 = 5_000;
const RESTART_POLL_MS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifecycle {
    Resume,
    Restart,
    Fork,
    Close,
}

fn plain_resume(meta: &Meta) -> ResumeParams {
    ResumeParams {
        id: meta.id.clone(),
        cols: meta.cols,
        rows: meta.rows,
        permission_mode: None,
        no_sandbox: None,
        agent_session_id: None,
        origin: None,
    }
}

impl Runner {
    pub(super) fn run_lifecycle(
        self: &Arc<Self>,
        room: &RoomRef,
        op: Lifecycle,
        exp_ms: u64,
    ) -> Result<Option<String>, ApiErr> {
        if room.kind != RoomKind::Session {
            return Err(api(
                ErrorCode::InvalidParams,
                "lifecycle requires a session room",
            ));
        }
        if room.machine != self.chat.machine() {
            return Err(api(
                ErrorCode::Forbidden,
                "lifecycle is available for local sessions only",
            ));
        }
        let Some(id) = room.session.as_deref() else {
            return Err(api(ErrorCode::InvalidParams, "missing session id"));
        };
        let Some(s) = self.session(id) else {
            return Err(api(ErrorCode::NotFound, "session not found"));
        };
        if s.info().manager {
            return Err(api(
                ErrorCode::Forbidden,
                "the manager session cannot be changed from chat",
            ));
        }
        let info = s.info();
        if info.kind == Some(SessionKind::Shell) {
            return Err(api(
                ErrorCode::Forbidden,
                "Shell sessions can't be controlled from chat.",
            ));
        }
        if info.origin.is_some() {
            return Err(api(
                ErrorCode::Forbidden,
                "Link sessions can't be controlled from chat.",
            ));
        }
        if info.profile.is_none() {
            return Err(api(
                ErrorCode::Forbidden,
                "Only agent sessions can be resumed, restarted, forked or closed from chat.",
            ));
        }
        match op {
            Lifecycle::Close => {
                if !s.is_exited() {
                    return Err(api(
                        ErrorCode::Forbidden,
                        "Stop the chat first. Only a stopped chat can be deleted.",
                    ));
                }
                self.remove(id)?;
                restore::forget(&self.intents(), id);
                Ok(None)
            }
            Lifecycle::Resume => self.lifecycle_resume(&s).map(Some),
            Lifecycle::Restart => self.lifecycle_restart(&s, exp_ms).map(Some),
            Lifecycle::Fork => self.lifecycle_fork(&s).map(Some),
        }
    }

    fn lifecycle_resume(self: &Arc<Self>, s: &Session) -> Result<String, ApiErr> {
        if !s.is_exited() {
            return Err(api(ErrorCode::Busy, "the session is still running"));
        }
        let q = plain_resume(&lock(&s.inner).meta);
        self.resume_session(&q).map(|r| r.session.id)
    }

    fn lifecycle_restart(self: &Arc<Self>, s: &Session, exp_ms: u64) -> Result<String, ApiErr> {
        if s.is_exited() {
            return self.lifecycle_resume(s);
        }
        let meta = lock(&s.inner).meta.clone();
        if let Some(profile) = meta.profile.as_deref() {
            self.check_resume_allowed(&meta, profile, false, &plain_resume(&meta))?;
        }
        if !self.stop_ladder(s, exp_ms) && !self.wait_session_exit(s, RESTART_RETRY_MS, exp_ms) {
            return Err(api(
                ErrorCode::Busy,
                "could not stop the session, nothing was restarted",
            ));
        }
        let end = Instant::now() + Duration::from_millis(RESTART_RETRY_MS);
        loop {
            match self.lifecycle_resume(s) {
                Err(e)
                    if e.code == ErrorCode::Busy && Instant::now() < end && now_ms() < exp_ms =>
                {
                    thread::sleep(Duration::from_millis(RESTART_POLL_MS));
                }
                Err(e) => {
                    return Err(api(e.code, format!("stopped, not restarted: {}", e.msg)));
                }
                Ok(id) => return Ok(id),
            }
        }
    }

    fn lifecycle_fork(self: &Arc<Self>, s: &Session) -> Result<String, ApiErr> {
        let meta = lock(&s.inner).meta.clone();
        let (profile, _) = fork_profile(&meta)?;
        let agent_id = self.pick_fork_id(&meta, &profile)?;
        self.fork_session(ForkParams {
            id: meta.id,
            agent_id,
            name: None,
            cols: meta.cols,
            rows: meta.rows,
            origin: None,
        })
        .map(|r| r.session.id)
    }
}
