use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tmgr_ipc::decisions::{
  prepare_server_dir, read_line_limited, socket_endpoint, token_ok, write_busy, write_line, Op, Request, Response,
  MAX_WAIT_CARDS, MAX_WAIT_MS, PROTO, SOCK, UNAUTHORIZED,
};
use tmgr_ipc::endpoint;
use tmgr_ipc::server::accept_check;

use super::hub::Hub;
use super::store::FIND_LIMIT;

const READ_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 256;

pub struct Server {
  stop: Arc<AtomicBool>,
  sock: PathBuf,
}

impl Server {
  pub fn start(hub: Arc<Hub>, dir: &Path) -> io::Result<Server> {
    Self::start_limited(hub, dir, MAX_CONNECTIONS)
  }

  fn start_limited(hub: Arc<Hub>, dir: &Path, limit: usize) -> io::Result<Server> {
    tmgr_ipc::dirs::ensure_private_dir(dir)?;
    let listener = endpoint::bind(&socket_endpoint(dir))?;
    let token = prepare_server_dir(dir)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let active = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new().name("decisions-accept".into()).spawn(move || {
      for conn in listener.incoming() {
        if flag.load(Ordering::SeqCst) {
          break;
        }
        let Ok(stream) = conn else {
          std::thread::sleep(Duration::from_millis(50));
          continue;
        };
        if active.fetch_add(1, Ordering::SeqCst) >= limit {
          active.fetch_sub(1, Ordering::SeqCst);
          let _ = stream.set_nonblocking(true);
          let _ = write_busy(&mut &stream);
          continue;
        }
        let (hub, token, active) = (hub.clone(), token.clone(), active.clone());
        let spawned = std::thread::Builder::new().name("decisions-conn".into()).spawn(move || {
          handle(stream, &hub, &token);
          active.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
          log::warn!("[decisions] could not start a connection thread");
        }
      }
    })?;
    Ok(Server { stop, sock: dir.join(SOCK) })
  }
}

impl Drop for Server {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::SeqCst);
    let _ = UnixStream::connect(&self.sock);
    let _ = std::fs::remove_file(&self.sock);
  }
}

fn handle(stream: UnixStream, hub: &Arc<Hub>, token: &str) {
  if accept_check(&stream).is_err() {
    return;
  }
  let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
  let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
  let resp = match read_line_limited(&stream) {
    Ok(Some(line)) => match serde_json::from_slice::<Request>(&line) {
      Ok(req) if !token_ok(token, &req.token) => Response::err(UNAUTHORIZED),
      Ok(req) if req.v != PROTO => Response::err("unsupported protocol version"),
      Ok(req) => dispatch(hub, req.op, &stream),
      Err(_) => Response::err("bad request"),
    },
    Ok(None) => return,
    Err(e) if e.kind() == io::ErrorKind::FileTooLarge => Response::err(e.to_string()),
    Err(_) => Response::err("bad request"),
  };
  let _ = write_line(&mut &stream, &resp);
}

fn peer_alive(stream: &UnixStream) -> bool {
  let mut byte = 0u8;
  let n = unsafe {
    libc::recv(stream.as_raw_fd(), (&mut byte as *mut u8).cast(), 1, libc::MSG_PEEK | libc::MSG_DONTWAIT)
  };
  recv_alive(n, io::Error::last_os_error().raw_os_error().unwrap_or(0))
}

fn recv_alive(n: isize, errno: i32) -> bool {
  n != 0 && (n > 0 || !matches!(errno, libc::ECONNRESET | libc::ECONNABORTED | libc::EPIPE | libc::ENOTCONN))
}

fn dispatch(hub: &Arc<Hub>, op: Op, stream: &UnixStream) -> Response {
  let done = |r: Result<Response, String>| r.unwrap_or_else(Response::err);
  match op {
    Op::Ping => Response {
      ok: true,
      version: Some(env!("CARGO_PKG_VERSION").into()),
      capabilities: vec![tmgr_ipc::actions::CAP_ACTIONS.to_owned()],
      ..Default::default()
    },
    Op::Create { card, inbox } => done(hub.create_with(*card, inbox).map(|created| Response {
      ok: true,
      card_id: Some(created.id),
      outcome: Some(created.outcome.to_owned()),
      similar: created.similar,
      ..Default::default()
    })),
    Op::Find { task, key, query, limit } => done(
      hub
        .find(task.as_deref(), key.as_deref(), query.as_deref(), limit.map_or(FIND_LIMIT, |n| n as usize))
        .map(|found| Response { ok: true, found, ..Default::default() }),
    ),
    Op::Wait { card_id, since, timeout_ms, final_only } => {
      let timeout = Duration::from_millis(timeout_ms.min(MAX_WAIT_MS));
      done(hub.wait_while(&card_id, since, timeout, final_only, &|| peer_alive(stream)).map(|(card_id, event)| Response {
        ok: true,
        card_id: Some(card_id),
        event,
        ..Default::default()
      }))
    }
    Op::WaitAny { cards, timeout_ms, final_only } => {
      if cards.is_empty() {
        return Response::err("no cards to wait on");
      }
      if cards.len() > MAX_WAIT_CARDS {
        return Response::err(format!("too many cards (limit {MAX_WAIT_CARDS})"));
      }
      let cards: Vec<(String, u64)> = cards.into_iter().map(|c| (c.card_id, c.since)).collect();
      let timeout = Duration::from_millis(timeout_ms.min(MAX_WAIT_MS));
      done(hub.wait_any_while(&cards, timeout, final_only, &|| peer_alive(stream)).map(|hit| {
        let (card_id, event) = hit.unzip();
        Response { ok: true, card_id, event, ..Default::default() }
      }))
    }
    Op::Reply { card_id, text, line_replies } => done(hub.reply(&card_id, text, line_replies).map(|card_id| Response {
      ok: true,
      card_id: Some(card_id),
      ..Default::default()
    })),
    Op::ReplyCard { card_id, text, line_replies, card } => {
      done(hub.reply_patched(&card_id, text, line_replies, Some(*card)).map(|(card_id, patch)| Response {
        ok: true,
        card_id: Some(card_id),
        patch,
        ..Default::default()
      }))
    }
    Op::PendingDelivery => {
      done(hub.pending_delivery().map(|pending| Response { ok: true, pending, ..Default::default() }))
    }
    Op::DrainPending { card_ids, older_than_ms, all, expire, reason } => done(
      hub
        .drain_pending(&card_ids, older_than_ms, all, expire, reason.as_deref())
        .map(|drained| Response { ok: true, drained, ..Default::default() }),
    ),
    Op::ReassignPending { card_id, runner_session, reason } => done(
      hub
        .reassign_pending(&card_id, runner_session.as_deref(), reason.as_deref())
        .map(|(card_id, event)| Response { ok: true, card_id: Some(card_id), event: Some(event), ..Default::default() }),
    ),
    Op::Withdraw { card_id, reason, creator, scope, caller_dir, caller_agent, superseded_by } => {
      let auth = super::store::MutationAuth {
        creator: &creator,
        scope: scope.as_deref(),
        caller_dir: caller_dir.as_deref(),
        caller_agent: caller_agent.as_deref(),
      };
      done(hub.withdraw_with(&card_id, &reason, &auth, superseded_by.as_deref()).map(|(card_id, outcome)| Response {
        ok: true,
        card_id: Some(card_id),
        outcome: Some(outcome.to_owned()),
        ..Default::default()
      }))
    }
    Op::BulkWithdraw { ids, key_prefix, pr, reason, creator, scope, caller_dir, caller_agent, superseded_by, dry_run } => {
      let auth = super::store::MutationAuth {
        creator: &creator,
        scope: scope.as_deref(),
        caller_dir: caller_dir.as_deref(),
        caller_agent: caller_agent.as_deref(),
      };
      done(
        hub
          .withdraw_bulk(&ids, key_prefix.as_deref(), pr.as_deref(), &reason, &auth, superseded_by.as_deref(), dry_run)
          .map(|bulk_withdraw| Response { ok: true, bulk_withdraw: Some(bulk_withdraw), ..Default::default() }),
      )
    }
    Op::SetPriority { card_id, priority, creator, scope, caller_dir, caller_agent } => {
      let auth = super::store::MutationAuth {
        creator: &creator,
        scope: scope.as_deref(),
        caller_dir: caller_dir.as_deref(),
        caller_agent: caller_agent.as_deref(),
      };
      done(hub.set_priority_with(&card_id, &priority, &auth).map(|(card_id, outcome)| Response {
        ok: true,
        card_id: Some(card_id),
        outcome: Some(outcome.to_owned()),
        ..Default::default()
      }))
    }
    Op::CloseSession { agent, session } => {
      done(hub.close_session(&agent, &session).map(|n| Response { ok: true, closed: Some(n), ..Default::default() }))
    }
    Op::Stats { days } => {
      done(hub.stats(days).map(|stats| Response { ok: true, stats: Some(stats), ..Default::default() }))
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::Write;
  use std::sync::Mutex;
  use std::time::Instant;
  use tmgr_ipc::decisions::{spool, CardIn, Client, Links, Opt, PatchIn, Source, TOKEN};

  use crate::decisions::hub::Change;
  use crate::decisions::store::{AnswerIn, MessageIn, Store};

  struct Rig {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    hub: Arc<Hub>,
    changes: Arc<Mutex<Vec<usize>>>,
    updates: Arc<Mutex<usize>>,
    _server: Server,
  }

  fn rig() -> Rig {
    let tmp = tempfile::Builder::new().prefix("dq").tempdir_in("/tmp").unwrap();
    let dir = tmp.path().join("d");
    tmgr_ipc::dirs::ensure_private_dir(&dir).unwrap();
    let changes = Arc::new(Mutex::new(Vec::new()));
    let seen = changes.clone();
    let updates = Arc::new(Mutex::new(0));
    let updated = updates.clone();
    let sink: crate::decisions::hub::Sink = Box::new(move |c, n| match c {
      Change::Created { .. } => seen.lock().unwrap().push(n),
      Change::Updated | Change::Finished(_) | Change::Reroute(_) => *updated.lock().unwrap() += 1,
    });
    let hub = Arc::new(Hub::new(Store::open(&dir.join("decisions.db")).unwrap(), sink).with_spool(dir.clone()));
    hub.ingest_spool(&dir);
    let server = Server::start(hub.clone(), &dir).unwrap();
    Rig { _tmp: tmp, dir, hub, changes, updates, _server: server }
  }

  fn card(title: &str) -> CardIn {
    CardIn {
      title: title.into(),
      source: Source { agent: "claude".into(), session: Some("s1".into()), ..Default::default() },
      options: vec![Opt { id: "a".into(), label: "Ship".into(), recommended: true }],
      ..Default::default()
    }
  }

  fn answer_a() -> AnswerIn {
    AnswerIn { choice: Some("a".into()), ..Default::default() }
  }

  fn raw(dir: &Path, line: &str) -> String {
    let mut s = UnixStream::connect(dir.join(SOCK)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(line.as_bytes()).unwrap();
    s.write_all(b"\n").unwrap();
    String::from_utf8(read_line_limited(&s).unwrap().unwrap_or_default()).unwrap()
  }

  #[test]
  fn pending_delivery_lists_unpicked_answers_over_the_socket() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(CardIn { reply_via: "mcp".into(), ..card("Ship?") }).unwrap();
    assert!(c.pending_delivery().unwrap().is_empty());
    r.hub.answer(&id, answer_a()).unwrap();
    let got = c.pending_delivery().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].card_id.as_str(), got[0].delivery_state.as_str()), (id.as_str(), "none"));
    r.hub.record_delivery(&id, 1, "delivered", "agent", "");
    assert!(c.pending_delivery().unwrap().is_empty());
  }

  #[test]
  fn drain_and_reassign_pending_work_over_the_socket() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let a = c.create(CardIn { reply_via: "mcp".into(), ..card("Ack me") }).unwrap();
    let b = c.create(CardIn { reply_via: "cli".into(), ..card("Pick me") }).unwrap();
    let d = c.create(CardIn { reply_via: "mcp".into(), ..card("Reassign me") }).unwrap();
    for id in [&a, &b, &d] {
      r.hub.answer(id, answer_a()).unwrap();
    }
    let drained = c.drain_pending(std::slice::from_ref(&a), None, false, false, Some("done")).unwrap();
    assert_eq!(drained.len(), 1);
    assert_eq!((drained[0].card_id.as_str(), drained[0].via.as_str()), (a.as_str(), "drain"));

    let (picked_id, ev) = c.reassign_pending(&b, None, Some("next-session")).unwrap();
    assert_eq!(picked_id, b);
    assert_eq!(ev.choice.as_deref(), Some("a"));

    let (reassigned_id, ev2) = c.reassign_pending(&d, Some("s_abcdefghij"), None).unwrap();
    assert_eq!((reassigned_id.as_str(), ev2.seq), (d.as_str(), 1));
    assert_eq!(r.hub.delivery_target(&d), "runner:s_abcdefghij");

    let left: Vec<_> = c.pending_delivery().unwrap().into_iter().map(|p| p.card_id).collect();
    assert_eq!(left, vec![d]);
  }

  #[test]
  fn ping_create_and_reject_bad_tokens() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    assert_eq!(c.ping().unwrap().version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
    assert_eq!(c.ping().unwrap().capabilities, ["actions"]);
    let id = c.create(card("Ship?")).unwrap();
    assert_eq!(r.hub.get(&id).unwrap().title, "Ship?");
    assert_eq!(r.changes.lock().unwrap().as_slice(), [1]);
    assert_eq!(c.create(CardIn { id: Some(id.clone()), ..card("Ship?") }).unwrap(), id);
    assert_eq!(r.changes.lock().unwrap().len(), 1);

    let bad = raw(&r.dir, r#"{"v":1,"token":"nope","op":"ping"}"#);
    assert!(bad.contains("unauthorized"), "{bad}");
    let tok = std::fs::read_to_string(r.dir.join(TOKEN)).unwrap();
    let wrong_len = raw(&r.dir, &format!(r#"{{"v":1,"token":"{}","op":"ping"}}"#, &tok.trim()[..8]));
    assert!(wrong_len.contains("unauthorized"));
    let missing = raw(&r.dir, r#"{"v":1,"op":"ping"}"#);
    assert!(missing.contains("bad request"));
    let garbage = raw(&r.dir, "not json");
    assert!(garbage.contains("bad request"));
    let version = raw(&r.dir, &format!(r#"{{"v":9,"token":"{}","op":"ping"}}"#, tok.trim()));
    assert!(version.contains("unsupported"));
    assert!(r.hub.list().unwrap().len() == 1);
  }

  #[test]
  fn an_oversized_request_gets_a_clear_reply_not_a_broken_pipe() {
    let r = rig();
    let mut s = UnixStream::connect(r.dir.join(SOCK)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.set_write_timeout(Some(Duration::from_secs(10))).unwrap();
    let big = vec![b'a'; (tmgr_ipc::decisions::MAX_LINE) + 1_000_000];
    s.write_all(&big).unwrap();
    s.write_all(b"\n").unwrap();
    let reply = String::from_utf8(read_line_limited(&s).unwrap().unwrap_or_default()).unwrap();
    assert!(reply.contains("request too large"), "{reply}");
    assert!(!reply.contains("bad request"));
  }

  #[test]
  fn second_start_fails_without_locking_clients_out() {
    let r = rig();
    let second = Server::start(r.hub.clone(), &r.dir);
    assert!(second.is_err());
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Still here")).unwrap();
    assert_eq!(r.hub.get(&id).unwrap().title, "Still here");
  }

  #[test]
  fn create_errors_come_back_as_responses() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    assert!(c.create(CardIn { title: " ".into(), ..Default::default() }).is_err());
    assert!(c.reply("c_00000000000000000000000000000000", Some("x".into()), vec![]).is_err());
  }

  #[test]
  fn wait_times_out_with_null() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Ship?")).unwrap();
    let t = Instant::now();
    assert!(c.wait(&id, 0, Duration::from_millis(150), false).unwrap().is_none());
    assert!(t.elapsed() >= Duration::from_millis(140));
    assert!(c.wait("c_00000000000000000000000000000000", 0, Duration::ZERO, false).is_err());
  }

  #[test]
  fn a_dropped_client_releases_its_wait_long_before_the_timeout() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Ship?")).unwrap();
    let tok = std::fs::read_to_string(r.dir.join(TOKEN)).unwrap();
    let line = format!(
      r#"{{"v":1,"token":"{}","op":"wait","card_id":"{id}","since":0,"timeout_ms":30000,"final_only":false}}"#,
      tok.trim()
    );
    let mut s = UnixStream::connect(r.dir.join(SOCK)).unwrap();
    s.write_all(line.as_bytes()).unwrap();
    s.write_all(b"\n").unwrap();
    let t = Instant::now();
    while !r.hub.get(&id).unwrap().listening {
      assert!(t.elapsed() < Duration::from_secs(5), "never listening");
      std::thread::sleep(Duration::from_millis(10));
    }
    drop(s);
    let t = Instant::now();
    while r.hub.get(&id).unwrap().listening {
      assert!(t.elapsed() < Duration::from_secs(10), "still listening after the client left");
      std::thread::sleep(Duration::from_millis(50));
    }
  }

  #[test]
  fn only_eof_and_connection_errors_count_as_a_dead_peer() {
    assert!(recv_alive(1, 0));
    assert!(recv_alive(-1, libc::EAGAIN));
    assert!(recv_alive(-1, libc::EINTR));
    assert!(recv_alive(-1, libc::ENOMEM));
    assert!(!recv_alive(0, 0));
    for errno in [libc::ECONNRESET, libc::ECONNABORTED, libc::EPIPE, libc::ENOTCONN] {
      assert!(!recv_alive(-1, errno), "{errno}");
    }
  }

  #[test]
  fn a_live_idle_client_keeps_listening_past_several_alive_steps() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Ship?")).unwrap();
    let tok = std::fs::read_to_string(r.dir.join(TOKEN)).unwrap();
    let line = format!(
      r#"{{"v":1,"token":"{}","op":"wait","card_id":"{id}","since":0,"timeout_ms":30000,"final_only":false}}"#,
      tok.trim()
    );
    let mut s = UnixStream::connect(r.dir.join(SOCK)).unwrap();
    s.write_all(line.as_bytes()).unwrap();
    s.write_all(b"\n").unwrap();
    let t = Instant::now();
    while !r.hub.get(&id).unwrap().listening {
      assert!(t.elapsed() < Duration::from_secs(5), "never listening");
      std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(2500));
    assert!(r.hub.get(&id).unwrap().listening);
    drop(s);
  }

  #[test]
  fn wait_wakes_on_answer_and_final_repeats() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Ship?")).unwrap();
    let (hub, id2) = (r.hub.clone(), id.clone());
    let t = std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(150));
      hub.answer(&id2, answer_a()).unwrap();
    });
    let t0 = Instant::now();
    let e = c.wait(&id, 0, Duration::from_secs(10), false).unwrap().unwrap();
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert!(e.is_final());
    assert_eq!(e.choice_label.as_deref(), Some("Ship"));
    t.join().unwrap();
    for since in [0, 1, 9] {
      assert_eq!(c.wait(&id, since, Duration::from_millis(50), true).unwrap().unwrap().seq, 1);
    }
  }

  fn ask_at(r: &Rig, id: &str, text: &str, thread: Option<(&str, u32)>) {
    let m = MessageIn {
      text: text.into(),
      file: thread.map(|(f, _)| f.into()),
      line: thread.map(|(_, l)| l),
      ..Default::default()
    };
    r.hub.message(id, m).unwrap();
  }

  fn last_message(r: &Rig, id: &str) -> (String, Option<String>, Option<u32>) {
    let m = r.hub.get(id).unwrap().messages.pop().unwrap();
    (m.text, m.file, m.line)
  }

  #[test]
  fn a_reply_with_a_card_patch_updates_the_card_through_the_client() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Ship?")).unwrap();
    let patch = tmgr_ipc::decisions::CardPatch { title: Some("Ship it?".into()), ..Default::default() };
    let status = c.reply_card(&id, Some("updated".into()), vec![], patch).unwrap();
    assert_eq!(status.as_deref(), Some("applied: title changed"));
    let v = r.hub.get(&id).unwrap();
    assert_eq!(v.title, "Ship it?");
    assert_eq!(v.messages.len(), 2);
  }

  #[test]
  fn text_replies_route_by_pending_thread_through_the_client() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Review")).unwrap();

    ask_at(&r, &id, "why?", Some(("web:src/a.vue", 7)));
    c.reply(&id, Some("because".into()), vec![]).unwrap();
    assert_eq!(last_message(&r, &id), ("because".into(), Some("web:src/a.vue".into()), Some(7)));

    c.reply(&id, Some("hello".into()), vec![]).unwrap();
    assert_eq!(last_message(&r, &id), ("hello".into(), None, None));

    ask_at(&r, &id, "one", Some(("a.rs", 3)));
    ask_at(&r, &id, "two", Some(("b.rs", 9)));
    let before = r.hub.get(&id).unwrap().messages.len();
    let line = tmgr_ipc::decisions::LineComment { file: "c.rs".into(), line: 1, side: None, text: "x".into() };
    let err = c.reply(&id, Some("hm".into()), vec![line]).unwrap_err().to_string();
    assert!(err.contains("2 line threads are waiting: a.rs:3, b.rs:9; answer them with line_replies"), "{err}");
    assert_eq!(r.hub.get(&id).unwrap().messages.len(), before);

    ask_at(&r, &id, "in chat", None);
    c.reply(&id, Some("chat wins".into()), vec![]).unwrap();
    assert_eq!(last_message(&r, &id), ("chat wins".into(), None, None));
  }

  #[test]
  fn messages_follow_the_since_cursor() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Review")).unwrap();
    r.hub.message(&id, MessageIn { text: "one".into(), ..Default::default() }).unwrap();
    r.hub.message(&id, MessageIn { text: "two".into(), ..Default::default() }).unwrap();
    let first = c.wait(&id, 0, Duration::from_millis(50), false).unwrap().unwrap();
    assert_eq!((first.seq, first.text.as_deref()), (1, Some("one")));
    let second = c.wait(&id, first.seq, Duration::from_millis(50), false).unwrap().unwrap();
    assert_eq!((second.seq, second.text.as_deref()), (2, Some("two")));
    assert!(c.wait(&id, 2, Duration::from_millis(50), false).unwrap().is_none());
    assert!(c.wait(&id, 0, Duration::from_millis(50), true).unwrap().is_none());
    c.reply(&id, Some("done".into()), vec![]).unwrap();
    assert_eq!(r.hub.get(&id).unwrap().messages.len(), 3);
  }

  #[test]
  fn deferred_unblocks_then_the_final_answer_wins() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let id = c.create(card("Ship?")).unwrap();
    r.hub.answer(&id, AnswerIn { deferred: true, ..Default::default() }).unwrap();
    let d = c.wait(&id, 0, Duration::from_millis(50), false).unwrap().unwrap();
    assert!(d.deferred);
    assert!(c.wait(&id, d.seq, Duration::from_millis(50), true).unwrap().is_none());
    r.hub.answer(&id, answer_a()).unwrap();
    let f = c.wait(&id, d.seq, Duration::from_millis(50), true).unwrap().unwrap();
    assert!(f.is_final() && f.seq == 2);
  }

  #[test]
  fn close_session_over_the_wire() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let hook = CardIn { kind: "stopped".into(), reply_via: "hook".into(), ..card("done") };
    let id = c.create(hook).unwrap();
    assert_eq!(c.close_session("claude", "s1").unwrap(), 1);
    assert_eq!(r.hub.get(&id).unwrap().state, "closed");
  }

  #[test]
  fn spooled_cards_are_taken_in_once() {
    let r = rig();
    let id = spool(&r.dir, &card("while away")).unwrap();
    assert_eq!(r.hub.ingest_spool(&r.dir), 1);
    assert_eq!(r.hub.get(&id).unwrap().title, "while away");
    assert_eq!(r.hub.ingest_spool(&r.dir), 0);
  }

  #[test]
  fn a_spooled_legacy_card_with_a_foreign_scheme_is_kept_without_the_link() {
    let r = rig();
    let legacy = CardIn {
      links: tmgr_ipc::decisions::Links { pr: Some("javascript:alert(1)".into()), task: Some("TM-9".into()), ..Default::default() },
      ..card("legacy")
    };
    let id = spool(&r.dir, &legacy).unwrap();
    assert_eq!(r.hub.ingest_spool(&r.dir), 1);
    assert!(!r.dir.join("inbox").join(format!("{id}.json")).exists());
    let v = r.hub.get(&id).unwrap();
    assert_eq!((v.title.as_str(), v.links.pr, v.links.task.as_deref()), ("legacy", None, Some("TM-9")));
  }

  #[test]
  fn spool_file_survives_a_store_error_and_invalid_cards_are_dropped() {
    let r = rig();
    let inbox = r.dir.join("inbox");
    let id = spool(&r.dir, &card("retry me")).unwrap();
    let file = inbox.join(format!("{id}.json"));
    let db = rusqlite::Connection::open(r.dir.join("decisions.db")).unwrap();
    db.execute_batch("ALTER TABLE cards RENAME TO cards_off").unwrap();
    assert_eq!(r.hub.ingest_spool(&r.dir), 0);
    assert!(file.exists());
    db.execute_batch("ALTER TABLE cards_off RENAME TO cards").unwrap();
    assert_eq!(r.hub.ingest_spool(&r.dir), 1);
    assert!(!file.exists());
    assert_eq!(r.hub.get(&id).unwrap().title, "retry me");

    let bad = spool(&r.dir, &CardIn { title: " ".into(), ..Default::default() }).unwrap();
    let bad_file = inbox.join(format!("{bad}.json"));
    assert_eq!(r.hub.ingest_spool(&r.dir), 0);
    assert!(!bad_file.exists());
  }

  #[test]
  fn liveness_marks_dead_sessions() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let mut a = card("alive");
    a.source.pid = Some(111);
    let mut b = card("dead");
    b.source.pid = Some(222);
    let (ida, idb) = (c.create(a).unwrap(), c.create(b).unwrap());
    r.hub.check_liveness(|pid| pid == 111);
    assert!(!r.hub.get(&ida).unwrap().session_gone);
    assert!(r.hub.get(&idb).unwrap().session_gone);
  }

  fn resend(title: &str, target: &str) -> CardIn {
    CardIn { replaces: Some(target.into()), ..card(title) }
  }

  #[test]
  fn resend_over_the_wire_updates_in_place_without_a_notification() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let (a, outcome) = c.create_outcome(card("first")).unwrap();
    assert_eq!(outcome.as_deref(), Some("created"));
    let before = *r.updates.lock().unwrap();
    let b = tmgr_ipc::decisions::new_card_id();
    let (canon, outcome) = c.create_outcome(CardIn { id: Some(b.clone()), ..resend("second", &a) }).unwrap();
    assert_eq!((canon.as_str(), outcome.as_deref()), (a.as_str(), Some("updated")));
    assert_eq!(r.changes.lock().unwrap().len(), 1);
    assert_eq!(*r.updates.lock().unwrap(), before + 1);
    assert_eq!(r.hub.get(&a).unwrap().title, "second");
    assert_eq!(r.hub.list().unwrap().len(), 1);
    let (again, _) = c.create_outcome(CardIn { id: Some(b), ..resend("third", &a) }).unwrap();
    assert_eq!(again, a);
    assert_eq!(*r.updates.lock().unwrap(), before + 1);
  }

  #[test]
  fn waiters_on_the_old_and_the_new_id_both_get_the_answer() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let a = c.create(card("first")).unwrap();
    let b = tmgr_ipc::decisions::new_card_id();
    assert_eq!(c.create(CardIn { id: Some(b.clone()), ..resend("second", &a) }).unwrap(), a);
    let waiters: Vec<_> = [a.clone(), b]
      .into_iter()
      .map(|id| {
        let dir = r.dir.clone();
        std::thread::spawn(move || Client::open_in(&dir).unwrap().wait(&id, 0, Duration::from_secs(10), true).unwrap())
      })
      .collect();
    std::thread::sleep(Duration::from_millis(150));
    r.hub.answer(&a, answer_a()).unwrap();
    for w in waiters {
      let e = w.join().unwrap().unwrap();
      assert!(e.is_final());
      assert_eq!(e.card_id, a);
    }
  }

  #[test]
  fn reply_and_wait_resolve_aliases_to_the_canonical_id() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let a = c.create(card("first")).unwrap();
    let b = tmgr_ipc::decisions::new_card_id();
    c.create(CardIn { id: Some(b.clone()), ..resend("second", &a) }).unwrap();
    let reply = r.hub.reply(&b, Some("hi".into()), vec![]).unwrap();
    assert_eq!(reply, a);
    c.reply(&b, Some("again".into()), vec![]).unwrap();
    assert_eq!(r.hub.get(&a).unwrap().messages.len(), 2);
    r.hub.message(&b, MessageIn { text: "q".into(), ..Default::default() }).unwrap();
    let (id, event) = r.hub.wait(&b, 0, Duration::from_millis(50), false).unwrap();
    assert_eq!((id, event.unwrap().card_id), (a.clone(), a));
  }

  #[test]
  fn resend_to_an_answered_card_reopens_it_and_waits_for_a_new_answer() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let a = c.create(card("first")).unwrap();
    r.hub.answer(&a, answer_a()).unwrap();
    let b = tmgr_ipc::decisions::new_card_id();
    let (canon, outcome) = c.create_outcome(CardIn { id: Some(b.clone()), ..resend("second", &a) }).unwrap();
    assert_eq!((canon.as_str(), outcome.as_deref()), (a.as_str(), Some("updated")));
    assert_eq!(r.hub.list().unwrap().len(), 1);
    assert!(c.wait(&b, 0, Duration::from_millis(50), true).unwrap().is_none());
    r.hub.answer(&a, answer_a()).unwrap();
    let e = c.wait(&b, 0, Duration::from_millis(50), true).unwrap().unwrap();
    assert_eq!((e.card_id.as_str(), e.choice.as_deref(), e.seq), (a.as_str(), Some("a"), 2));
  }

  fn quiet_hub(dir: &Path) -> Arc<Hub> {
    let sink: crate::decisions::hub::Sink = Box::new(|_, _| {});
    Arc::new(Hub::new(Store::open(&dir.join("decisions.db")).unwrap(), sink).with_spool(dir.to_path_buf()))
  }

  fn private_dir() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::Builder::new().prefix("dq").tempdir_in("/tmp").unwrap();
    let dir = tmp.path().join("d");
    tmgr_ipc::dirs::ensure_private_dir(&dir).unwrap();
    (tmp, dir)
  }

  fn is_unauthorized(e: &io::Error) -> bool {
    e.to_string().contains("unauthorized")
  }

  #[test]
  fn a_held_client_survives_a_restart_with_a_rotated_token() {
    let (_tmp, dir) = private_dir();
    let hub = quiet_hub(&dir);
    let first = Server::start(hub.clone(), &dir).unwrap();
    let held = Client::open_in(&dir).unwrap();
    held.ping().unwrap();
    let old = std::fs::read_to_string(dir.join(TOKEN)).unwrap();
    drop(first);
    let _second = Server::start(hub, &dir).unwrap();
    assert_ne!(old, std::fs::read_to_string(dir.join(TOKEN)).unwrap());
    held.ping().unwrap();
    held.create(card("after the restart")).unwrap();
  }

  #[test]
  fn clients_opened_during_restarts_never_see_unauthorized() {
    let (_tmp, dir) = private_dir();
    let hub = quiet_hub(&dir);
    let mut server = Some(Server::start(hub.clone(), &dir).unwrap());
    let id = Client::open_in(&dir).unwrap().create(card("stress")).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let counts = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)]);
    let workers: Vec<_> = (0..6)
      .map(|n| {
        let (dir, id, stop, counts) = (dir.clone(), id.clone(), stop.clone(), counts.clone());
        std::thread::spawn(move || {
          while !stop.load(Ordering::SeqCst) {
            let r = Client::open_in(&dir).and_then(|c| {
              if n % 2 == 0 {
                c.ping().map(|_| ())
              } else {
                c.wait(&id, 0, Duration::from_millis(5), false).map(|_| ())
              }
            });
            let slot = match r {
              Ok(()) => 0,
              Err(e) if is_unauthorized(&e) => 1,
              Err(_) => 2,
            };
            counts[slot].fetch_add(1, Ordering::SeqCst);
          }
        })
      })
      .collect();
    for i in 0..60u64 {
      drop(server.take());
      std::thread::sleep(Duration::from_millis(i % 4));
      server = Some(Server::start(hub.clone(), &dir).unwrap());
      std::thread::sleep(Duration::from_millis(3));
    }
    stop.store(true, Ordering::SeqCst);
    for w in workers {
      w.join().unwrap();
    }
    let n = |i: usize| counts[i].load(Ordering::SeqCst);
    eprintln!("stress: ok={} unauthorized={} other_errors={}", n(0), n(1), n(2));
    assert_eq!(n(1), 0);
    assert!(n(0) > 0);
  }

  #[test]
  fn cards_aliases_patches_and_answers_survive_a_restart() {
    let (_tmp, dir) = private_dir();
    let hub = quiet_hub(&dir);
    let server = Server::start(hub.clone(), &dir).unwrap();
    let held = Client::open_in(&dir).unwrap();
    let patches = vec![PatchIn { label: "one".into(), text: "diff one".into() }, PatchIn { label: "two".into(), text: "diff two".into() }];
    let a = held.create(CardIn { patches: patches.clone(), ..card("first") }).unwrap();
    let b = tmgr_ipc::decisions::new_card_id();
    assert_eq!(held.create(CardIn { id: Some(b.clone()), patches: patches.clone(), ..resend("second", &a) }).unwrap(), a);
    assert_eq!(hub.get_with_patches(&a).unwrap().1, patches);
    let answered = held.create(card("answered early")).unwrap();
    hub.answer(&answered, answer_a()).unwrap();
    let old_token = std::fs::read_to_string(dir.join(TOKEN)).unwrap();

    drop(server);
    drop(hub);
    std::thread::sleep(Duration::from_millis(200));
    let hub = quiet_hub(&dir);
    hub.ingest_spool(&dir);
    let _server = Server::start(hub.clone(), &dir).unwrap();
    assert_ne!(old_token, std::fs::read_to_string(dir.join(TOKEN)).unwrap());

    assert_eq!(hub.get(&b).unwrap().id, a);
    let (view, kept) = hub.get_with_patches(&a).unwrap();
    assert_eq!(view.title, "second");
    assert_eq!(kept, patches);
    let early = held.wait(&answered, 0, Duration::from_secs(5), true).unwrap().unwrap();
    assert!(early.is_final());
    assert_eq!(early.card_id, answered);

    let waiters: Vec<_> = [a.clone(), b]
      .into_iter()
      .map(|id| {
        let dir = dir.clone();
        std::thread::spawn(move || Client::open_in(&dir).unwrap().wait(&id, 0, Duration::from_secs(10), true).unwrap())
      })
      .collect();
    std::thread::sleep(Duration::from_millis(150));
    hub.answer(&a, answer_a()).unwrap();
    for w in waiters {
      let e = w.join().unwrap().unwrap();
      assert!(e.is_final());
      assert_eq!(e.card_id, a);
    }
    let late = held.wait(&a, 0, Duration::from_secs(5), true).unwrap().unwrap();
    assert!(late.is_final());
  }

  fn stamp(dir: &Path, id: &str, secs: u64) {
    let file = std::fs::File::options().write(true).open(dir.join("inbox").join(format!("{id}.json"))).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
  }

  #[test]
  fn spooled_resends_apply_in_order_and_redelivery_is_idempotent() {
    let r = rig();
    let a = spool(&r.dir, &card("first")).unwrap();
    let b_id = tmgr_ipc::decisions::new_card_id();
    let b_card = CardIn { id: Some(b_id.clone()), ..resend("second", &a) };
    spool(&r.dir, &b_card).unwrap();
    stamp(&r.dir, &a, 1_000);
    stamp(&r.dir, &b_id, 2_000);
    assert_eq!(r.hub.ingest_spool(&r.dir), 1);
    assert_eq!(r.hub.list().unwrap().len(), 1);
    assert_eq!(r.hub.get(&a).unwrap().title, "second");
    assert_eq!(r.hub.get(&b_id).unwrap().id, a);

    let c = Client::open_in(&r.dir).unwrap();
    c.create(resend("third", &a)).unwrap();
    spool(&r.dir, &b_card).unwrap();
    assert_eq!(r.hub.ingest_spool(&r.dir), 0);
    assert_eq!(r.hub.get(&a).unwrap().title, "third");
    assert_eq!(r.changes.lock().unwrap().len(), 0);
  }

  #[test]
  fn wait_for_a_spooled_unknown_id_drains_the_spool_first() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    assert!(c.wait("c_00000000000000000000000000000000", 0, Duration::ZERO, false).is_err());
    let id = spool(&r.dir, &card("while away")).unwrap();
    assert!(c.wait(&id, 0, Duration::from_millis(50), false).unwrap().is_none());
    assert_eq!(r.hub.get(&id).unwrap().title, "while away");
    assert_eq!(r.hub.ingest_spool(&r.dir), 0);
  }

  fn hold_line(dir: &Path, id: &str, timeout_ms: u64) -> String {
    let tok = std::fs::read_to_string(dir.join(TOKEN)).unwrap();
    format!(
      r#"{{"v":1,"token":"{}","op":"wait","card_id":"{id}","since":0,"timeout_ms":{timeout_ms},"final_only":true}}"#,
      tok.trim()
    )
  }

  fn hold(dir: &Path, line: &str, n: usize) -> Vec<UnixStream> {
    (0..n)
      .map(|_| {
        let mut s = loop {
          match UnixStream::connect(dir.join(SOCK)) {
            Ok(s) => break s,
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
          }
        };
        s.write_all(line.as_bytes()).unwrap();
        s.write_all(b"\n").unwrap();
        s
      })
      .collect()
  }

  fn assert_busy_then_recovers(dir: &Path, held: Vec<UnixStream>) {
    let c = Client::open_in(dir).unwrap();
    let t = Instant::now();
    loop {
      let call = Instant::now();
      if let Err(e) = c.ping() {
        assert_eq!(e.kind(), io::ErrorKind::ResourceBusy, "{e}");
        assert!(call.elapsed() < Duration::from_secs(1), "busy took {:?}", call.elapsed());
        break;
      }
      assert!(t.elapsed() < Duration::from_secs(10), "never busy");
      std::thread::sleep(Duration::from_millis(20));
    }
    drop(held);
    let t = Instant::now();
    while c.ping().is_err() {
      assert!(t.elapsed() < Duration::from_secs(15), "still busy after release");
      std::thread::sleep(Duration::from_millis(100));
    }
  }

  #[test]
  fn a_small_limit_answers_busy_instead_of_closing_silently() {
    let r = rig();
    let dir = r.dir.join("limited");
    let _limited = Server::start_limited(r.hub.clone(), &dir, 2).unwrap();
    let id = r.hub.create(card("Held")).unwrap().id;
    let held = hold(&dir, &hold_line(&dir, &id, 30_000), 2);
    assert_busy_then_recovers(&dir, held);
  }

  #[test]
  fn the_real_connection_limit_answers_busy_fast_and_recovers() {
    let r = rig();
    let id = r.hub.create(card("Held")).unwrap().id;
    let held = hold(&r.dir, &hold_line(&r.dir, &id, 60_000), MAX_CONNECTIONS);
    assert_busy_then_recovers(&r.dir, held);
    let c = Client::open_in(&r.dir).unwrap();
    assert!(c.create(card("After")).is_ok());
  }

  fn wc(id: &str, since: u64) -> tmgr_ipc::decisions::WaitCard {
    tmgr_ipc::decisions::WaitCard { card_id: id.into(), since }
  }

  fn three(c: &Client) -> (Vec<String>, Vec<tmgr_ipc::decisions::WaitCard>) {
    let ids: Vec<String> = ["one", "two", "three"].iter().map(|t| c.create(card(t)).unwrap()).collect();
    let cards = ids.iter().map(|i| wc(i, 0)).collect();
    (ids, cards)
  }

  #[test]
  fn wait_any_returns_the_first_answered_card_and_marks_all_listening() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let (ids, cards) = three(&c);
    let dir = r.dir.clone();
    let waiter = std::thread::spawn(move || {
      let c = Client::open_in(&dir).unwrap();
      let t = Instant::now();
      let (_, e) = c.wait_any(&cards, Duration::from_secs(20), false, None).unwrap().unwrap();
      (e, t.elapsed())
    });
    let t = Instant::now();
    while !ids.iter().all(|i| r.hub.get(i).unwrap().listening) {
      assert!(t.elapsed() < Duration::from_secs(5), "not all listening");
      std::thread::sleep(Duration::from_millis(10));
    }
    r.hub.answer(&ids[1], answer_a()).unwrap();
    let (e, took) = waiter.join().unwrap();
    assert_eq!(e.card_id, ids[1]);
    assert!(e.is_final());
    assert!(took < Duration::from_secs(5), "{took:?}");
  }

  #[test]
  fn wait_any_returns_at_once_for_an_already_answered_card_and_times_out_otherwise() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let (ids, cards) = three(&c);
    let t = Instant::now();
    assert!(c.wait_any(&cards, Duration::from_millis(150), false, None).unwrap().is_none());
    assert!(t.elapsed() >= Duration::from_millis(140));
    r.hub.answer(&ids[2], answer_a()).unwrap();
    let t = Instant::now();
    let (_, e) = c.wait_any(&cards, Duration::from_secs(20), false, None).unwrap().unwrap();
    assert_eq!(e.card_id, ids[2]);
    assert!(t.elapsed() < Duration::from_secs(2));
    let past = [wc(&ids[0], 0), wc(&ids[2], e.seq + 5)];
    assert_eq!(c.wait_any(&past, Duration::from_millis(50), true, None).unwrap().unwrap().1.card_id, ids[2]);
  }

  #[test]
  fn wait_any_keys_the_event_by_the_alias_it_was_given() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let a = c.create(card("first")).unwrap();
    let other = c.create(card("other")).unwrap();
    let b = tmgr_ipc::decisions::new_card_id();
    c.create(CardIn { id: Some(b.clone()), ..resend("second", &a) }).unwrap();
    r.hub.answer(&a, answer_a()).unwrap();
    let (key, e) = c.wait_any(&[wc(&other, 0), wc(&b, 0)], Duration::from_secs(5), false, None).unwrap().unwrap();
    assert_eq!((key, e.card_id), (b, a));
  }

  #[test]
  fn wait_any_rejects_empty_and_oversized_lists_without_bad_request() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let err = c.wait_any(&[], Duration::ZERO, false, None).unwrap_err();
    assert!(err.to_string().contains("no cards to wait on"), "{err}");
    assert_ne!(err.kind(), io::ErrorKind::Unsupported);
    let many: Vec<_> = (0..65).map(|i| wc(&format!("c_{i:032}"), 0)).collect();
    let err = c.wait_any(&many, Duration::ZERO, false, None).unwrap_err();
    assert!(err.to_string().contains("too many cards (limit 64)"), "{err}");
    assert_ne!(err.kind(), io::ErrorKind::Unsupported);
    let err = c.wait_any(&[wc("c_00000000000000000000000000000000", 0)], Duration::ZERO, false, None).unwrap_err();
    assert!(!err.to_string().contains("bad request"), "{err}");
  }

  #[test]
  fn similar_and_find_travel_over_the_socket() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let task = "https://tmgr.dev/ws/tasks/211";
    let asked = |title: &str| CardIn {
      question: Some("Should we ship the 2.4 release today?".into()),
      links: Links { task: Some(task.into()), ..Default::default() },
      force_new: Some(false),
      ..card(title)
    };
    let id = c.create(asked("Ship 2.4?")).unwrap();
    r.hub.answer(&id, answer_a()).unwrap();
    let again = c.create_full(asked("Ship 2.4 now?")).unwrap();
    assert_eq!((again.card_id.as_deref(), again.outcome.as_deref()), (Some(id.as_str()), Some("similar")));
    assert_eq!(again.similar.len(), 1);
    let found = c.find(Some(task), None, None, None).unwrap();
    assert_eq!(found.iter().map(|f| f.card_id.as_str()).collect::<Vec<_>>(), [id.as_str()]);
    assert!(c.find(None, None, Some("nomatch"), Some(5)).unwrap().is_empty());
  }

  #[test]
  fn withdraw_and_set_priority_work_over_the_socket_with_the_creator_rule() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let mut a = card("Mine");
    a.creator = vec!["claude:s1".into()];
    a.priority = Some("high".into());
    let id = c.create(a).unwrap();
    assert_eq!(r.hub.get(&id).unwrap().priority, "high");
    let me = vec!["claude:s1".to_owned()];
    let other = vec!["claude:s2".to_owned()];
    assert_eq!(c.set_priority(&id, "urgent", &me).unwrap(), "updated");
    assert_eq!(c.set_priority(&id, "urgent", &me).unwrap(), "same");
    assert_eq!(c.set_priority(&id, "low", &other).unwrap_err().to_string(), "not the creator of this card");
    assert_eq!(c.withdraw(&id, "dup", &other).unwrap_err().to_string(), "not the creator of this card");
    assert_eq!(c.withdraw(&id, "  ", &me).unwrap_err().to_string(), "reason required");
    assert_eq!(c.withdraw(&id, &"x".repeat(501), &me).unwrap_err().to_string(), "reason too long (max 500)");
    assert_eq!(r.hub.get(&id).unwrap().state, "open");
    assert_eq!(c.withdraw(&id, "dup", &me).unwrap(), "withdrawn");
    assert_eq!(c.withdraw(&id, "dup", &me).unwrap(), "already_withdrawn");
    assert_eq!(c.set_priority(&id, "low", &me).unwrap_err().to_string(), "card is closed");
    let e = c.wait(&id, 0, Duration::from_millis(50), true).unwrap().unwrap();
    assert!(e.withdrawn && e.is_final());
    assert_eq!(e.note.as_deref(), Some("dup"));
    assert!(c.find(None, None, Some("mine"), None).unwrap().is_empty());
    assert!(c.pending_delivery().unwrap().is_empty());
    assert_eq!(r.hub.get(&id).unwrap().withdrawn.unwrap().reason, "dup");
  }

  #[test]
  fn an_unknown_op_on_the_socket_is_a_bad_request_so_clients_can_tell_an_old_desktop() {
    let r = rig();
    let token = std::fs::read_to_string(r.dir.join(TOKEN)).unwrap();
    let resp = raw(&r.dir, &format!(r#"{{"v":1,"token":"{}","op":"from_the_future"}}"#, token.trim()));
    assert!(resp.contains("bad request"), "{resp}");
  }

  #[test]
  fn workspace_withdraw_priority_and_bulk_withdraw_work_over_the_socket() {
    let r = rig();
    let c = Client::open_in(&r.dir).unwrap();
    let mut a = card("Codex PR 9");
    a.creator = vec!["codex:s1".into()];
    a.source.cwd = Some("/work/repo".into());
    a.key = Some("review:9:a".into());
    a.links.pr = Some("https://github.com/org/repo/pull/9".into());
    let id_a = c.create(a).unwrap();

    let mut b = card("Codex PR 9 b");
    b.creator = vec!["codex:s1".into()];
    b.source.cwd = Some("/work/repo".into());
    b.key = Some("review:9:b".into());
    b.links.pr = Some("https://github.com/org/repo/pull/9".into());
    let id_b = c.create(b).unwrap();

    let orch = vec!["claude:orch".to_owned()];
    assert_eq!(
      c.set_priority_with(&id_a, "high", &orch, Some("workspace"), Some("/work/repo"), Some("claude")).unwrap(),
      "updated"
    );
    let dry = c
      .withdraw_bulk(&tmgr_ipc::decisions::BulkWithdrawRequest {
        ids: &[],
        key_prefix: Some("review:9:"),
        pr: Some("#9"),
        reason: "cleanup",
        creator: &orch,
        scope: Some("workspace"),
        caller_dir: Some("/work/repo"),
        caller_agent: Some("claude"),
        superseded_by: Some(&id_b),
        dry_run: true,
      })
      .unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.matched, vec![id_a.clone()]);

    let live = c
      .withdraw_bulk(&tmgr_ipc::decisions::BulkWithdrawRequest {
        ids: &[],
        key_prefix: Some("review:9:"),
        pr: Some("#9"),
        reason: "cleanup",
        creator: &orch,
        scope: Some("workspace"),
        caller_dir: Some("/work/repo"),
        caller_agent: Some("claude"),
        superseded_by: Some(&id_b),
        dry_run: false,
      })
      .unwrap();
    assert_eq!(live.withdrawn, vec![id_a.clone()]);
    let w = r.hub.get(&id_a).unwrap().withdrawn.unwrap();
    assert_eq!(w.superseded_by.as_deref(), Some(id_b.as_str()));
    assert_eq!(r.hub.get(&id_b).unwrap().state, "open");
  }
}
