use super::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::Shutdown;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::sync::Weak;
use std::thread::JoinHandle;
use tmgr_ipc::artifacts::{
    ArtifactAuthor, ArtifactListParams, ArtifactListResult, ArtifactReadParams,
    ArtifactRollbackParams, ArtifactVersionsParams, ArtifactWriteParams,
};
use tmgr_ipc::chat::{method as chat_method, RoomKind, RoomRef};
use tmgr_ipc::endpoint::{self, Endpoint, MAX_SUN_PATH};
use tmgr_ipc::frame::{write_json, Frame};
use tmgr_ipc::proto::{ClientMsg, ErrorBody, Response, ServerMsg};

const MAX_ARTIFACT_CONNS: usize = 8;
const MAX_REQUESTS_PER_CONN: usize = 64;
const IO_TIMEOUT: Duration = Duration::from_secs(15);
const ACCEPT_POLL: Duration = Duration::from_millis(30);
pub(crate) const SOCK_NAME: &str = "s";
pub(crate) const TOKEN_NAME: &str = "t";

struct WorkerEntry {
    stream: UnixStream,
    done: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

type WorkerMap = Arc<Mutex<HashMap<u64, WorkerEntry>>>;

fn stat_id(path: &Path) -> Option<(u64, u64)> {
    fs::symlink_metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

fn unlink_if_owned(path: &Path, owned_id: (u64, u64)) {
    if stat_id(path) == Some(owned_id) {
        let _ = fs::remove_file(path);
    }
}

fn fallback_root(runner_dir: &Path) -> PathBuf {
    let mut h = Sha256::new();
    h.update(runner_dir.as_os_str().as_bytes());
    let digest = h.finalize();
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        hex.push_str(&format!("{b:02x}"));
    }
    std::env::temp_dir().join(format!("tmgr-a-{}-{hex}", unsafe { libc::geteuid() }))
}

pub(crate) fn artifact_sock_dir(runner_dir: &Path, session_id: &str) -> io::Result<PathBuf> {
    if !valid_session_id(session_id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid session id",
        ));
    }
    let primary = runner_dir.join("a").join(session_id);
    if primary.join(SOCK_NAME).as_os_str().len() <= MAX_SUN_PATH {
        return Ok(primary);
    }
    let fallback = fallback_root(runner_dir).join(session_id);
    let fallback_sock = fallback.join(SOCK_NAME);
    if fallback_sock.as_os_str().len() <= MAX_SUN_PATH {
        return Ok(fallback);
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "artifact socket path exceeds {MAX_SUN_PATH} bytes: {}",
            fallback_sock.display()
        ),
    ))
}

pub(crate) fn remove_session_dir(runner_dir: &Path, session_id: &str) {
    if !valid_session_id(session_id) {
        return;
    }
    for root in [runner_dir.join("a"), fallback_root(runner_dir)] {
        let dir = root.join(session_id);
        if fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

pub(crate) fn prune_stale(runner_dir: &Path, is_live: impl Fn(&str) -> bool) {
    for root in [runner_dir.join("a"), fallback_root(runner_dir)] {
        let Ok(rd) = fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !valid_session_id(&name) || is_live(&name) {
                continue;
            }
            let dir = entry.path();
            let sock = dir.join(SOCK_NAME);
            if UnixStream::connect(&sock).is_ok() {
                continue;
            }
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

pub(crate) struct BoundArtifactSocket {
    dir: PathBuf,
    sock: PathBuf,
    token: PathBuf,
    secret: String,
    owned_id: (u64, u64),
    listener: Option<UnixListener>,
}

impl BoundArtifactSocket {
    pub(crate) fn bind(
        runner_dir: &Path,
        session_id: &str,
        reuse_secret: bool,
    ) -> io::Result<Self> {
        let dir = artifact_sock_dir(runner_dir, session_id)?;
        let parent = dir
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing parent dir"))?;
        ensure_private_dir(parent)?;
        ensure_private_dir(&dir)?;

        let sock = dir.join(SOCK_NAME);
        let token = dir.join(TOKEN_NAME);

        let listener = endpoint::bind(&Endpoint::Path(sock.clone()))?;
        listener.set_nonblocking(true)?;
        let owned_id = stat_id(&sock).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "bound artifact socket disappeared before stat",
            )
        })?;

        let secret_res = if reuse_secret {
            match secret::read_secret(&token) {
                Ok(s) => Ok(s),
                Err(_) => {
                    let _ = fs::remove_file(&token);
                    secret::write_new(&token)
                }
            }
        } else {
            let _ = fs::remove_file(&token);
            secret::write_new(&token)
        };
        let secret = match secret_res {
            Ok(s) => s,
            Err(e) => {
                drop(listener);
                unlink_if_owned(&sock, owned_id);
                return Err(e);
            }
        };

        Ok(Self {
            dir,
            sock,
            token,
            secret,
            owned_id,
            listener: Some(listener),
        })
    }

    pub(crate) fn sock_path(&self) -> &Path {
        &self.sock
    }

    pub(crate) fn start(
        mut self,
        runner: Weak<Runner>,
        session_id: String,
        version: String,
    ) -> ArtifactSocket {
        let listener = self
            .listener
            .take()
            .expect("bound artifact socket already started");
        let sock = self.sock.clone();
        let owned_id = self.owned_id;
        let secret = self.secret.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let workers: WorkerMap = Arc::new(Mutex::new(HashMap::new()));
        let active_conns = Arc::new(AtomicUsize::new(0));

        let stop_loop = stop.clone();
        let workers_loop = workers.clone();
        let accept_thread = thread::spawn(move || {
            let mut next_id: u64 = 1;
            while !stop_loop.load(Ordering::SeqCst) {
                let Some(rt) = runner.upgrade() else {
                    break;
                };
                if rt.stop.load(Ordering::SeqCst) {
                    break;
                }
                drop(rt);

                prune_finished_workers(&workers_loop);

                match listener.accept() {
                    Ok((stream, _)) => {
                        if stream.set_nonblocking(false).is_err() {
                            continue;
                        }
                        if server::accept_check(&stream).is_err() {
                            continue;
                        }
                        let Some(slot) = Slot::take(&active_conns, MAX_ARTIFACT_CONNS) else {
                            continue;
                        };
                        let Ok(shutdown_clone) = stream.try_clone() else {
                            continue;
                        };
                        let wid = next_id;
                        next_id += 1;
                        let done = Arc::new(AtomicBool::new(false));
                        let done_w = done.clone();
                        let stop_w = stop_loop.clone();
                        let runner_w = runner.clone();
                        let sid_w = session_id.clone();
                        let sec_w = secret.clone();
                        let ver_w = version.clone();
                        let handle = thread::spawn(move || {
                            let _slot = slot;
                            serve_artifact_conn(stream, &runner_w, &sid_w, &sec_w, &ver_w, &stop_w);
                            done_w.store(true, Ordering::SeqCst);
                        });
                        lock(&workers_loop).insert(
                            wid,
                            WorkerEntry {
                                stream: shutdown_clone,
                                done,
                                handle,
                            },
                        );
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(ACCEPT_POLL);
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => {
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        });

        ArtifactSocket {
            sock,
            owned_id,
            stop,
            workers,
            accept_thread: Some(accept_thread),
        }
    }
}

impl Drop for BoundArtifactSocket {
    fn drop(&mut self) {
        if self.listener.take().is_some() {
            unlink_if_owned(&self.sock, self.owned_id);
            let _ = fs::remove_file(&self.token);
            let _ = fs::remove_dir(&self.dir);
        }
    }
}

pub(crate) struct ArtifactSocket {
    sock: PathBuf,
    owned_id: (u64, u64),
    stop: Arc<AtomicBool>,
    workers: WorkerMap,
    accept_thread: Option<JoinHandle<()>>,
}

impl ArtifactSocket {
    #[cfg(test)]
    pub(crate) fn sock_path(&self) -> &Path {
        &self.sock
    }
}

impl Drop for ArtifactSocket {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.accept_thread.take() {
            let _ = t.join();
        }
        let entries: Vec<WorkerEntry> = lock(&self.workers).drain().map(|(_, v)| v).collect();
        for e in &entries {
            let _ = e.stream.shutdown(Shutdown::Both);
        }
        for e in entries {
            let _ = e.handle.join();
        }
        unlink_if_owned(&self.sock, self.owned_id);
    }
}

fn prune_finished_workers(workers: &WorkerMap) {
    let finished: Vec<WorkerEntry> = {
        let mut map = lock(workers);
        let ids: Vec<u64> = map
            .iter()
            .filter(|(_, e)| e.done.load(Ordering::SeqCst))
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter().filter_map(|id| map.remove(&id)).collect()
    };
    for e in finished {
        let _ = e.handle.join();
    }
}

fn serve_artifact_conn(
    stream: UnixStream,
    runner: &Weak<Runner>,
    bound_session_id: &str,
    secret: &str,
    version: &str,
    stop: &AtomicBool,
) {
    if server::handshake_server(&stream, secret, version).is_err() {
        return;
    }
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    for _ in 0..MAX_REQUESTS_PER_CONN {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let frame = match server::read_frame_by(&stream, Instant::now() + IO_TIMEOUT) {
            Ok(Some(f)) => f,
            Ok(None) | Err(_) => break,
        };
        let Frame::Json(v) = frame else {
            break;
        };
        let Ok(ClientMsg::Request(req)) = serde_json::from_value::<ClientMsg>(v) else {
            break;
        };
        let Some(rt) = runner.upgrade() else {
            break;
        };
        let Some(session) = rt.session(bound_session_id) else {
            let _ = write_response(
                &stream,
                req.id,
                Err(api(ErrorCode::NotFound, "session is no longer active")),
            );
            break;
        };
        let result = {
            let _gate = lock(&session.artifact_gate);
            if stop.load(Ordering::SeqCst) || rt.stop.load(Ordering::SeqCst) || session.is_exited()
            {
                drop(_gate);
                let _ = write_response(
                    &stream,
                    req.id,
                    Err(api(ErrorCode::NotFound, "session is no longer active")),
                );
                break;
            }
            dispatch_artifact_request(&rt, bound_session_id, &req.method, req.params)
        };
        if write_response(&stream, req.id, result).is_err() {
            break;
        }
    }
}

fn write_response(stream: &UnixStream, id: u64, res: Result<Value, ApiErr>) -> io::Result<()> {
    let msg = match res {
        Ok(ok) => ServerMsg::Response(Response {
            id,
            ok: Some(ok),
            err: None,
        }),
        Err(e) => ServerMsg::Response(Response {
            id,
            ok: None,
            err: Some(ErrorBody {
                code: e.code,
                message: e.msg,
            }),
        }),
    };
    write_json(&mut &*stream, &msg)
}

fn enforce_bound_room(
    requested: &RoomRef,
    local_machine: &str,
    bound_session_id: &str,
    bound_is_manager: bool,
) -> Result<RoomRef, ApiErr> {
    if bound_is_manager && requested.kind == RoomKind::Manager {
        if requested.session.is_some()
            || (!requested.machine.is_empty() && requested.machine != local_machine)
        {
            return Err(api(
                ErrorCode::Forbidden,
                "artifact socket is scoped to the local manager room",
            ));
        }
        return Ok(RoomRef::manager(local_machine));
    }
    if requested.kind != RoomKind::Session {
        return Err(api(
            ErrorCode::Forbidden,
            "artifact socket is scoped to a single session",
        ));
    }
    if !requested.machine.is_empty() && requested.machine != local_machine {
        return Err(api(
            ErrorCode::Forbidden,
            "artifact socket is scoped to the local machine",
        ));
    }
    match requested.session.as_deref() {
        Some(s) if !s.is_empty() && s != bound_session_id => {
            return Err(api(
                ErrorCode::Forbidden,
                "artifact socket is scoped to a different session",
            ));
        }
        _ => {}
    }
    if bound_is_manager {
        return Ok(RoomRef::manager(local_machine));
    }
    Ok(RoomRef::session(local_machine, bound_session_id))
}

fn dispatch_artifact_request(
    rt: &Runner,
    bound_session_id: &str,
    method: &str,
    p: Value,
) -> Result<Value, ApiErr> {
    let local_machine = rt.chat.machine();
    let is_manager = rt
        .session(bound_session_id)
        .is_some_and(|s| lock(&s.inner).meta.manager);
    match method {
        chat_method::ARTIFACT_LIST => {
            let q: ArtifactListParams = params(&p)?;
            let room = enforce_bound_room(&q.room, local_machine, bound_session_id, is_manager)?;
            let artifacts = rt
                .artifacts
                .list(&room, || rt.artifact_room_exists(&room))
                .map_err(super::artifactrelay::artifact_error_to_api)?;
            Ok(to_json(&ArtifactListResult { artifacts }))
        }
        chat_method::ARTIFACT_READ => {
            let q: ArtifactReadParams = params(&p)?;
            let room = enforce_bound_room(&q.room, local_machine, bound_session_id, is_manager)?;
            let doc = rt
                .artifacts
                .read(&room, &q.name, q.version, || rt.artifact_room_exists(&room))
                .map_err(super::artifactrelay::artifact_error_to_api)?;
            Ok(to_json(&doc))
        }
        chat_method::ARTIFACT_VERSIONS => {
            let q: ArtifactVersionsParams = params(&p)?;
            let room = enforce_bound_room(&q.room, local_machine, bound_session_id, is_manager)?;
            let res = rt
                .artifacts
                .versions(&room, &q.name, || rt.artifact_room_exists(&room))
                .map_err(super::artifactrelay::artifact_error_to_api)?;
            Ok(to_json(&res))
        }
        chat_method::ARTIFACT_WRITE => {
            let q: ArtifactWriteParams = params(&p)?;
            let room = enforce_bound_room(&q.room, local_machine, bound_session_id, is_manager)?;
            let outcome = rt
                .artifacts
                .write(
                    &room,
                    crate::chat::artifacts::WriteRequest {
                        name: &q.name,
                        content: &q.content,
                        mime: q.mime.as_deref(),
                        summary: q.summary.as_deref(),
                        expected_version: q.expected_version,
                        author: ArtifactAuthor::Agent,
                        idempotency: None,
                    },
                    || rt.artifact_room_exists(&room),
                )
                .map_err(super::artifactrelay::artifact_error_to_api)?;
            rt.emit_artifact_card(&room, &outcome);
            Ok(to_json(&outcome.doc))
        }
        chat_method::ARTIFACT_ROLLBACK => {
            let q: ArtifactRollbackParams = params(&p)?;
            let room = enforce_bound_room(&q.room, local_machine, bound_session_id, is_manager)?;
            let outcome = rt
                .artifacts
                .rollback(
                    &room,
                    crate::chat::artifacts::RollbackRequest {
                        name: &q.name,
                        target_version: q.target_version,
                        expected_version: q.expected_version,
                        summary: q.summary.as_deref(),
                        author: ArtifactAuthor::Agent,
                        idempotency: None,
                    },
                    || rt.artifact_room_exists(&room),
                )
                .map_err(super::artifactrelay::artifact_error_to_api)?;
            rt.emit_artifact_card(&room, &outcome);
            Ok(to_json(&outcome.doc))
        }
        _ => Err(api(
            ErrorCode::Forbidden,
            "method not allowed on session artifact socket",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Client;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    use tmgr_ipc::api::method as api_method;
    use tmgr_ipc::artifacts::{ArtifactDocument, ArtifactVersionsResult};

    const SID_A: &str = "s_abcdefghij";
    const SID_B: &str = "s_bcdefghijk";

    fn private_tmp() -> tempfile::TempDir {
        let t = tempfile::Builder::new()
            .prefix("as")
            .tempdir_in("/tmp")
            .unwrap();
        fs::set_permissions(t.path(), fs::Permissions::from_mode(0o700)).unwrap();
        t
    }

    fn add_session(rt: &Arc<Runner>, dir: &Path, id: &str) -> Arc<Session> {
        let meta: Meta = serde_json::from_value(json!({
            "id": id,
            "name": "claude",
            "argv": ["claude"],
            "cwd": dir.to_string_lossy(),
            "profile": "claude-code",
            "created_ms": 1,
            "cols": 100,
            "rows": 24,
            "shim_pid": 1,
            "child_pid": 2,
        }))
        .unwrap();
        let sdir = dir.join("sessions").join(id);
        fs::create_dir_all(&sdir).unwrap();
        let s = rt.new_session(meta, None, &sdir);
        lock(&rt.sessions).insert(id.to_string(), s.clone());
        s
    }

    fn start_socket(rt: &Arc<Runner>, dir: &Path, id: &str) -> ArtifactSocket {
        let bound = BoundArtifactSocket::bind(dir, id, false).unwrap();
        bound.start(Arc::downgrade(rt), id.to_string(), "test".into())
    }

    #[test]
    fn e2e_artifact_socket_supports_all_five_operations_and_emits_cards() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let _s = add_session(&rt, t.path(), SID_A);
        let sock = start_socket(&rt, t.path(), SID_A);

        let mut client = Client::connect_artifact_socket(sock.sock_path()).unwrap();
        let room = RoomRef::session("", SID_A);

        let list0: ArtifactListResult = serde_json::from_value(
            client
                .call(chat_method::ARTIFACT_LIST, json!({ "room": &room }))
                .unwrap(),
        )
        .unwrap();
        assert!(list0.artifacts.is_empty());

        let doc1: ArtifactDocument = serde_json::from_value(
            client
                .call(
                    chat_method::ARTIFACT_WRITE,
                    json!({
                        "room": &room,
                        "name": "plan.md",
                        "content": "# Plan v1\n",
                        "summary": "initial",
                    }),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(doc1.version, 1);
        assert_eq!(doc1.author, ArtifactAuthor::Agent);
        assert_eq!(doc1.content, "# Plan v1\n");

        let doc2: ArtifactDocument = serde_json::from_value(
            client
                .call(
                    chat_method::ARTIFACT_WRITE,
                    json!({
                        "room": &room,
                        "name": "plan.md",
                        "content": "# Plan v2\nmore\n",
                        "expected_version": 1,
                    }),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(doc2.version, 2);

        let read1: ArtifactDocument = serde_json::from_value(
            client
                .call(
                    chat_method::ARTIFACT_READ,
                    json!({ "room": &room, "name": "plan.md", "version": 1 }),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(read1.content, "# Plan v1\n");

        let vers: ArtifactVersionsResult = serde_json::from_value(
            client
                .call(
                    chat_method::ARTIFACT_VERSIONS,
                    json!({ "room": &room, "name": "plan.md" }),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(vers.versions.len(), 2);

        let rb: ArtifactDocument = serde_json::from_value(
            client
                .call(
                    chat_method::ARTIFACT_ROLLBACK,
                    json!({
                        "room": &room,
                        "name": "plan.md",
                        "target_version": 1,
                        "expected_version": 2,
                    }),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rb.version, 3);
        assert_eq!(rb.rolled_back_from, Some(1));
        assert_eq!(rb.author, ArtifactAuthor::Agent);

        let list1: ArtifactListResult = serde_json::from_value(
            client
                .call(chat_method::ARTIFACT_LIST, json!({ "room": &room }))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(list1.artifacts.len(), 1);
        assert_eq!(list1.artifacts[0].latest_version, 3);

        let real_room = RoomRef::session(rt.chat.machine(), SID_A);
        let hist = rt.chat.history(&real_room, None, Some(20)).unwrap();
        assert_eq!(hist.len(), 3);
    }

    #[test]
    fn rejects_non_artifact_methods_with_forbidden() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let _s = add_session(&rt, t.path(), SID_A);
        let sock = start_socket(&rt, t.path(), SID_A);

        let mut client = Client::connect_artifact_socket(sock.sock_path()).unwrap();
        for m in [
            api_method::RUNNER_STATUS,
            api_method::SESSIONS_LIST,
            api_method::SESSIONS_KILL,
            chat_method::SEND,
            chat_method::HISTORY,
            "unknown.method",
        ] {
            let err = client.call(m, Value::Null).unwrap_err();
            assert!(
                err.to_string().contains("forbidden"),
                "method {m} should be forbidden, got: {err}"
            );
        }
    }

    #[test]
    fn rejects_cross_session_manager_and_foreign_machine_targeting() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let _sa = add_session(&rt, t.path(), SID_A);
        let _sb = add_session(&rt, t.path(), SID_B);
        let sock = start_socket(&rt, t.path(), SID_A);

        let mut client = Client::connect_artifact_socket(sock.sock_path()).unwrap();
        for bad_room in [
            RoomRef::session("", SID_B),
            RoomRef::manager(""),
            RoomRef::session("mx_foreign0000001", SID_A),
        ] {
            let err = client
                .call(chat_method::ARTIFACT_LIST, json!({ "room": bad_room }))
                .unwrap_err();
            assert!(
                err.to_string().contains("forbidden"),
                "expected forbidden for {bad_room:?}, got: {err}"
            );
        }
    }

    #[test]
    fn forces_agent_author_even_when_client_requests_user() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let _s = add_session(&rt, t.path(), SID_A);
        let sock = start_socket(&rt, t.path(), SID_A);

        let mut client = Client::connect_artifact_socket(sock.sock_path()).unwrap();
        let room = RoomRef::session("", SID_A);
        let w: ArtifactDocument = serde_json::from_value(
            client
                .call(
                    chat_method::ARTIFACT_WRITE,
                    json!({
                        "room": &room,
                        "name": "note.md",
                        "content": "v1",
                        "author": "user",
                    }),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(w.author, ArtifactAuthor::Agent);

        let _: ArtifactDocument = serde_json::from_value(
            client
                .call(
                    chat_method::ARTIFACT_WRITE,
                    json!({
                        "room": &room,
                        "name": "note.md",
                        "content": "v2",
                    }),
                )
                .unwrap(),
        )
        .unwrap();

        let rb: ArtifactDocument = serde_json::from_value(
            client
                .call(
                    chat_method::ARTIFACT_ROLLBACK,
                    json!({
                        "room": &room,
                        "name": "note.md",
                        "target_version": 1,
                        "author": "user",
                    }),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rb.author, ArtifactAuthor::Agent);
    }

    #[test]
    fn rejects_wrong_secret_handshake() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let _s = add_session(&rt, t.path(), SID_A);
        let sock = start_socket(&rt, t.path(), SID_A);

        let stream = UnixStream::connect(sock.sock_path()).unwrap();
        let wrong_secret = secret::generate();
        let err = server::handshake_client(&stream, CLIENT_CLI, &wrong_secret).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn cleans_up_socket_on_drop_and_is_inode_safe() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let _s = add_session(&rt, t.path(), SID_A);

        let sock = start_socket(&rt, t.path(), SID_A);
        let path = sock.sock_path().to_path_buf();
        assert!(path.exists());
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        drop(sock);
        assert!(!path.exists());

        // Inode-safety: if another owner replaces the path, Drop must not unlink the new inode.
        let sock2 = start_socket(&rt, t.path(), SID_A);
        let path2 = sock2.sock_path().to_path_buf();
        fs::remove_file(&path2).unwrap();
        fs::write(&path2, b"replacement").unwrap();
        drop(sock2);
        assert_eq!(fs::read(&path2).unwrap(), b"replacement");
    }

    #[test]
    fn stops_serving_existing_connections_when_session_exits() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let s = add_session(&rt, t.path(), SID_A);
        let sock = start_socket(&rt, t.path(), SID_A);

        let mut client = Client::connect_artifact_socket(sock.sock_path()).unwrap();
        let room = RoomRef::session("", SID_A);
        assert!(client
            .call(chat_method::ARTIFACT_LIST, json!({ "room": &room }))
            .is_ok());

        s.mark_revoked();
        let err = client
            .call(chat_method::ARTIFACT_LIST, json!({ "room": &room }))
            .unwrap_err();
        assert!(
            err.to_string().contains("not_found")
                || err.kind() == io::ErrorKind::UnexpectedEof
                || err.kind() == io::ErrorKind::BrokenPipe,
            "unexpected error after exit: {err:?}"
        );
    }

    #[test]
    fn respects_macos_104_byte_path_limit_with_fallback() {
        let long_runner = PathBuf::from("/tmp").join("a".repeat(95));
        let other_runner = PathBuf::from("/tmp").join("b".repeat(95));
        let dir = artifact_sock_dir(&long_runner, SID_A).unwrap();
        let other_dir = artifact_sock_dir(&other_runner, SID_A).unwrap();
        let sock = dir.join(SOCK_NAME);
        assert!(
            sock.as_os_str().len() <= MAX_SUN_PATH,
            "fallback sock path too long ({}): {}",
            sock.as_os_str().len(),
            sock.display()
        );
        assert!(dir.starts_with(fallback_root(&long_runner)));
        assert_ne!(fallback_root(&long_runner), fallback_root(&other_runner));
        assert_ne!(dir, other_dir);
    }

    #[test]
    fn prune_stale_removes_dead_session_dirs_and_keeps_live_ones() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let _sa = add_session(&rt, t.path(), SID_A);
        let sock_live = start_socket(&rt, t.path(), SID_A);

        let stale_dir = t.path().join("a").join(SID_B);
        ensure_private_dir(&stale_dir).unwrap();
        fs::write(stale_dir.join(TOKEN_NAME), "stale").unwrap();

        prune_stale(t.path(), |id| id == SID_A);
        assert!(sock_live.sock_path().exists());
        assert!(!stale_dir.exists());
    }

    #[test]
    fn install_artifact_sock_immediately_drops_when_session_already_exited() {
        let t = private_tmp();
        let rt = super::super::handoff::tests::runner(t.path());
        let s = add_session(&rt, t.path(), SID_A);
        s.mark_revoked();

        let sock = start_socket(&rt, t.path(), SID_A);
        let path = sock.sock_path().to_path_buf();
        assert!(path.exists());
        s.install_artifact_sock(sock);
        assert!(lock(&s.artifact_sock).is_none());
        assert!(!path.exists());
    }

    #[test]
    fn a_manager_session_is_mapped_to_the_manager_room_only() {
        let m = "mx_0123456789abcdef";
        for requested in [
            RoomRef::session(m, SID_A),
            RoomRef::session("", SID_A),
            RoomRef::manager(m),
            RoomRef::manager(""),
        ] {
            assert_eq!(
                enforce_bound_room(&requested, m, SID_A, true).unwrap(),
                RoomRef::manager(m),
                "{requested:?}"
            );
        }
        for bad in [
            RoomRef::session(m, SID_B),
            RoomRef::manager("mx_foreign0000001"),
            RoomRef::session("mx_foreign0000001", SID_A),
        ] {
            assert!(enforce_bound_room(&bad, m, SID_A, true).is_err(), "{bad:?}");
        }
        assert!(enforce_bound_room(&RoomRef::manager(m), m, SID_A, false).is_err());
    }
}
