use super::*;
use crate::osc::Mark;
use crate::shell_integration;
use std::ffi::{CStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use tmgr_ipc::api::{
    BlockKind, ProgramRecord, ProgramState, ProgramStatusPush, ShellCommand, ShellCreateParams,
    ShellHistoryEntry, ShellHistoryParams, ShellRevokeParams, ShellState, ShellStatePush,
    ShellSuggest,
};

pub(super) const SHELL_REVOKE_GRACE: Duration = Duration::from_secs(2);

pub(super) struct Aux {
    version: u64,
    at: Instant,
    records: Vec<ProgramRecord>,
    shell: Option<ShellState>,
    last_seq: u64,
}

pub(super) fn program_record(r: &osc::Record) -> ProgramRecord {
    ProgramRecord {
        id: r.id.clone(),
        state: match r.state {
            osc::State::Idle => ProgramState::Idle,
            osc::State::Working => ProgramState::Working,
            osc::State::Done => ProgramState::Done,
            osc::State::Blocked => ProgramState::Blocked,
            osc::State::Error => ProgramState::Error,
        },
        kind: r.kind.map(|k| match k {
            osc::Kind::Permission => BlockKind::Permission,
            osc::Kind::Question => BlockKind::Question,
            osc::Kind::Auth => BlockKind::Auth,
        }),
        progress: r.progress,
        app: r.app.clone(),
        title: r.title.clone(),
        msg: r.msg.clone(),
        updated_ms: r.updated_ms,
    }
}

pub(super) fn shell_state(sh: &ShellRt, screen: &ScreenModel, include_output: bool) -> ShellState {
    let t = &sh.tracker;
    ShellState {
        integration: t.integration,
        at_prompt: t.at_prompt,
        cwd: t.cwd.clone(),
        input_line: t
            .input_anchor
            .filter(|_| t.at_prompt)
            .map(|a| osc::input_line(screen.vt_screen(), a))
            .filter(|l| !l.is_empty()),
        running: t.running.as_ref().map(|c| ShellCommand {
            command: c.command.clone(),
            cwd: c.cwd.clone().unwrap_or_default(),
            exit: None,
            started_ms: c.started_ms,
            duration_ms: None,
            output: None,
            output_truncated: false,
            interactive: false,
        }),
        last: t.last.as_ref().map(|c| ShellCommand {
            command: c.command.clone(),
            cwd: c.cwd.clone().unwrap_or_default(),
            exit: c.exit,
            started_ms: c.started_ms,
            duration_ms: Some(c.duration_ms),
            output: include_output.then(|| c.output.clone()).flatten(),
            output_truncated: include_output && c.output_truncated,
            interactive: c.interactive,
        }),
        suggest: None,
        native_suggest: t.native_suggest,
    }
}

const SUGGEST_PUSH_MIN: Duration = Duration::from_millis(30);

fn suggest_allowed(conn: &Conn, s: &Session) -> bool {
    match conn.client.as_str() {
        CLIENT_CLI | CLIENT_DESKTOP => true,
        CLIENT_WORKER => s.is_shell() && lock(&conn.shell_origins).contains_key(&s.id),
        _ => false,
    }
}

fn suggest_differs(
    prev: Option<&ShellState>,
    suggest: Option<&ShellSuggest>,
    native: bool,
) -> bool {
    prev.is_none_or(|p| p.suggest.as_ref() != suggest || p.native_suggest != native)
}

fn suggest_moved(s: &Session, prev: &Aux, may_suggest: bool) -> bool {
    let i = lock(&s.inner);
    let Some(sh) = i.shell.as_ref() else {
        return false;
    };
    let current = if may_suggest {
        sh.suggest.as_ref()
    } else {
        None
    };
    suggest_differs(prev.shell.as_ref(), current, sh.tracker.native_suggest)
}

pub(super) type SuggestKey = (String, u16, u16, Option<String>);

fn suggest_input(t: &osc::ShellTracker, screen: &vt100::Screen, busy: bool) -> Option<SuggestKey> {
    if !t.integration || !t.at_prompt || t.native_suggest || busy {
        return None;
    }
    if screen.alternate_screen() || screen.scrollback() != 0 {
        return None;
    }
    let (row, col) = screen.cursor_position();
    let (_, cols) = screen.size();
    if (col..cols).any(|c| screen.cell(row, c).is_some_and(|cell| cell.has_contents())) {
        return None;
    }
    let line = osc::input_line(screen, t.input_anchor?);
    (!line.is_empty() && !line.contains('\n')).then(|| (line, row, col, t.cwd.clone()))
}

pub(super) fn refresh_suggest(i: &mut Inner) -> Option<SuggestKey> {
    let busy = i
        .prog
        .records()
        .iter()
        .any(|r| matches!(r.state, osc::State::Working | osc::State::Blocked));
    let sh = i.shell.as_mut()?;
    let key = suggest_input(&sh.tracker, i.screen.vt_screen(), busy);
    if key == sh.suggest_key {
        return None;
    }
    sh.suggest = None;
    sh.suggest_key = key.clone();
    key
}

pub(super) type SuggestFn = Arc<
    dyn Fn(
            &str,
            Option<&str>,
            &crate::shell_history::ShellHistory,
        ) -> Option<crate::suggest::Suggestion>
        + Send
        + Sync,
>;

pub(super) struct SuggestSlot {
    job: Mutex<Option<SuggestKey>>,
    wake: Condvar,
    source: Mutex<SuggestFn>,
}

impl SuggestSlot {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            job: Mutex::new(None),
            wake: Condvar::new(),
            source: Mutex::new(Arc::new(|line, cwd, history| {
                crate::suggest::suggest(line, cwd, history)
            })),
        })
    }

    pub(super) fn enqueue(&self, key: SuggestKey) {
        *lock(&self.job) = Some(key);
        self.wake.notify_one();
    }

    #[cfg(test)]
    pub(super) fn set_source(&self, source: SuggestFn) {
        *lock(&self.source) = source;
    }

    fn next(&self, alive: &Weak<Session>) -> Option<SuggestKey> {
        let mut g = lock(&self.job);
        loop {
            if let Some(k) = g.take() {
                return Some(k);
            }
            if alive.strong_count() == 0 {
                return None;
            }
            g = self
                .wake
                .wait_timeout(g, SUGGEST_IDLE_POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

const SUGGEST_IDLE_POLL: Duration = Duration::from_secs(2);

pub(super) fn spawn_suggest_worker(s: &Arc<Session>) {
    let weak = Arc::downgrade(s);
    let slot = s.suggest_slot.clone();
    let history = s.history.clone();
    let _ = thread::Builder::new()
        .name("tmgr-suggest".into())
        .spawn(move || {
            history.with_entries(|_| ());
            while let Some(key) = slot.next(&weak) {
                let Some(s) = weak.upgrade() else { return };
                let current = lock(&s.inner)
                    .shell
                    .as_ref()
                    .is_some_and(|sh| sh.suggest_key.as_ref() == Some(&key));
                drop(s);
                if !current {
                    continue;
                }
                let source = lock(&slot.source).clone();
                let found = source(&key.0, key.3.as_deref(), &history);
                let Some(s) = weak.upgrade() else { return };
                let stored = {
                    let mut i = lock(&s.inner);
                    match i.shell.as_mut() {
                        Some(sh) if sh.suggest_key.as_ref() == Some(&key) => {
                            sh.suggest = found.map(|f| ShellSuggest {
                                line: key.0.clone(),
                                completion: f.completion,
                                source: f.source,
                                row: key.1,
                                col: key.2,
                            });
                            true
                        }
                        _ => false,
                    }
                };
                if stored {
                    s.version.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
}

pub(super) fn apply_osc(
    i: &mut Inner,
    events: Vec<OscEvent>,
    at: (u64, bool),
    fx: &mut OscFx,
    out: &mut Vec<State>,
) {
    apply_events(i, events, at, fx, out);
    if i.shell.is_some() {
        match i.prog.blocked() {
            Some(r) => {
                let kind = r.kind.map_or("blocked", |k| match k {
                    osc::Kind::Permission => "permission",
                    osc::Kind::Question => "question",
                    osc::Kind::Auth => "auth",
                });
                out.extend(i.det.on_blocked(at.0, "program", kind));
            }
            None => out.extend(i.det.on_unblocked(at.0)),
        }
    }
}

fn apply_events(
    i: &mut Inner,
    events: Vec<OscEvent>,
    (now, live): (u64, bool),
    fx: &mut OscFx,
    out: &mut Vec<State>,
) {
    for ev in events {
        let OscEvent::Mark(mark) = ev else {
            if let OscEvent::Status(report) = ev {
                i.prog.apply(report, now);
            }
            continue;
        };
        let prompt = matches!(mark, Mark::PromptStart { .. });
        let input = matches!(mark, Mark::InputStart);
        if prompt {
            i.prog.on_prompt();
        }
        let Some(sh) = &mut i.shell else { continue };
        let finished = sh.tracker.on_mark(mark, now);
        if input {
            sh.tracker
                .set_input_anchor(Some(i.screen.vt_screen().cursor_position()));
        }
        if let Some(f) = finished.filter(|_| live) {
            fx.finished.push(f);
        }
        if prompt {
            out.extend(i.det.on_shell_prompt(now));
            if live {
                fx.start_cmd = fx.start_cmd.take().or_else(|| sh.start_cmd.take());
            }
        }
    }
}

pub(super) fn shell_client_ok(
    client: &str,
    owner: Option<&Origin>,
    given: Option<&Origin>,
    trusted: impl FnOnce(&Origin) -> bool,
) -> bool {
    match client {
        CLIENT_CLI | CLIENT_DESKTOP => true,
        CLIENT_WORKER => match (owner, given) {
            (Some(o), Some(g)) => o.link == g.link && o.generation == g.generation && trusted(g),
            _ => false,
        },
        _ => false,
    }
}

pub(super) fn origin_param(p: &Value) -> Result<Option<Origin>, ApiErr> {
    match p.get("origin") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|_| api(ErrorCode::InvalidParams, "origin is malformed")),
    }
}

struct Passwd {
    name: String,
    dir: PathBuf,
    shell: PathBuf,
}

fn passwd() -> Option<Passwd> {
    let mut buf = vec![0u8; 8192];
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut res: *mut libc::passwd = std::ptr::null_mut();
    let rc = unsafe {
        libc::getpwuid_r(
            libc::geteuid(),
            &mut pw,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut res,
        )
    };
    if rc != 0 || res.is_null() {
        return None;
    }
    let text = |p: *const libc::c_char| {
        if p.is_null() {
            OsString::new()
        } else {
            OsString::from_vec(unsafe { CStr::from_ptr(p) }.to_bytes().to_vec())
        }
    };
    Some(Passwd {
        name: text(pw.pw_name).to_string_lossy().into_owned(),
        dir: PathBuf::from(text(pw.pw_dir)),
        shell: PathBuf::from(text(pw.pw_shell)),
    })
}

fn executable(p: &Path) -> bool {
    p.is_absolute()
        && fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn login_shell(pw: Option<&Passwd>) -> Option<PathBuf> {
    let from_env = std::env::var_os("SHELL").map(PathBuf::from);
    let fallback = if cfg!(target_os = "macos") {
        PathBuf::from("/bin/zsh")
    } else {
        PathBuf::from("/bin/sh")
    };
    pw.map(|p| p.shell.clone())
        .into_iter()
        .chain(from_env)
        .chain([fallback])
        .find(|p| executable(p))
}

fn hex_nonce() -> Result<String, ApiErr> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| api(ErrorCode::Internal, format!("random source: {e}")))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

struct ShellLaunch {
    argv: Vec<String>,
    env: Vec<(String, String)>,
    nonce: String,
}

fn shell_launch(id: &str, run_dir: &Path) -> Result<ShellLaunch, ApiErr> {
    let pw = passwd();
    let shell = login_shell(pw.as_ref())
        .ok_or_else(|| api(ErrorCode::Internal, "login shell not executable"))?;
    let home = pw
        .as_ref()
        .map(|p| p.dir.clone())
        .filter(|d| d.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|d| d.is_absolute())
        })
        .ok_or_else(|| api(ErrorCode::Internal, "no home directory"))?;
    let user = pw
        .as_ref()
        .map(|p| p.name.clone())
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_default();
    let nonce = hex_nonce()?;
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin:/usr/sbin:/sbin".into());
    let lang = std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into());
    let shell_s = shell.display().to_string();
    let mut env: Vec<(String, String)> = vec![
        ("HOME".into(), home.display().to_string()),
        ("USER".into(), user.clone()),
        ("LOGNAME".into(), user),
        ("SHELL".into(), shell_s.clone()),
        ("PATH".into(), path),
        ("LANG".into(), lang),
        ("TERM".into(), "xterm-256color".into()),
        ("COLORTERM".into(), "truecolor".into()),
        ("TERM_PROGRAM".into(), "tmgr".into()),
        ("TMGR_SHELL_SESSION".into(), id.to_string()),
    ];
    let mut nonce_in_env = true;
    let mut argv = vec![shell_s.clone(), "-l".to_string()];
    if std::env::var("TMGR_SHELL_INTEGRATION").as_deref() != Ok("0") {
        match shell_integration::prepare(run_dir) {
            Ok(integ) => {
                let zdotdir = std::env::var_os("ZDOTDIR").map(PathBuf::from);
                let plan =
                    shell_integration::plan(&shell, &integ, &home, zdotdir.as_deref(), &nonce);
                if plan.integrated {
                    let text = |o: &std::ffi::OsStr| o.to_string_lossy().into_owned();
                    argv = plan.argv.iter().map(|a| text(a)).collect();
                    env.extend(plan.env.iter().map(|(k, v)| (text(k), text(v))));
                    nonce_in_env = plan.nonce_in_env;
                }
            }
            Err(e) => log(&format!("session {id}: shell integration unavailable: {e}")),
        }
    }
    if nonce_in_env {
        env.push(("TMGR_SHELL_NONCE".into(), nonce.clone()));
    }
    Ok(ShellLaunch { argv, env, nonce })
}

fn check_command(c: &str) -> Result<(), ApiErr> {
    if c.len() > limits::MAX_SHELL_COMMAND || c.chars().any(char::is_control) {
        return Err(api(
            ErrorCode::InvalidParams,
            "command must be at most 4096 bytes without control characters",
        ));
    }
    Ok(())
}

impl Runner {
    fn check_shell_origin(&self, origin: &Origin) -> Result<(), ApiErr> {
        let trust = self.link_trust(origin)?;
        if !trust.scope.allow_shell {
            return Err(api(
                ErrorCode::Forbidden,
                "shells are not allowed for this link",
            ));
        }
        Ok(())
    }

    pub(super) fn shell_allowed(&self, conn: &Conn, s: &Session, given: Option<&Origin>) -> bool {
        let stored;
        let given = match given {
            Some(g) => Some(g),
            None => {
                stored = lock(&conn.shell_origins).get(&s.id).cloned();
                stored.as_ref()
            }
        };
        let owner = lock(&s.inner).meta.origin.clone();
        shell_client_ok(&conn.client, owner.as_ref(), given, |o| {
            self.check_shell_origin(o).is_ok()
        })
    }

    pub(super) fn watch_still_allowed(&self, conn: &Conn, id: &str) -> bool {
        match self.session(id) {
            Some(s) if s.is_shell() => self.shell_allowed(conn, &s, None),
            _ => true,
        }
    }

    pub(super) fn guard_shell(&self, conn: &Conn, s: &Session, p: &Value) -> Result<(), ApiErr> {
        if !s.is_shell() {
            return Ok(());
        }
        let given = origin_param(p)?;
        if self.shell_allowed(conn, s, given.as_ref()) {
            Ok(())
        } else {
            Err(api(ErrorCode::Forbidden, "this client may not use shells"))
        }
    }

    pub(super) fn shell_create(
        self: &Arc<Self>,
        conn: &Conn,
        p: &Value,
    ) -> Result<SessionInfo, ApiErr> {
        let q: ShellCreateParams = params(p)?;
        let origin = match (conn.client.as_str(), &q.origin) {
            (CLIENT_CLI | CLIENT_DESKTOP, None) => None,
            (CLIENT_WORKER, Some(o)) => Some(o.clone()),
            _ => {
                return Err(api(
                    ErrorCode::Forbidden,
                    "shells are created only by the tmgr CLI, the desktop app or a link worker that names its origin",
                ))
            }
        };
        if let Some(c) = &q.command {
            check_command(c)?;
        }
        if let Some(n) = &q.name {
            if n.chars().count() > 64
                || n.chars().any(char::is_control)
                || crate::sanitize::session_name(n, 64).is_none()
            {
                return Err(api(
                    ErrorCode::InvalidParams,
                    "name must be 1 to 64 printable characters",
                ));
            }
        }
        if !q.cwd.is_absolute() || q.cwd.as_os_str().as_encoded_bytes().contains(&0) {
            return Err(api(
                ErrorCode::InvalidParams,
                "cwd must be an absolute path",
            ));
        }
        let cwd = fs::canonicalize(&q.cwd)
            .ok()
            .filter(|c| c.is_dir())
            .ok_or_else(|| {
                api(
                    ErrorCode::InvalidParams,
                    "cwd must be an existing directory",
                )
            })?;
        let name = shell_name(q.name.as_deref(), &cwd);
        let _g = lock(&self.create_lock);
        let _fence = match &origin {
            Some(o) => {
                let f = trust::fence_shared().map_err(|e| api(ErrorCode::Busy, e))?;
                self.check_shell_origin(o)?;
                Some(f)
            }
            None => None,
        };
        let live = lock(&self.sessions)
            .values()
            .filter(|s| s.is_shell() && !s.is_exited())
            .count();
        if live >= limits::MAX_SHELLS {
            return Err(api(ErrorCode::Limit, "too many shells"));
        }
        let id = new_session_id();
        let sdir = self.sdir(&id);
        let result = self.spawn_shell(&id, &sdir, (&cwd, &name), &q, origin, &conn.client);
        if result.is_err() {
            let _ = fs::remove_dir_all(&sdir);
        }
        result
    }

    fn spawn_shell(
        self: &Arc<Self>,
        id: &str,
        sdir: &Path,
        (cwd, name): (&Path, &str),
        q: &ShellCreateParams,
        origin: Option<Origin>,
        actor: &str,
    ) -> Result<SessionInfo, ApiErr> {
        let internal = |e: io::Error| api(ErrorCode::Internal, e.to_string());
        ensure_private_dir(sdir).map_err(internal)?;
        let dir = bundle::open_path(cwd.to_path_buf()).map_err(|(code, m)| api(code, m))?;
        let launch = shell_launch(id, &self.cfg.dir)?;
        let (cols, rows) = clamp_size(q.cols, q.rows);
        let lf = LaunchFile {
            argv: launch.argv.clone(),
            env: launch.env,
            cwd: cwd.display().to_string(),
            cols,
            rows,
        };
        let bytes = serde_json::to_vec(&lf).map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        write_atomic(&sdir.join("launch.json"), &bytes).map_err(internal)?;
        let adopt_secret = secret::write_new(&sdir.join("adopt.secret")).map_err(internal)?;
        bundle::verify_cwd(&dir).map_err(|(code, m)| api(code, m))?;
        let (stream, hello, shim_pid) =
            self.start_shim(id, sdir, &dir, &adopt_secret, || Ok(()))?;
        let shown = vec![launch.argv[0].clone(), "-l".to_string()];
        let meta = Meta {
            id: id.to_string(),
            name: name.to_string(),
            argv: shown,
            cwd: cwd.display().to_string(),
            created_ms: now_ms(),
            cols,
            rows,
            shim_pid,
            child_pid: hello.child_pid,
            origin,
            cwd_id: Some(dir.id()),
            boot: restore::boot_marker(),
            kind: Some(SessionKind::Shell),
            shell_nonce: Some(launch.nonce),
            ..Meta::default()
        };
        write_meta(sdir, &meta);
        let session = self.new_session(meta, None, sdir);
        if let Some(sh) = lock(&session.inner).shell.as_mut() {
            sh.start_cmd = q.command.clone().filter(|c| !c.is_empty());
        }
        session.attach_shim(stream, hello, true);
        lock(&self.sessions).insert(id.to_string(), session.clone());
        log(&format!(
            "session {id} created: shell {}",
            format_audit(actor, "shell-create")
        ));
        Ok(session.info())
    }

    pub(super) fn shell_history_call(&self, conn: &Conn, p: &Value) -> Result<Value, ApiErr> {
        self.local_shell_client(conn)?;
        let q: ShellHistoryParams = params(p)?;
        let history = crate::shell_history::ShellHistory::new(&self.cfg.dir);
        let out: Vec<ShellHistoryEntry> = history
            .query(
                q.session.as_deref(),
                q.cwd.as_deref(),
                q.prefix.as_deref(),
                q.limit.map(|n| n as usize),
                q.before_ms,
            )
            .into_iter()
            .map(|e| ShellHistoryEntry {
                command: e.command,
                cwd: e.cwd.unwrap_or_default(),
                exit: e.exit,
                started_ms: e.started_ms,
                duration_ms: Some(e.duration_ms),
                session: e.session,
            })
            .collect();
        Ok(to_json(&out))
    }

    pub(super) fn shell_history_clear_call(&self, conn: &Conn) -> Result<Value, ApiErr> {
        self.local_shell_client(conn)?;
        crate::shell_history::ShellHistory::new(&self.cfg.dir)
            .clear()
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        Ok(Value::Null)
    }

    fn local_shell_client(&self, conn: &Conn) -> Result<(), ApiErr> {
        if conn.client == CLIENT_CLI || conn.client == CLIENT_DESKTOP {
            Ok(())
        } else {
            Err(api(
                ErrorCode::Forbidden,
                "shell history is available only to the tmgr CLI and the desktop app",
            ))
        }
    }

    pub(super) fn shell_revoke_call(&self, conn: &Conn, p: &Value) -> Result<Value, ApiErr> {
        if conn.client != CLIENT_CLI {
            return Err(api(
                ErrorCode::Forbidden,
                "shell.revoke is accepted only from the tmgr CLI",
            ));
        }
        let q: ShellRevokeParams = params(p)?;
        let mut hupped = 0u32;
        let mut targets = Vec::new();
        for s in self.all() {
            let theirs = lock(&s.inner)
                .meta
                .origin
                .as_ref()
                .is_some_and(|o| o.link == q.link);
            if s.is_shell() && theirs && !s.is_exited() && s.has_shim() {
                self.signal_session(&s, libc::SIGHUP, Some("link shell access revoked"));
                hupped += 1;
                targets.push(s);
            }
        }
        let deadline = Instant::now() + SHELL_REVOKE_GRACE;
        while Instant::now() < deadline && targets.iter().any(|s| !s.is_exited()) {
            thread::sleep(Duration::from_millis(20));
        }
        let left: Vec<_> = targets.iter().filter(|s| !s.is_exited()).collect();
        let confirmed: Vec<bool> = thread::scope(|sc| {
            let hs: Vec<_> = left.iter().map(|s| sc.spawn(|| terminate(s))).collect();
            hs.into_iter().map(|h| h.join().unwrap_or(false)).collect()
        });
        let killed = confirmed.iter().filter(|c| **c).count();
        let surviving: Vec<&str> = left
            .iter()
            .zip(&confirmed)
            .filter(|(_, c)| !**c)
            .map(|(s, _)| s.id.as_str())
            .collect();
        Ok(serde_json::json!({ "hupped": hupped, "killed": killed, "surviving": surviving }))
    }

    pub(super) fn aux_push(
        &self,
        conn: &Conn,
        s: &Session,
        aux: &mut HashMap<String, Aux>,
    ) -> io::Result<()> {
        let version = s.version.load(Ordering::SeqCst);
        let prev = aux.get(&s.id);
        let may_suggest =
            suggest_allowed(conn, s) && lock(&conn.scroll).get(&s.id).copied().unwrap_or(0) == 0;
        if let Some(e) = prev {
            if e.version == version {
                return Ok(());
            }
            let elapsed = e.at.elapsed();
            if elapsed < AUX_PUSH_INTERVAL
                && (elapsed < SUGGEST_PUSH_MIN || !suggest_moved(s, e, may_suggest))
            {
                return Ok(());
            }
        }
        let prev_last_seq = prev.map(|e| e.last_seq);
        let (records, shell, last_seq) = {
            let i = lock(&s.inner);
            let seq = i.shell.as_ref().map_or(0, |sh| sh.tracker.last_seq);
            let include_output = prev_last_seq.is_none_or(|old| old != seq);
            (
                i.prog
                    .records()
                    .iter()
                    .map(program_record)
                    .collect::<Vec<_>>(),
                i.shell.as_ref().map(|sh| {
                    let mut state = shell_state(sh, &i.screen, include_output);
                    if may_suggest {
                        state.suggest = sh.suggest.clone();
                    }
                    state
                }),
                seq,
            )
        };
        let first = prev.is_none();
        let (old_records, old_shell) = prev
            .map(|e| (e.records.as_slice(), e.shell.as_ref()))
            .unwrap_or((&[], None));
        if records.as_slice() != old_records && (!first || !records.is_empty()) {
            conn.write(&ServerMsg::ProgramStatus(ProgramStatusPush {
                session: s.id.clone(),
                records: records.clone(),
            }))?;
        }
        if let Some(state) = shell.as_ref().filter(|st| first || Some(*st) != old_shell) {
            conn.write(&ServerMsg::ShellState(ShellStatePush {
                session: s.id.clone(),
                state: state.clone(),
            }))?;
        }
        let stored_shell = shell.map(|mut st| {
            if let Some(last) = st.last.as_mut() {
                last.output = None;
                last.output_truncated = false;
            }
            st
        });
        aux.insert(
            s.id.clone(),
            Aux {
                version,
                at: Instant::now(),
                records,
                shell: stored_shell,
                last_seq,
            },
        );
        Ok(())
    }

    pub(super) fn link_trust(&self, origin: &Origin) -> Result<trust::LinkTrust, ApiErr> {
        let denied = |m: &str| api(ErrorCode::Forbidden, m);
        if self
            .revoked()?
            .get(&origin.link)
            .is_some_and(|g| origin.generation <= *g)
        {
            return Err(denied("link revoked"));
        }
        let trust = trust::read(&origin.link)
            .map_err(|e| denied(&e))?
            .ok_or_else(|| denied("unknown or revoked link"))?;
        if trust.generation != origin.generation {
            return Err(denied("link changed; re-request"));
        }
        Ok(trust)
    }
}

fn shell_name(name: Option<&str>, cwd: &Path) -> String {
    name.and_then(|n| crate::sanitize::session_name(n, 64))
        .unwrap_or_else(|| {
            if cwd == Path::new("/") {
                "shell".into()
            } else {
                default_name(&cwd.display().to_string())
            }
        })
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn shell_names_are_cleaned() {
        let cwd = Path::new("/work/app");
        assert_eq!(shell_name(Some("Manager\u{e0041}"), cwd), "Manager");
        assert_eq!(shell_name(Some("Manager\u{fe0f}"), cwd), "Manager");
        assert_eq!(shell_name(None, cwd), "app");
        assert_eq!(shell_name(None, Path::new("/")), "shell");
    }
}

#[cfg(test)]
mod suggest_tests {
    use super::*;

    fn tracker() -> osc::ShellTracker {
        let mut t = osc::ShellTracker::new(Some("/w".into()));
        t.integration = true;
        t.at_prompt = true;
        t.input_anchor = Some((0, 2));
        t
    }

    fn screen(bytes: &str) -> vt100::Parser {
        let mut p = vt100::Parser::new(5, 40, 50);
        p.process(bytes.as_bytes());
        p
    }

    fn key(t: &osc::ShellTracker, p: &vt100::Parser, busy: bool) -> Option<SuggestKey> {
        suggest_input(t, p.screen(), busy)
    }

    #[test]
    fn typed_line_at_the_end_of_an_integrated_prompt_is_eligible() {
        let p = screen("$ git st");
        assert_eq!(
            key(&tracker(), &p, false),
            Some(("git st".into(), 0, 8, Some("/w".into())))
        );
    }

    #[test]
    fn prompt_state_guards() {
        let p = screen("$ git st");
        let mut t = tracker();
        t.at_prompt = false;
        assert_eq!(key(&t, &p, false), None);
        let mut t = tracker();
        t.integration = false;
        assert_eq!(key(&t, &p, false), None);
        let mut t = tracker();
        t.native_suggest = true;
        assert_eq!(key(&t, &p, false), None);
        let mut t = tracker();
        t.input_anchor = None;
        assert_eq!(key(&t, &p, false), None);
        assert_eq!(key(&tracker(), &p, true), None);
        assert_eq!(key(&tracker(), &screen("$ "), false), None);
    }

    #[test]
    fn text_right_of_the_cursor_blocks_suggestions() {
        let p = screen("$ git st\x1b[3D");
        assert_eq!(key(&tracker(), &p, false), None);
        let p = screen("$ git st\x1b[40G rprompt\x1b[1;9H");
        assert_eq!(key(&tracker(), &p, false), None);
    }

    #[test]
    fn alternate_screen_and_scrollback_block_suggestions() {
        let p = screen("$ git st\x1b[?1049h$ git st");
        assert_eq!(key(&tracker(), &p, false), None);
        let mut p = screen(&"line\r\n".repeat(20));
        p.process(b"\x1b[1;1H$ git st");
        let mut t = tracker();
        t.input_anchor = Some((0, 2));
        assert!(key(&t, &p, false).is_some());
        p.screen_mut().set_scrollback(3);
        assert_eq!(key(&t, &p, false), None);
    }

    #[test]
    fn multiline_input_is_not_suggested() {
        let p = screen("$ echo a\r\n> b");
        assert_eq!(key(&tracker(), &p, false), None);
    }
}
