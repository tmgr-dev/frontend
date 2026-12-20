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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct LifecycleOpts {
    pub no_sandbox: bool,
    pub bypass: bool,
}

fn resume_params(meta: &Meta, opts: LifecycleOpts) -> Result<ResumeParams, ApiErr> {
    if meta.no_sandbox && !opts.no_sandbox {
        return Err(api(
            ErrorCode::Forbidden,
            "this session ran without the sandbox, so its conversation is in the real home; resume it with --no-sandbox",
        ));
    }
    if opts.no_sandbox && !meta.no_sandbox {
        return Err(api(
            ErrorCode::Forbidden,
            "this session was recorded inside the sandbox home and cannot be moved out; start from it with fork or a new session",
        ));
    }
    let was_bypass = meta.permission_mode.as_deref() == Some("bypass");
    if was_bypass && !opts.bypass {
        return Err(api(
            ErrorCode::Forbidden,
            "this session ran in bypass mode; repeat with --mode bypass",
        ));
    }
    if opts.bypass && !was_bypass {
        return Err(api(
            ErrorCode::Forbidden,
            "cannot escalate a non-bypass session to bypass mode via resume or restart",
        ));
    }
    Ok(ResumeParams {
        id: meta.id.clone(),
        cols: meta.cols,
        rows: meta.rows,
        permission_mode: opts.bypass.then(|| "bypass".to_owned()),
        no_sandbox: opts.no_sandbox.then(tmgr_ipc::api::NoSandbox::default),
        agent_session_id: None,
        origin: None,
    })
}

impl Runner {
    pub(super) fn run_lifecycle(
        self: &Arc<Self>,
        room: &RoomRef,
        op: Lifecycle,
        opts: LifecycleOpts,
        exp_ms: u64,
    ) -> Result<Option<String>, ApiErr> {
        self.run_lifecycle_as(room, op, opts, exp_ms, "daemon")
    }

    pub(super) fn run_lifecycle_as(
        self: &Arc<Self>,
        room: &RoomRef,
        op: Lifecycle,
        opts: LifecycleOpts,
        exp_ms: u64,
        actor: &str,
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
                self.remove_as(id, actor, "user-close")?;
                restore::forget(&self.intents(), id);
                Ok(None)
            }
            Lifecycle::Resume => self.lifecycle_resume(&s, opts, actor).map(Some),
            Lifecycle::Restart => self.lifecycle_restart(&s, opts, exp_ms, actor).map(Some),
            Lifecycle::Fork => self.lifecycle_fork(&s, actor).map(Some),
        }
    }

    fn lifecycle_resume(
        self: &Arc<Self>,
        s: &Session,
        opts: LifecycleOpts,
        actor: &str,
    ) -> Result<String, ApiErr> {
        if !s.is_exited() {
            return Err(api(ErrorCode::Busy, "the session is still running"));
        }
        let q = resume_params(&lock(&s.inner).meta, opts)?;
        self.resume_session_as(&q, None, actor, "session-resume")
            .map(|r| r.session.id)
    }

    fn lifecycle_restart(
        self: &Arc<Self>,
        s: &Session,
        opts: LifecycleOpts,
        exp_ms: u64,
        actor: &str,
    ) -> Result<String, ApiErr> {
        if s.is_exited() {
            return self.lifecycle_resume(s, opts, actor);
        }
        let meta = lock(&s.inner).meta.clone();
        let q = resume_params(&meta, opts)?;
        if let Some(profile) = meta.profile.as_deref() {
            self.check_resume_allowed(&meta, profile, false, &q)?;
        }
        if !self.stop_ladder_as(s, exp_ms, actor, "session-restart")
            && !self.wait_session_exit(s, RESTART_RETRY_MS, exp_ms)
        {
            return Err(api(
                ErrorCode::Busy,
                "could not stop the session, nothing was restarted",
            ));
        }
        let end = Instant::now() + Duration::from_millis(RESTART_RETRY_MS);
        loop {
            match self.lifecycle_resume(s, opts, actor) {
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

    fn lifecycle_fork(self: &Arc<Self>, s: &Session, actor: &str) -> Result<String, ApiErr> {
        let meta = lock(&s.inner).meta.clone();
        let (profile, _) = fork_profile(&meta)?;
        let agent_id = self.pick_fork_id(s, &meta, &profile)?;
        self.fork_session_as(
            ForkParams {
                id: meta.id,
                agent_id,
                name: None,
                cols: meta.cols,
                rows: meta.rows,
                origin: None,
            },
            actor,
            "session-fork",
        )
        .map(|r| r.session.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_restart_validates_flags_before_stopping_even_without_profile() {
        let t = tempfile::tempdir().unwrap();
        let rt = crate::daemon::manager::tests::runner(t.path());
        let (_d, s, _rx) = crate::daemon::tests::lone_session_for("claude-code", 120, 40);
        {
            let mut g = lock(&s.inner);
            g.meta.id = "s_noprofile1".into();
            g.meta.profile = None;
            g.meta.no_sandbox = false;
            g.meta.permission_mode = None;
        }
        assert!(!s.is_exited());
        for opts in [
            LifecycleOpts {
                no_sandbox: true,
                bypass: false,
            },
            LifecycleOpts {
                no_sandbox: false,
                bypass: true,
            },
        ] {
            let e = rt
                .lifecycle_restart(&s, opts, now_ms() + 10_000, "daemon")
                .unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden);
            assert_eq!(s.sig_seq.load(Ordering::SeqCst), 0);
            assert!(!s.is_exited());
        }
        {
            let mut g = lock(&s.inner);
            g.meta.no_sandbox = true;
            g.meta.permission_mode = Some("bypass".into());
        }
        for opts in [
            LifecycleOpts::default(),
            LifecycleOpts {
                no_sandbox: true,
                bypass: false,
            },
            LifecycleOpts {
                no_sandbox: false,
                bypass: true,
            },
        ] {
            let e = rt
                .lifecycle_restart(&s, opts, now_ms() + 10_000, "daemon")
                .unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden);
            assert_eq!(s.sig_seq.load(Ordering::SeqCst), 0);
            assert!(!s.is_exited());
        }
    }
}
