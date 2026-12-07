use super::*;
use crate::daemon::manager::tests::runner;
use crate::mgr_rpc::relay::{RpcInbox, RpcSend};
use crate::spawnauth::{Identity, SpawnAuth, TrustSource};
use serde_json::json;
use std::os::unix::net::UnixStream;
use tmgr_chat_relay::engine::RpcSink;
use tmgr_spawn_auth::TrustStatus;

const DEV_A: &str = "11111111-2222-3333-4444-555555555555";
const DEV_B: &str = "66666666-7777-8888-9999-aaaaaaaaaaaa";

struct Trusted;

impl TrustSource for Trusted {
    fn status(&self, _: &str, _: &str) -> TrustStatus {
        TrustStatus::Trusted
    }
}

struct Pair {
    _t: tempfile::TempDir,
    a: Arc<Runner>,
    b: Arc<Runner>,
    work: PathBuf,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Drop for Pair {
    fn drop(&mut self) {
        self.a.stop.store(true, Ordering::SeqCst);
        self.b.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn fp(c: char) -> String {
    c.to_string().repeat(64)
}

fn relay_to(peer: Arc<RpcInbox>, from_device: &'static str, from_fp: String) -> RpcSend {
    Arc::new(move |_device, kind, id, payload| {
        peer.deliver_rpc(from_device, &from_fp, kind, id, payload.clone());
        Ok(())
    })
}

fn pair() -> Pair {
    let t = tempfile::Builder::new()
        .prefix("rp")
        .tempdir_in("/tmp")
        .unwrap();
    let a = runner(&t.path().join("a"));
    let b = runner(&t.path().join("b"));
    let work = fs::canonicalize(t.path()).unwrap().join("work");
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(&b.cfg.homes).unwrap();
    crate::folders::add(&b.cfg.homes, &work, None, 1).unwrap();
    let identity = Identity::new("42", b.chat.machine(), &"b".repeat(64)).unwrap();
    let auth = SpawnAuth::open(&t.path().join("sa"), identity, Arc::new(Trusted)).unwrap();
    *lock(&b.spawn_gate.fixed) = Some(Arc::new(auth));
    let inbox_a = Arc::new(RpcInbox::new());
    let inbox_b = Arc::new(RpcInbox::new());
    let threads = vec![
        a.spawn_rpc_server(inbox_a.clone(), relay_to(inbox_b.clone(), DEV_A, fp('a')))
            .unwrap(),
        b.spawn_rpc_server(inbox_b, relay_to(inbox_a, DEV_B, fp('b')))
            .unwrap(),
    ];
    Pair {
        _t: t,
        a,
        b,
        work,
        threads,
    }
}

fn line(machine: &str, device: &str, fp: &str) -> String {
    json!({"id": machine, "device_id": device, "fp": fp}).to_string()
}

impl Pair {
    fn link(&self) {
        let (a_id, b_id) = (self.a.chat.machine(), self.b.chat.machine());
        crate::mgr_rpc::pairing::add_machine(
            &self.a.cfg.dir,
            &line(b_id, DEV_B, &fp('b')),
            "studio",
        )
        .unwrap();
        crate::mgr_rpc::pairing::add_machine(
            &self.b.cfg.dir,
            &line(a_id, DEV_A, &fp('a')),
            "laptop",
        )
        .unwrap();
        crate::mgr_rpc::policy::enroll_leader(&self.b.cfg.dir, a_id).unwrap();
    }

    fn allow_spawn(&self) {
        let text = format!(
            "accept_from = [\"{}\"]\nallow = [\"list\", \"read\", \"room\", \"spawn_challenge\", \"spawn\"]\n",
            self.a.chat.machine()
        );
        let p = self.b.cfg.dir.join(crate::mgr_rpc::policy::POLICY_FILE);
        fs::write(&p, text).unwrap();
        fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    }

    fn propose(&self) -> Result<Value, ApiErr> {
        let (c, _peer) = desktop();
        self.a.handle_propose_remote_spawn(
            &c,
            &json!({
                "machine": self.b.chat.machine(),
                "profile": "claude-code",
                "cwd": self.work.to_str().unwrap(),
                "prompt": "hello"
            }),
        )
    }
}

fn desktop() -> (Arc<Conn>, UnixStream) {
    let (a, b) = UnixStream::pair().unwrap();
    let c = Arc::new(Conn {
        id: 1,
        w: Mutex::new(a),
        watched: Mutex::new(Vec::new()),
        scroll: Mutex::new(HashMap::new()),
        sizes: Mutex::new(HashMap::new()),
        closed: AtomicBool::new(false),
        attached: AtomicBool::new(false),
        client: CLIENT_DESKTOP.into(),
        peer_pid: None,
        pending_rx: Mutex::new(None),
        chat_rx: Mutex::new(None),
        chat_subscribed: AtomicBool::new(false),
        shell_origins: Mutex::new(HashMap::new()),
    });
    (c, b)
}

#[test]
fn an_unpaired_machine_is_refused_as_invalid_params_with_the_pairing_reason() {
    let p = pair();
    let e = p.propose().unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidParams);
    assert_eq!(
        e.msg,
        format!("unknown machine {}; known: none", p.b.chat.machine())
    );
}

#[test]
fn a_paired_machine_without_spawn_in_allow_refuses_with_the_fix() {
    let p = pair();
    p.link();
    let e = p.propose().unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(
        e.msg,
        format!(
            "machine {} refused spawn_challenge: allow \"spawn_challenge\" in manager-remote.toml on that machine",
            p.b.chat.machine()
        )
    );
}

#[test]
fn a_paired_machine_that_allows_spawn_returns_a_card_for_approval() {
    let p = pair();
    p.link();
    p.allow_spawn();
    let res = p.propose().unwrap();
    assert!(
        res["data"]["card_id"]
            .as_str()
            .is_some_and(|c| c.starts_with("card_")),
        "{res}"
    );
}
