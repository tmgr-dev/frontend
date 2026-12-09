use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tmgr_ipc::decisions::{CardIn, CodeIn, Event, Fact, Inbox, Opt, PatchIn, Secret, Source};
use tmgr_phone::{AckBody, AckResult, Action, AnswerBody, Choice, Dir, HelloBody, HelloCtx, Kind, Pairing, SnapshotBody};

use super::super::hub::Hub;
use super::super::push::{route_with, OpencodeSender, CHANGED, PushErr, Queue, SocketSender};
use super::super::store::{AnswerIn, Store};
use super::audit::Audit;
use super::pairing::PairState;
use super::pins::{MemStore, Pin, PinStore, Pins};
use super::relay::fake::FakeRelay;
use super::relay::{Conn, RelayMsg};
use super::*;

const T0: i64 = 1_700_000_000_000;
const HOUR: i64 = 3_600_000;
const BASE: &str = "http://127.0.0.1:9/api/";
const MBX: &str = "3f2b8c1e-5d4a-4b7e-9c3d-1a2b3c4d5e6f";

#[derive(Default)]
struct FakeHost {
  notes: Mutex<Vec<String>>,
  delivered: Mutex<Vec<(String, String, String)>>,
  hub: Mutex<Option<Arc<Hub>>>,
  before_route: Mutex<Option<Box<dyn FnOnce() + Send>>>,
  outcomes: Mutex<Vec<RouteOutcome>>,
  changed: AtomicUsize,
}

struct NoSocket;

impl SocketSender for NoSocket {
  fn send(&self, _: &str, _: &str, _: &str) -> Result<(), PushErr> {
    panic!("nothing may be typed into a session");
  }
}

struct NoOpencode;

impl OpencodeSender for NoOpencode {
  fn send(&self, _: &str, _: Option<&str>, _: &str, _: &str) -> Result<(), PushErr> {
    panic!("nothing may be sent to opencode");
  }
}

impl Host for FakeHost {
  fn notify(&self, _: &str, body: &str) {
    self.notes.lock().unwrap().push(body.to_owned());
  }

  fn route(&self, card_id: &str, event: &Event, bound: Option<&str>) -> RouteOutcome {
    if let Some(f) = self.before_route.lock().unwrap().take() {
      f();
    }
    self.delivered.lock().unwrap().push((
      card_id.to_owned(),
      event.free_text.clone().or_else(|| event.text.clone()).unwrap_or_default(),
      bound.unwrap_or_default().to_owned(),
    ));
    let hub = self.hub.lock().unwrap().clone().expect("hub");
    let out = route_with(&hub, &Queue::default(), &NoSocket, &NoOpencode, card_id, event, bound);
    self.outcomes.lock().unwrap().push(out);
    out
  }

  fn changed(&self) {
    self.changed.fetch_add(1, Ordering::SeqCst);
  }

  fn open_window(&self) {}
}

struct Phone {
  pin: Pin,
  sign: Vec<u8>,
  kex: Vec<u8>,
  d_sign_pub: Vec<u8>,
  d_kex_pub: Vec<u8>,
}

impl Phone {
  fn pairing(&self) -> Pairing<'_> {
    Pairing { mailbox: &self.pin.mailbox, desktop_fp: &self.pin.desktop_fp, phone_fp: &self.pin.phone_fp }
  }
}

struct Rig {
  phones: Arc<Phones>,
  hub: Arc<Hub>,
  relay: Arc<FakeRelay>,
  host: Arc<FakeHost>,
  clock: Arc<AtomicI64>,
  store: Arc<MemStore>,
  dir: tempfile::TempDir,
  counter: AtomicUsize,
}

fn rig() -> Rig {
  let store = Arc::new(MemStore::default());
  rig_with(store.clone(), store)
}

fn rig_with(store: Arc<MemStore>, pins: Arc<dyn PinStore>) -> Rig {
  let clock = Arc::new(AtomicI64::new(T0));
  let c = clock.clone();
  let dir = tempfile::tempdir().unwrap();
  let hub = Arc::new(Hub::new(Store::open(Path::new(":memory:")).unwrap(), Box::new(|_, _| {})));
  let relay = Arc::new(FakeRelay::default());
  let host = Arc::new(FakeHost::default());
  *host.hub.lock().unwrap() = Some(hub.clone());
  let phones = Phones::new(
    pins,
    relay.clone(),
    hub.clone(),
    host.clone(),
    Audit::new(dir.path().join("audit.jsonl")),
    Box::new(move || c.load(Ordering::SeqCst)),
  );
  Rig { phones, hub, relay, host, clock, store, dir, counter: AtomicUsize::new(1) }
}

fn key(seed: u8) -> Vec<u8> {
  vec![seed; 32]
}

impl Rig {
  fn now(&self) -> i64 {
    self.clock.load(Ordering::SeqCst)
  }

  fn pair(&self, mailbox: &str, name: &str, seed: u8) -> Phone {
    let (ds, dk, ps, pk) = (key(seed), key(seed + 1), key(seed + 2), key(seed + 3));
    let (d_sign_pub, d_kex_pub) = (tmgr_phone::public_key(&ds).unwrap(), tmgr_phone::public_key(&dk).unwrap());
    let (p_sign_pub, p_kex_pub) = (tmgr_phone::public_key(&ps).unwrap(), tmgr_phone::public_key(&pk).unwrap());
    let pin = Pin {
      mailbox: mailbox.into(),
      api_base: BASE.into(),
      user_id: 7,
      desktop_sign_secret: tmgr_phone::b64(&ds),
      desktop_kex_secret: tmgr_phone::b64(&dk),
      desktop_fp: tmgr_phone::fingerprint(&d_sign_pub, &d_kex_pub),
      desktop_token: "DESKTOP-TOKEN-VALUE".into(),
      desktop_name: "Studio Mac".into(),
      phone_sign_pub: tmgr_phone::b64(&p_sign_pub),
      phone_kex_pub: tmgr_phone::b64(&p_kex_pub),
      phone_fp: tmgr_phone::fingerprint(&p_sign_pub, &p_kex_pub),
      phone_name: name.into(),
      last_seq: 0,
      paired_ms: self.now(),
      last_used_ms: 0,
    };
    self.phones.pins.put(&pin).unwrap();
    Phone { pin, sign: ps, kex: pk, d_sign_pub, d_kex_pub }
  }

  fn card(&self, title: &str) -> String {
    let card = CardIn {
      title: title.into(),
      kind: "decision".into(),
      source: Source { agent: "claude".into(), session: Some("s1".into()), ..Default::default() },
      options: vec![
        Opt { id: "a".into(), label: "Ship".into(), recommended: true },
        Opt { id: "b".into(), label: "Hold".into(), recommended: false },
      ],
      ..Default::default()
    };
    self.hub.create(card).unwrap().id
  }

  fn hook_card(&self, title: &str, runner: &str) -> String {
    let card = CardIn {
      title: title.into(),
      kind: "stopped".into(),
      reply_via: "hook".into(),
      source: Source {
        agent: "claude".into(),
        session: Some("s2".into()),
        runner_session: Some(runner.into()),
        ..Default::default()
      },
      ..Default::default()
    };
    self.hub.create(card).unwrap().id
  }

  fn snapshot(&self, p: &Phone) -> SnapshotBody {
    self.phones.refresh_snapshots(true);
    let all = self.relay.0.lock().unwrap().snapshots.clone();
    all
      .iter()
      .rev()
      .find_map(|(sealed, _)| tmgr_phone::open_snapshot(&p.kex, &p.pairing(), &p.d_sign_pub, sealed).ok())
      .unwrap()
  }

  fn bind(&self, p: &Phone, card_id: &str) -> (String, String) {
    let snap = self.snapshot(p);
    let c = snap.cards.iter().find(|c| c.id == card_id).unwrap();
    let v: serde_json::Value = serde_json::from_str(&c.projection).unwrap();
    (c.digest.clone(), v["session"].as_str().unwrap().to_owned())
  }

  fn next_id(&self) -> String {
    format!("{:032x}", self.counter.fetch_add(1, Ordering::SeqCst))
  }

  fn body(
    &self,
    card_id: &str,
    digest: &str,
    session: &str,
    action: Action,
    choice: Option<&str>,
    text: Option<&str>,
  ) -> AnswerBody {
    AnswerBody {
      card_id: card_id.into(),
      card_digest: digest.into(),
      session: session.into(),
      answer_id: self.next_id(),
      issued_at: self.now(),
      action,
      choice: choice.map(Into::into),
      text: text.map(Into::into),
      choices: None,
      reply_to: None,
    }
  }

  fn send(&self, p: &Phone, body: &AnswerBody) -> String {
    let sealed = tmgr_phone::seal_answer(&p.d_kex_pub, &p.pairing(), &p.sign, body).unwrap();
    self.relay.push("answer", &body.answer_id, &sealed)
  }

  fn acks(&self, p: &Phone) -> Vec<AckBody> {
    let posted = self.relay.0.lock().unwrap().posted.clone();
    posted
      .iter()
      .filter(|(k, _, _)| k == "ack")
      .filter_map(|(_, _, b)| tmgr_phone::open_ack(&p.kex, &p.pairing(), &p.d_sign_pub, b).ok())
      .collect()
  }

  fn answer_ack(&self, p: &Phone, body: &AnswerBody) -> AckBody {
    self.send(p, body);
    self.phones.poll_all();
    self.acks(p).into_iter().rev().find(|a| a.answer_id == body.answer_id).expect("an ack")
  }

  fn state(&self, id: &str) -> String {
    self.hub.get(id).unwrap().state
  }

  fn stored_ack(&self, answer_id: &str) -> String {
    let ack = self.hub.stored_phone_ack(answer_id).expect("a stored ack");
    serde_json::from_str::<serde_json::Value>(&ack).unwrap()["result"].as_str().unwrap().to_owned()
  }

  fn typed(&self) -> usize {
    self.host.delivered.lock().unwrap().len()
  }
}

#[test]
fn a_reopened_card_returns_to_the_phone_snapshot_with_the_update_marker() {
  let r = rig();
  let id = r.card("Ship it?");
  r.hub.answer(&id, AnswerIn { choice: Some("a".into()), ..Default::default() }).unwrap();
  assert!(!eligible(&r.hub.get(&id).unwrap()));
  let again = CardIn { replaces: Some(id.clone()), title: "Ship it now?".into(), ..Default::default() };
  assert!(r.hub.create(again).unwrap().reopened);
  let v = r.hub.get(&id).unwrap();
  assert!(eligible(&v));
  let parsed: serde_json::Value = serde_json::from_str(&project(&v, "").unwrap().json).unwrap();
  assert_eq!(parsed["title"], "Updated after close: Ship it now?");
}

#[test]
fn applied_for_an_mcp_card() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  let ack = r.answer_ack(&p, &body);
  assert_eq!(ack.result, AckResult::Applied);
  assert_eq!(ack.label.as_deref(), Some("Ship"));
  let view = r.hub.get(&id).unwrap();
  assert_eq!(view.state, "answered");
  let ev = view.answer.unwrap();
  assert_eq!(ev.choice.as_deref(), Some("a"));
  assert_eq!(ev.via.as_deref(), Some("phone"));
  assert_eq!(ev.via_fp.as_deref(), Some(&p.pin.phone_fp[..8]));
  assert_eq!(r.host.notes.lock().unwrap().as_slice(), ["Answered from iPhone: Ship"]);
  assert_eq!(r.typed(), 0);
  assert!(r.relay.0.lock().unwrap().inbox.is_empty());
  assert!(r.phones.pins.get("mb1").unwrap().unwrap().last_used_ms > 0);
}

#[test]
fn applied_for_a_hook_card_types_into_its_bound_session_only() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.hook_card("Agent stopped", "run-1");
  let (digest, session) = r.bind(&p, &id);
  assert_eq!(session, "runner:run-1");
  let body = r.body(&id, &digest, &session, Action::Answer, None, Some("go on"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  assert_eq!(
    r.host.delivered.lock().unwrap().as_slice(),
    [(id.clone(), "go on".to_owned(), "runner:run-1".to_owned())]
  );
  assert_eq!(r.host.outcomes.lock().unwrap().as_slice(), [RouteOutcome::Queued]);
  assert_eq!(r.host.notes.lock().unwrap().as_slice(), ["Answered from iPhone: Text reply"]);
}

#[test]
fn replay_returns_duplicate_and_applies_once() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  let again = r.answer_ack(&p, &body);
  assert_eq!(again.result, AckResult::Duplicate);
  assert_eq!(again.label.as_deref(), Some("Ship"));
  assert_eq!(r.host.notes.lock().unwrap().len(), 1);
  assert_eq!(r.hub.get(&id).unwrap().answer.unwrap().seq, 1);
}

fn assert_failed_verification(r: &Rig, id: &str, p: &Phone) {
  assert_eq!(r.state(id), "open");
  assert!(r.acks(p).is_empty());
  assert!(r.relay.0.lock().unwrap().inbox.is_empty());
  assert_eq!(r.phones.verification_failures(), 1);
  assert_eq!(r.host.notes.lock().unwrap().as_slice(), ["A message from a paired iPhone failed verification"]);
}

#[test]
fn a_wrong_phone_key_applies_nothing_and_gets_no_ack() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  let sealed = tmgr_phone::seal_answer(&p.d_kex_pub, &p.pairing(), &key(99), &body).unwrap();
  r.relay.push("answer", &body.answer_id, &sealed);
  r.phones.poll_all();
  assert_failed_verification(&r, &id, &p);
}

#[test]
fn tampered_ciphertext_applies_nothing_and_gets_no_ack() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  let sealed = tmgr_phone::seal_answer(&p.d_kex_pub, &p.pairing(), &p.sign, &body).unwrap();
  let mut v: serde_json::Value = serde_json::from_str(&sealed).unwrap();
  let mut ct = tmgr_phone::b64_decode(v["ct"].as_str().unwrap()).unwrap();
  ct[3] ^= 1;
  v["ct"] = tmgr_phone::b64(&ct).into();
  r.relay.push("answer", &body.answer_id, &v.to_string());
  r.phones.poll_all();
  assert_failed_verification(&r, &id, &p);
}

#[test]
fn verification_alerts_are_rate_limited() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  for _ in 0..3 {
    r.relay.push("answer", &r.next_id(), "{}");
  }
  r.phones.poll_all();
  assert_eq!(r.phones.verification_failures(), 3);
  assert_eq!(r.host.notes.lock().unwrap().len(), 1);
  r.clock.fetch_add(11 * 60 * 1000, Ordering::SeqCst);
  r.relay.push("answer", &r.next_id(), "{}");
  r.phones.poll_all();
  assert_eq!(r.host.notes.lock().unwrap().len(), 2);
  assert!(r.acks(&p).is_empty());
}

#[test]
fn a_swapped_card_id_is_changed_and_touches_nothing() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let a = r.card("First");
  let b = r.card("Second");
  let (digest_a, session) = r.bind(&p, &a);
  let body = r.body(&b, &digest_a, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.state(&a), "open");
  assert_eq!(r.state(&b), "open");
}

#[test]
fn a_new_agent_message_makes_the_digest_stale() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  r.hub.reply(&id, Some("actually, wait".into()), vec![]).unwrap();
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.state(&id), "open");
  assert_eq!(r.typed(), 0);
  assert_eq!(r.stored_ack(&body.answer_id), "changed");
}

#[test]
fn a_changed_patch_makes_the_digest_stale() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let patch = |text: &str| tmgr_ipc::decisions::PatchIn { label: "fix".into(), text: text.into() };
  let make = |text: &str, replaces: Option<String>| CardIn {
    title: "Apply?".into(),
    kind: "decision".into(),
    replaces,
    patches: vec![patch(text)],
    source: Source { agent: "claude".into(), session: Some("s1".into()), ..Default::default() },
    options: vec![Opt { id: "a".into(), label: "Ship".into(), recommended: true }],
    ..Default::default()
  };
  let id = r.hub.create(make("+safe\n", None)).unwrap().id;
  let (digest, session) = r.bind(&p, &id);
  r.hub.create(make("+evil\n", Some(id.clone()))).unwrap();
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.state(&id), "open");
}

#[test]
fn an_answer_signed_before_the_session_ended_is_changed() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let card = CardIn {
    title: "Ship?".into(),
    kind: "decision".into(),
    source: Source { agent: "claude".into(), session: Some("s1".into()), pid: Some(4242), ..Default::default() },
    options: vec![Opt { id: "a".into(), label: "Ship".into(), recommended: true }],
    ..Default::default()
  };
  let id = r.hub.create(card).unwrap().id;
  let (digest, session) = r.bind(&p, &id);
  r.hub.check_liveness(|_| false);
  assert!(r.hub.get(&id).unwrap().session_gone);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.state(&id), "open");
}

#[test]
fn a_moved_session_target_is_changed_and_nothing_is_typed() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.hook_card("Agent stopped", "run-1");
  let (digest, _) = r.bind(&p, &id);
  let body = r.body(&id, &digest, "runner:run-2", Action::Answer, None, Some("rm -rf /"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.typed(), 0);
  assert_eq!(r.state(&id), "open");
}

#[test]
fn a_target_change_between_the_check_and_delivery_types_nothing_and_acks_changed() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let card = CardIn {
    title: "Agent stopped".into(),
    kind: "stopped".into(),
    reply_via: "hook".into(),
    source: Source {
      agent: "claude".into(),
      session: Some("s2".into()),
      runner_session: Some("run-1".into()),
      ..Default::default()
    },
    ..Default::default()
  };
  let endpoint = "/tmp/cc-socks/77.sock";
  let inbox = Inbox {
    kind: "claude".into(),
    endpoint: endpoint.into(),
    token: Some(Secret::new("tok")),
    session: Some("sess-1".into()),
  };
  let id = r.hub.create_with(card, Some(inbox)).unwrap().id;
  let (digest, session) = r.bind(&p, &id);
  assert!(session.starts_with("claude:sess-1@") && session.ends_with("|runner:run-1"));
  let hub = r.hub.clone();
  let moved = id.clone();
  *r.host.before_route.lock().unwrap() = Some(Box::new(move || hub.drop_target(&moved, endpoint)));
  let body = r.body(&id, &digest, &session, Action::Answer, None, Some("go on"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.host.outcomes.lock().unwrap().as_slice(), [RouteOutcome::TargetChanged]);
  let d = r.hub.get(&id).unwrap().delivery.unwrap();
  assert_eq!((d.state.as_str(), d.detail.as_str()), ("undelivered", CHANGED));
  assert_eq!(r.stored_ack(&body.answer_id), "changed");
}

#[test]
fn a_replay_after_a_route_time_target_change_returns_the_changed_ack() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let card = CardIn {
    title: "Agent stopped".into(),
    kind: "stopped".into(),
    reply_via: "hook".into(),
    source: Source { agent: "claude".into(), session: Some("s2".into()), ..Default::default() },
    ..Default::default()
  };
  let endpoint = "/tmp/cc-socks/77.sock";
  let inbox = Inbox {
    kind: "claude".into(),
    endpoint: endpoint.into(),
    token: Some(Secret::new("tok")),
    session: Some("sess-1".into()),
  };
  let id = r.hub.create_with(card, Some(inbox)).unwrap().id;
  let (digest, session) = r.bind(&p, &id);
  let hub = r.hub.clone();
  let moved = id.clone();
  *r.host.before_route.lock().unwrap() = Some(Box::new(move || hub.drop_target(&moved, endpoint)));
  let body = r.body(&id, &digest, &session, Action::Answer, None, Some("go on"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.typed(), 1);
}

#[test]
fn a_session_label_re_registered_with_another_endpoint_is_changed_and_nothing_is_sent() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let card = CardIn {
    title: "Agent stopped".into(),
    kind: "stopped".into(),
    reply_via: "hook".into(),
    source: Source { agent: "claude".into(), session: Some("s2".into()), ..Default::default() },
    ..Default::default()
  };
  let inbox = |endpoint: &str| Inbox {
    kind: "claude".into(),
    endpoint: endpoint.into(),
    token: Some(Secret::new("tok")),
    session: Some("sess-1".into()),
  };
  let id = r.hub.create_with(card.clone(), Some(inbox("/tmp/cc-socks/77.sock"))).unwrap().id;
  let (digest, session) = r.bind(&p, &id);
  r.hub.drop_target(&id, "/tmp/cc-socks/77.sock");
  r.hub.create_with(CardIn { id: Some(id.clone()), ..card }, Some(inbox("/tmp/cc-socks/88.sock"))).unwrap();
  let body = r.body(&id, &digest, &session, Action::Answer, None, Some("secret"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Changed);
  assert_eq!(r.state(&id), "open");
}

#[test]
fn expired_and_future_issued_at_are_refused() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let mut old = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  old.issued_at = r.now() - 25 * HOUR;
  assert_eq!(r.answer_ack(&p, &old).result, AckResult::Expired);
  let mut future = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  future.issued_at = r.now() + 10 * 60 * 1000;
  assert_eq!(r.answer_ack(&p, &future).result, AckResult::Expired);
  assert_eq!(r.state(&id), "open");
}

#[test]
fn a_replay_after_the_window_is_expired_not_duplicate() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  r.clock.fetch_add(25 * HOUR, Ordering::SeqCst);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Expired);
}

#[test]
fn only_an_applied_answer_extends_the_pairing() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  let used = r.phones.pins.get("mb1").unwrap().unwrap().last_used_ms;
  r.clock.fetch_add(HOUR, Ordering::SeqCst);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Duplicate);
  let again = r.body(&id, &digest, &session, Action::Answer, Some("b"), None);
  assert_eq!(r.answer_ack(&p, &again).result, AckResult::Closed);
  let mut stale = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  stale.issued_at = r.now() - 25 * HOUR;
  assert_eq!(r.answer_ack(&p, &stale).result, AckResult::Expired);
  assert_eq!(r.phones.pins.get("mb1").unwrap().unwrap().last_used_ms, used);
}

#[test]
fn a_revoked_pairing_gets_ack_revoked_and_applies_nothing() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  let mid = r.send(&p, &body);
  r.phones.pins.delete("mb1").unwrap();
  let msg = RelayMsg { id: mid, kind: "answer".into(), reference: body.answer_id.clone(), body: String::new() };
  r.phones.handle_answer(&p.pin, &msg).unwrap();
  assert_eq!(r.acks(&p)[0].result, AckResult::Revoked);
  assert_eq!(r.state(&id), "open");
}

struct ChangedAfterFirstRead {
  inner: Arc<MemStore>,
  armed: std::sync::atomic::AtomicBool,
  replacement: Option<String>,
}

impl PinStore for ChangedAfterFirstRead {
  fn get(&self, account: &str) -> Result<Option<String>, String> {
    let v = self.inner.get(account)?;
    if account != "index" && self.armed.swap(false, Ordering::SeqCst) {
      match &self.replacement {
        Some(r) => self.inner.set(account, r)?,
        None => self.inner.delete(account)?,
      }
    }
    Ok(v)
  }

  fn set(&self, account: &str, value: &str) -> Result<(), String> {
    self.inner.set(account, value)
  }

  fn delete(&self, account: &str) -> Result<(), String> {
    self.inner.delete(account)
  }
}

fn answer_after_pin_change(replace: impl FnOnce(&Pin) -> Option<Pin>) -> (Rig, Phone, String, String) {
  let mem = Arc::new(MemStore::default());
  let probe = rig();
  let p = probe.pair("mb1", "Pocket", 10);
  let replacement = replace(&p.pin).map(|pin| serde_json::to_string(&pin).unwrap());
  let flaky = Arc::new(ChangedAfterFirstRead { inner: mem.clone(), armed: Default::default(), replacement });
  let r = rig_with(mem, flaky.clone());
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  let mid = r.send(&p, &body);
  let sealed = r.relay.0.lock().unwrap().inbox.iter().find(|m| m.id == mid).unwrap().body.clone();
  let msg = RelayMsg { id: mid.clone(), kind: "answer".into(), reference: body.answer_id.clone(), body: sealed };
  flaky.armed.store(true, Ordering::SeqCst);
  r.phones.handle_answer(&p.pin, &msg).unwrap();
  (r, p, id, body.answer_id)
}

#[test]
fn a_revoke_after_the_first_pairing_check_still_rejects_the_answer() {
  let (r, p, id, answer_id) = answer_after_pin_change(|_| None);
  assert_eq!(r.acks(&p).last().unwrap().result, AckResult::Revoked);
  assert_eq!(r.state(&id), "open");
  assert!(r.hub.stored_phone_ack(&answer_id).is_none());
  assert!(r.relay.0.lock().unwrap().inbox.is_empty());
}

#[test]
fn a_re_pairing_after_the_first_pairing_check_rejects_the_answer() {
  let (r, _, id, answer_id) = answer_after_pin_change(|pin| {
    let mut fresh = pin.clone();
    fresh.phone_sign_pub = tmgr_phone::b64(&tmgr_phone::public_key(&key(90)).unwrap());
    Some(fresh)
  });
  assert_eq!(r.state(&id), "open");
  assert!(r.hub.stored_phone_ack(&answer_id).is_none());
}

#[test]
fn an_unused_pairing_expires_after_thirty_days() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  r.send(&p, &body);
  r.clock.fetch_add(31 * 24 * HOUR, Ordering::SeqCst);
  assert!(r.phones.list().unwrap().is_empty());
  r.phones.poll_all();
  assert_eq!(r.acks(&p)[0].result, AckResult::Revoked);
  assert!(r.relay.0.lock().unwrap().mailbox_deleted);
  assert!(r.phones.pins.get("mb1").unwrap().is_none());
  assert_eq!(r.state(&id), "open");
}

#[test]
fn use_extends_the_thirty_days() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  r.clock.fetch_add(20 * 24 * HOUR, Ordering::SeqCst);
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Defer, None, None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  r.clock.fetch_add(20 * 24 * HOUR, Ordering::SeqCst);
  assert_eq!(r.phones.list().unwrap().len(), 1);
}

#[test]
fn explicit_revoke_deletes_the_pin_first_and_cleans_the_relay() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let aid = r.next_id();
  r.relay.push("answer", &aid, "x");
  let pin = r.phones.revoke("mb1").unwrap();
  assert!(r.phones.pins.get("mb1").unwrap().is_none());
  assert!(!r.relay.0.lock().unwrap().mailbox_deleted);
  r.phones.cleanup_revoked(&pin);
  assert!(r.relay.0.lock().unwrap().mailbox_deleted);
  assert_eq!(r.acks(&p)[0].result, AckResult::Revoked);
  assert!(r.phones.revoke("mb1").is_err());
}

#[test]
fn a_closed_card_reports_the_winner_and_label() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  r.hub.answer(&id, AnswerIn { choice: Some("b".into()), ..Default::default() }).unwrap();
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  let ack = r.answer_ack(&p, &body);
  assert_eq!(ack.result, AckResult::Closed);
  assert_eq!(ack.winner.as_deref(), Some("Studio Mac"));
  assert_eq!(ack.label.as_deref(), Some("Hold"));
}

#[test]
fn the_first_phone_wins_and_the_second_sees_its_name() {
  let r = rig();
  let a = r.pair("mb1", "Pocket", 10);
  let b = r.pair("mb2", "Tablet", 30);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&a, &id);
  let first = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  let second = r.body(&id, &digest, &session, Action::Answer, Some("b"), None);
  for (phone, body) in [(&a, &first), (&b, &second)] {
    let sealed = tmgr_phone::seal_answer(&phone.d_kex_pub, &phone.pairing(), &phone.sign, body).unwrap();
    let msg = RelayMsg { id: "m".into(), kind: "answer".into(), reference: body.answer_id.clone(), body: sealed };
    r.phones.handle_answer(&phone.pin, &msg).unwrap();
  }
  let ack = r.acks(&b).into_iter().find(|x| x.answer_id == second.answer_id).unwrap();
  assert_eq!(ack.result, AckResult::Closed);
  assert_eq!(ack.winner.as_deref(), Some("Pocket"));
  assert_eq!(ack.label.as_deref(), Some("Ship"));
}

#[test]
fn defer_and_dismiss_map_to_the_card_states() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Later?");
  let (digest, session) = r.bind(&p, &id);
  let defer = r.body(&id, &digest, &session, Action::Defer, None, None);
  let ack = r.answer_ack(&p, &defer);
  assert_eq!((ack.result, ack.label.as_deref()), (AckResult::Applied, Some("Deferred")));
  assert_eq!(r.state(&id), "deferred");
  let (digest, session) = r.bind(&p, &id);
  let dismiss = r.body(&id, &digest, &session, Action::Dismiss, None, None);
  assert_eq!(r.answer_ack(&p, &dismiss).label.as_deref(), Some("Dismissed"));
  assert_eq!(r.state(&id), "dismissed");
}

#[test]
fn invalid_answers_are_recorded_and_never_apply_later() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let long = "x".repeat(1001);
  let cases = [
    r.body(&id, &digest, &session, Action::Answer, Some("zzz"), None),
    r.body(&id, &digest, &session, Action::Answer, None, Some(&long)),
    r.body(&id, &digest, &session, Action::Answer, None, None),
    r.body(&id, &digest, &session, Action::Defer, Some("a"), None),
  ];
  for body in &cases {
    assert_eq!(r.answer_ack(&p, body).result, AckResult::Invalid);
  }
  assert_eq!(r.state(&id), "open");
  assert_eq!(r.answer_ack(&p, &cases[0]).result, AckResult::Duplicate);
  let ok = r.body(&id, &digest, &session, Action::Answer, None, Some(&"y".repeat(1000)));
  assert_eq!(r.answer_ack(&p, &ok).result, AckResult::Applied);
}

#[test]
fn a_rejected_answer_id_can_never_apply_later() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let mut early = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  early.card_digest = "0".repeat(64);
  assert_eq!(r.answer_ack(&p, &early).result, AckResult::Changed);
  early.card_digest = digest;
  assert_eq!(r.answer_ack(&p, &early).result, AckResult::Duplicate);
  assert_eq!(r.state(&id), "open");
}

#[test]
fn ineligible_views_are_refused() {
  let r = rig();
  let id = r.card("Ship it?");
  let mut view = r.hub.get(&id).unwrap();
  assert!(eligible(&view));
  view.reply_via = "other".into();
  assert!(!eligible(&view));
  view.reply_via = "hook".into();
  assert!(eligible(&view));
  view.state = "answered".into();
  assert!(!eligible(&view));
}

#[test]
fn snapshot_seq_never_decreases() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  r.card("One");
  let mut seqs = Vec::new();
  for step in [0, 0, -5000, 0] {
    r.clock.fetch_add(step, Ordering::SeqCst);
    seqs.push(r.snapshot(&p).seq);
  }
  assert!(seqs.windows(2).all(|w| w[1] > w[0]), "{seqs:?}");
  let mut pin = r.phones.pins.get("mb1").unwrap().unwrap();
  pin.last_seq = 0;
  r.phones.pins.put(&pin).unwrap();
  r.clock.fetch_add(10_000, Ordering::SeqCst);
  assert!(r.snapshot(&p).seq > *seqs.last().unwrap());
}

#[test]
fn the_seq_is_persisted_before_the_upload() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  r.card("One");
  r.relay.0.lock().unwrap().fail_snapshot = true;
  r.phones.refresh_snapshots(true);
  assert_eq!(r.phones.pins.get("mb1").unwrap().unwrap().last_seq, T0);
}

#[test]
fn nudge_only_when_a_new_open_card_appears() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  r.card("One");
  r.phones.refresh_snapshots(false);
  r.card("Two");
  r.clock.fetch_add(10, Ordering::SeqCst);
  r.phones.refresh_snapshots(false);
  r.phones.refresh_snapshots(false);
  let id = r.hub.list().unwrap()[0].id.clone();
  r.hub.reply(&id, Some("note".into()), vec![]).unwrap();
  r.phones.refresh_snapshots(false);
  let nudges: Vec<bool> = r.relay.0.lock().unwrap().snapshots.iter().map(|s| s.1).collect();
  assert_eq!(nudges, [true, true, false]);
}

fn pendings(r: &Rig) -> Vec<u32> {
  r.relay.0.lock().unwrap().pendings.clone()
}

fn nudges(r: &Rig) -> Vec<bool> {
  r.relay.0.lock().unwrap().snapshots.iter().map(|s| s.1).collect()
}

#[test]
fn first_upload_nudges_only_with_an_open_card() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  r.phones.refresh_snapshots(true);
  let id = r.card("One");
  r.hub.answer(&id, AnswerIn { deferred: true, ..Default::default() }).unwrap();
  r.phones.synced.lock().unwrap().clear();
  r.phones.refresh_snapshots(true);
  assert_eq!(nudges(&r), [false, false]);
  r.card("Two");
  r.phones.synced.lock().unwrap().clear();
  r.phones.refresh_snapshots(true);
  assert_eq!(nudges(&r), [false, false, true]);
}

#[test]
fn pending_counts_open_cards_beyond_the_cap_and_not_deferred() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  r.phones.refresh_snapshots(true);
  for i in 0..32 {
    r.card(&format!("Card {i}"));
  }
  let kept = r.card("Kept");
  r.hub.answer(&kept, AnswerIn { deferred: true, ..Default::default() }).unwrap();
  r.phones.refresh_snapshots(true);
  assert_eq!(pendings(&r), [0, 32]);
}

#[test]
fn pending_is_clamped_to_999() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  for i in 0..1005 {
    r.card(&format!("Card {i}"));
  }
  r.phones.refresh_snapshots(true);
  assert_eq!(pendings(&r), [999]);
}

#[test]
fn snapshots_hold_only_eligible_cards_capped_with_more() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  for i in 0..35 {
    r.card(&format!("Card {i}"));
  }
  let done = r.card("Done");
  r.hub.answer(&done, AnswerIn { choice: Some("a".into()), ..Default::default() }).unwrap();
  let snap = r.snapshot(&p);
  assert_eq!((snap.cards.len(), snap.more), (30, 5));
  assert!(snap.cards.iter().all(|c| c.id != done));
  assert_eq!(snap.desktop_name, "Studio Mac");
}

#[test]
fn projection_is_deterministic_and_capped() {
  let r = rig();
  let id = r.card("Big");
  r.hub.reply(&id, Some("m".repeat(1900)), vec![]).unwrap();
  let big = CardIn {
    title: "Huge".into(),
    context: Some("c".repeat(20_000)),
    source: Source { agent: "claude".into(), ..Default::default() },
    ..Default::default()
  };
  let huge = r.hub.create(big).unwrap().id;
  let (v1, v2) = (r.hub.get(&id).unwrap(), r.hub.get(&id).unwrap());
  let a = project(&v1, "").unwrap();
  assert_eq!(a.json, project(&v2, "").unwrap().json);
  assert_eq!(a.digest, tmgr_phone::digest(&a.json));
  assert!(a.json.starts_with(r#"{"p":3,"kind":"decision","reply_via":"mcp","agent":"claude""#));
  let h = project(&r.hub.get(&huge).unwrap(), "").unwrap();
  assert!(h.json.len() <= 16 * 1024);
  let parsed: serde_json::Value = serde_json::from_str(&h.json).unwrap();
  assert_eq!(parsed["context_cut"], true);
  assert!(parsed["context"].as_str().unwrap().chars().count() <= 8000);
}

fn signature_of(p: &Phone, kind: Kind, sealed: &str) -> p256::ecdsa::Signature {
  let opened = tmgr_phone::open(&p.kex, &p.pin.mailbox, Dir::D2p, sealed, &[kind]).unwrap();
  let inner: serde_json::Value = serde_json::from_slice(&opened.plaintext).unwrap();
  let raw = tmgr_phone::b64_decode(inner["sig"].as_str().unwrap()).unwrap();
  p256::ecdsa::Signature::from_der(&raw).unwrap()
}

#[test]
fn desktop_signatures_are_low_s() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("One");
  for _ in 0..8 {
    r.clock.fetch_add(1, Ordering::SeqCst);
    r.snapshot(&p);
  }
  let snapshots = r.relay.0.lock().unwrap().snapshots.clone();
  for (sealed, _) in &snapshots {
    assert!(signature_of(&p, Kind::Snapshot, sealed).normalize_s().is_none());
  }
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Defer, None, None);
  r.answer_ack(&p, &body);
  let ack = r.relay.0.lock().unwrap().posted.iter().find(|m| m.0 == "ack").unwrap().2.clone();
  assert!(signature_of(&p, Kind::Ack, &ack).normalize_s().is_none());
}

struct Pairer {
  r: Rig,
  ps: Vec<u8>,
  pk: Vec<u8>,
}

fn begin(r: Rig) -> Pairer {
  r.phones.begin_pairing(BASE, 7, MBX, "dtok", "ptok", "Studio Mac").unwrap();
  Pairer { r, ps: key(50), pk: key(51) }
}

impl Pairer {
  fn hello(&self, user: i64, name: &str, secret_override: Option<Vec<u8>>) -> String {
    let (d_kex, d_fp, secret) = {
      let g = self.r.phones.pairing.lock().unwrap();
      let p = g.as_ref().unwrap();
      (tmgr_phone::public_key(&p.kex_secret).unwrap(), p.desktop_fp.clone(), p.secret.clone())
    };
    let ctx = HelloCtx { host: BASE, user_id: user, mailbox: MBX, desktop_fp: &d_fp };
    let body = HelloBody::build(
      &ctx,
      &secret_override.unwrap_or(secret),
      &tmgr_phone::public_key(&self.ps).unwrap(),
      &tmgr_phone::public_key(&self.pk).unwrap(),
      name,
      "NEXT-PHONE-TOKEN",
    )
    .unwrap();
    tmgr_phone::seal_hello(&d_kex, &ctx, &self.ps, &body).unwrap()
  }

  fn code(&self) -> String {
    self.r.phones.pairing.lock().unwrap().as_ref().unwrap().hello.as_ref().unwrap().0.code.clone()
  }

  fn state(&self) -> PairState {
    self.r.phones.pairing_view().unwrap().state
  }
}

#[test]
fn pairing_happy_path_pins_the_phone_and_uploads_a_snapshot() {
  let p = begin(rig());
  let view = p.r.phones.pairing_view().unwrap();
  assert_eq!(view.state, PairState::Waiting);
  assert!(view.qr_svg_data_url.starts_with("data:image/svg+xml;base64,"));
  p.r.relay.push("hello", "hello", &p.hello(7, "My iPhone", None));
  p.r.phones.poll_pairing();
  assert_eq!(p.state(), PairState::Confirm);
  assert_eq!(p.r.phones.pairing_view().unwrap().phone_name.as_deref(), Some("My iPhone"));
  p.r.card("Q");
  p.r.phones.confirm(&p.code()).unwrap();
  assert_eq!(p.state(), PairState::Done);
  let st = p.r.relay.0.lock().unwrap();
  assert_eq!(st.phone_token.as_deref(), Some("NEXT-PHONE-TOKEN"));
  assert_eq!(st.posted[0].0, "pair_ok");
  assert_eq!(st.snapshots.len(), 1);
  drop(st);
  let list = p.r.phones.list().unwrap();
  assert_eq!((list.len(), list[0].name.as_str(), list[0].last_used_ms), (1, "My iPhone", 0));
  let pin = p.r.phones.pins.get(MBX).unwrap().unwrap();
  let (sign_pub, kex_pub) = (tmgr_phone::public_key(&p.ps).unwrap(), tmgr_phone::public_key(&p.pk).unwrap());
  assert_eq!(pin.phone_fp, tmgr_phone::fingerprint(&sign_pub, &kex_pub));
  let pairing = Pairing { mailbox: MBX, desktop_fp: &pin.desktop_fp, phone_fp: &pin.phone_fp };
  let d_sign_pub = tmgr_phone::public_key(&pin.keys().unwrap().sign_secret).unwrap();
  let sealed = p.r.relay.0.lock().unwrap().posted[0].2.clone();
  let ok = tmgr_phone::open_pair_ok(&p.pk, &pairing, &d_sign_pub, &sealed).unwrap();
  assert_eq!(ok.desktop_name, "Studio Mac");
  assert!(p.r.dir.path().join("audit.jsonl").exists());
}

#[test]
fn a_second_different_hello_aborts_the_pairing() {
  let mut p = begin(rig());
  p.r.relay.push("hello", "hello", &p.hello(7, "My iPhone", None));
  p.r.phones.poll_pairing();
  assert_eq!(p.state(), PairState::Confirm);
  p.ps = key(60);
  p.pk = key(61);
  p.r.relay.push("hello", "hello", &p.hello(7, "Intruder", None));
  p.r.phones.poll_pairing();
  assert_eq!(p.state(), PairState::Failed);
  assert!(p.r.relay.0.lock().unwrap().mailbox_deleted);
  assert!(p.r.phones.confirm("123456").is_err());
}

#[test]
fn hellos_for_another_user_or_secret_are_dropped() {
  let p = begin(rig());
  p.r.relay.push("hello", "hello", &p.hello(8, "Other user", None));
  p.r.relay.push("hello", "hello", &p.hello(7, "No secret", Some(key(1))));
  p.r.phones.poll_pairing();
  assert_eq!(p.state(), PairState::Waiting);
  assert!(p.r.relay.0.lock().unwrap().inbox.is_empty());
}

#[test]
fn three_wrong_codes_fail_the_pairing_and_delete_the_mailbox() {
  let p = begin(rig());
  p.r.relay.push("hello", "hello", &p.hello(7, "My iPhone", None));
  p.r.phones.poll_pairing();
  let good = p.code();
  let wrong = if good == "000000" { "000001" } else { "000000" };
  p.r.phones.confirm(wrong).unwrap();
  assert_eq!(p.r.phones.pairing_view().unwrap().attempts_left, 2);
  p.r.phones.confirm(wrong).unwrap();
  p.r.phones.confirm(wrong).unwrap();
  assert_eq!(p.state(), PairState::Failed);
  assert!(p.r.relay.0.lock().unwrap().mailbox_deleted);
  assert!(p.r.phones.confirm(&good).is_err());
  assert!(p.r.phones.list().unwrap().is_empty());
}

#[test]
fn the_qr_expires_after_five_minutes() {
  let p = begin(rig());
  p.r.clock.fetch_add(5 * 60 * 1000, Ordering::SeqCst);
  assert_eq!(p.state(), PairState::Failed);
  assert!(p.r.relay.0.lock().unwrap().mailbox_deleted);
  p.r.phones.cancel();
  assert!(p.r.phones.pairing_view().is_none());
}

#[test]
fn at_most_three_phones_and_expired_ones_do_not_count() {
  let r = rig();
  for (i, n) in ["a", "b", "c"].iter().enumerate() {
    r.pair(&format!("mb{n}"), n, 10 + 10 * i as u8);
  }
  assert!(r.phones.begin_pairing(BASE, 7, MBX, "dtok", "ptok", "Mac").is_err());
  r.clock.fetch_add(31 * 24 * HOUR, Ordering::SeqCst);
  assert!(r.phones.begin_pairing(BASE, 7, MBX, "dtok", "ptok", "Mac").is_ok());
}

#[test]
fn untrusted_api_bases_are_refused() {
  let r = rig();
  assert!(r.phones.begin_pairing("https://evil.example/api/", 7, MBX, "dtok", "ptok", "Mac").is_err());
  assert!(r.phones.begin_pairing(BASE, 7, "../x", "dtok", "ptok", "Mac").is_err());
}

#[test]
fn debug_output_never_shows_tokens_or_keys() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let conn: Conn = p.pin.conn();
  let msg = RelayMsg { id: "1".into(), kind: "answer".into(), reference: "r".into(), body: "SEALED-BODY".into() };
  let shown = format!("{:?} {:?} {:?}", p.pin, conn, msg);
  for secret in ["DESKTOP-TOKEN-VALUE", &p.pin.desktop_sign_secret, &p.pin.desktop_kex_secret, "SEALED-BODY"] {
    assert!(!shown.contains(secret), "{shown}");
  }
  let pairer = begin(rig());
  let shown = format!("{:?}", pairer.r.phones.pairing.lock().unwrap().as_ref().unwrap());
  assert!(!shown.contains("dtok") && !shown.contains("ptok"), "{shown}");
}

#[test]
fn pins_use_an_index_and_survive_a_new_pins_handle() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  r.pair("mb2", "Tablet", 30);
  let again = Pins::new(r.store.clone() as Arc<dyn PinStore>);
  assert_eq!(again.list().unwrap().len(), 2);
  again.delete("mb1").unwrap();
  assert_eq!(again.list().unwrap().len(), 1);
}

#[test]
fn an_update_after_a_revoke_does_not_resurrect_the_pin() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  let held = r.phones.pins.get("mb1").unwrap().unwrap();
  r.phones.revoke("mb1").unwrap();
  let out = r.phones.pins.update("mb1", |p| p.last_seq = held.last_seq + 1).unwrap();
  assert!(out.is_none());
  assert!(r.phones.pins.get("mb1").unwrap().is_none());
  assert!(r.phones.pins.list().unwrap().is_empty());
}

#[test]
fn update_changes_a_live_pin_in_place() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  let out = r.phones.pins.update("mb1", |p| p.last_seq = 9).unwrap().unwrap();
  assert_eq!(out.last_seq, 9);
  assert_eq!(r.phones.pins.get("mb1").unwrap().unwrap().last_seq, 9);
  assert_eq!(r.phones.pins.list().unwrap().len(), 1);
}

#[test]
fn a_non_uuid_mailbox_is_refused_and_cannot_collide_with_the_index() {
  let r = rig();
  for bad in ["index", "mbx-1", "3f2b8c1e-5d4a-4b7e-9c3d-1a2b3c4d5e6", "3f2b8c1e-5d4a-4b7e-9c3d-1a2b3c4d5e6g"] {
    assert!(r.phones.begin_pairing(BASE, 7, bad, "dtok", "ptok", "Mac").is_err(), "{bad}");
  }
  assert!(r.phones.begin_pairing(BASE, 7, MBX, "dtok", "ptok", "Mac").is_ok());
}

#[test]
fn the_phone_name_in_the_pairing_view_is_cleaned() {
  let p = begin(rig());
  p.r.relay.push("hello", "hello", &p.hello(7, "  My\u{7}iPhone\n ", None));
  p.r.phones.poll_pairing();
  assert_eq!(p.r.phones.pairing_view().unwrap().phone_name.as_deref(), Some("MyiPhone"));
}

#[test]
fn at_most_a_hundred_messages_are_processed_per_poll() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  for _ in 0..150 {
    r.relay.push("answer", &r.next_id(), "{}");
  }
  r.phones.poll_all();
  assert_eq!(r.phones.verification_failures(), 100);
  assert_eq!(r.relay.0.lock().unwrap().inbox.len(), 50);
}

#[test]
fn messages_with_unsafe_ids_are_dropped_unprocessed() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  for id in ["../x", "a/b", "", &"a".repeat(65)] {
    r.relay.push_with_id(id, "answer", &r.next_id(), "{}");
  }
  r.phones.poll_all();
  assert_eq!(r.phones.verification_failures(), 0);
  assert!(r.relay.0.lock().unwrap().deleted.is_empty());
  assert!(!r.dir.path().join("audit.jsonl").exists());
}

#[test]
fn a_replayed_message_id_is_audited_once() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  for _ in 0..3 {
    r.relay.push_with_id("same", "answer", &r.next_id(), "{}");
    r.phones.poll_all();
  }
  let log = std::fs::read_to_string(r.dir.path().join("audit.jsonl")).unwrap();
  assert_eq!(log.lines().filter(|l| l.contains("verify_failed")).count(), 1);
  assert_eq!(r.phones.verification_failures(), 3);
}

fn verify_failed_lines(r: &Rig) -> usize {
  std::fs::read_to_string(r.dir.path().join("audit.jsonl")).unwrap().lines().filter(|l| l.contains("verify_failed")).count()
}

#[test]
fn a_reused_message_id_with_a_different_body_is_audited_again() {
  let r = rig();
  r.pair("mb1", "Pocket", 10);
  for body in ["{}", "{\"a\":1}", "{}"] {
    r.relay.push_with_id("same", "answer", &r.next_id(), body);
    r.phones.poll_all();
  }
  assert_eq!(verify_failed_lines(&r), 2);
}

#[test]
fn the_same_message_id_in_another_mailbox_is_audited() {
  let r = rig();
  let first = r.pair("mb1", "Pocket", 10).pin;
  let second = r.pair("mb2", "Tablet", 20).pin;
  let msg = RelayMsg { id: "same".into(), kind: "answer".into(), reference: String::new(), body: "{}".into() };
  r.phones.verification_failed(&first, &msg);
  r.phones.verification_failed(&second, &msg);
  r.phones.verification_failed(&second, &msg);
  assert_eq!(verify_failed_lines(&r), 2);
}

#[test]
fn the_failure_dedupe_evicts_one_entry_at_a_time() {
  let r = rig();
  let pin = r.pair("mb1", "Pocket", 10).pin;
  let msg = |id: usize| RelayMsg { id: format!("m{id}"), kind: "answer".into(), reference: String::new(), body: "{}".into() };
  for i in 0..1025 {
    r.phones.verification_failed(&pin, &msg(i));
  }
  assert_eq!(verify_failed_lines(&r), 1025);
  r.phones.verification_failed(&pin, &msg(1024));
  r.phones.verification_failed(&pin, &msg(1));
  assert_eq!(verify_failed_lines(&r), 1025);
  r.phones.verification_failed(&pin, &msg(0));
  assert_eq!(verify_failed_lines(&r), 1026);
}

#[test]
fn the_audit_file_stays_near_its_cap() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("audit.jsonl");
  let audit = Audit::new(path.clone());
  let big = "x".repeat(50_000);
  for i in 0..300 {
    audit.append(i, "verify_failed", &[("message", &big)]);
  }
  let size = std::fs::metadata(&path).unwrap().len();
  assert!(size <= audit::MAX_BYTES + 60_000, "{size}");
}

#[test]
fn pairing_polls_handle_a_hundred_hellos_and_drop_unsafe_ids() {
  let p = begin(rig());
  for _ in 0..150 {
    p.r.relay.push("hello", "hello", "{}");
  }
  p.r.relay.push_with_id("../x", "hello", "hello", "{}");
  p.r.phones.poll_pairing();
  assert_eq!(p.r.relay.0.lock().unwrap().inbox.len(), 51);
  assert!(p.r.phones.pairing.lock().unwrap().as_ref().unwrap().seen.len() <= 100);
}

fn plain_hook_card(r: &Rig, title: &str) -> String {
  let card = CardIn {
    title: title.into(),
    kind: "decision".into(),
    reply_via: "hook".into(),
    source: Source { agent: "claude".into(), session: Some("s3".into()), ..Default::default() },
    ..Default::default()
  };
  r.hub.create(card).unwrap().id
}

fn owner_texts(r: &Rig, id: &str) -> Vec<String> {
  r.hub.get(id).unwrap().messages.iter().filter(|m| m.author == "owner").map(|m| m.text.clone()).collect()
}

fn snapshots_sent(r: &Rig) -> usize {
  r.relay.0.lock().unwrap().snapshots.len()
}

fn hold_wait(r: &Rig, id: &str) -> std::thread::JoinHandle<()> {
  let (hub, id) = (r.hub.clone(), id.to_owned());
  let t = std::thread::spawn(move || {
    let _ = hub.wait(&id, 0, std::time::Duration::from_secs(20), false);
  });
  std::thread::sleep(std::time::Duration::from_millis(150));
  t
}

#[test]
fn chat_is_applied_keeps_the_card_open_and_adds_an_owner_message() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Chat, None, Some("wait for CI"));
  let ack = r.answer_ack(&p, &body);
  assert_eq!((ack.result, ack.label.as_deref()), (AckResult::Applied, Some("Message")));
  let view = r.hub.get(&id).unwrap();
  assert_eq!(view.state, "open");
  assert!(view.answer.is_none());
  assert_eq!(owner_texts(&r, &id), ["wait for CI"]);
  let event = r.hub.wait(&id, 0, std::time::Duration::ZERO, false).unwrap().1.unwrap();
  assert_eq!((event.kind.as_str(), event.text.as_deref(), event.via.as_deref()), ("message", Some("wait for CI"), Some("phone")));
  assert_eq!(event.via_fp.as_deref(), Some(&p.pin.phone_fp[..8]));
  assert_eq!(r.host.notes.lock().unwrap().as_slice(), ["Message from iPhone"]);
  assert_eq!(r.host.outcomes.lock().unwrap().len(), 1);
  assert!(r.phones.pins.get("mb1").unwrap().unwrap().last_used_ms > 0);
}

#[test]
fn a_replayed_chat_is_a_duplicate_and_stores_one_message() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Chat, None, Some("once"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Duplicate);
  assert_eq!(owner_texts(&r, &id), ["once"]);
  assert_eq!(r.host.notes.lock().unwrap().len(), 1);
}

#[test]
fn chat_for_a_stale_session_is_changed_and_stores_nothing() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.hook_card("Agent stopped", "run-1");
  let (digest, _) = r.bind(&p, &id);
  let chat = r.body(&id, &digest, "runner:run-0", Action::Chat, None, Some("old session"));
  assert_eq!(r.answer_ack(&p, &chat).result, AckResult::Changed);
  assert!(owner_texts(&r, &id).is_empty());
  assert_eq!(r.typed(), 0);
  assert_eq!(r.state(&id), "open");
}

#[test]
fn chat_after_new_messages_on_the_same_session_still_goes() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.hook_card("Agent stopped", "run-1");
  let (_, session) = r.bind(&p, &id);
  let chat = r.body(&id, &"0".repeat(64), &session, Action::Chat, None, Some("go on"));
  assert_eq!(r.answer_ack(&p, &chat).result, AckResult::Applied);
  assert_eq!(owner_texts(&r, &id), ["go on"]);
}

#[test]
fn chat_is_routed_bound_to_the_session_it_was_written_for() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.hook_card("Agent stopped", "run-1");
  let (digest, session) = r.bind(&p, &id);
  let chat = r.body(&id, &digest, &session, Action::Chat, None, Some("go on"));
  assert_eq!(r.answer_ack(&p, &chat).result, AckResult::Applied);
  assert_eq!(r.host.delivered.lock().unwrap().as_slice(), [(id.clone(), "go on".to_owned(), "runner:run-1".to_owned())]);
}

#[test]
fn a_target_change_before_chat_delivery_is_acked_changed_and_types_nothing() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let card = CardIn {
    title: "Agent stopped".into(),
    kind: "stopped".into(),
    reply_via: "hook".into(),
    source: Source { agent: "claude".into(), session: Some("s2".into()), ..Default::default() },
    ..Default::default()
  };
  let endpoint = "/tmp/cc-socks/77.sock";
  let inbox = Inbox {
    kind: "claude".into(),
    endpoint: endpoint.into(),
    token: Some(Secret::new("tok")),
    session: Some("sess-1".into()),
  };
  let id = r.hub.create_with(card, Some(inbox)).unwrap().id;
  let (digest, session) = r.bind(&p, &id);
  let hub = r.hub.clone();
  let moved = id.clone();
  *r.host.before_route.lock().unwrap() = Some(Box::new(move || hub.drop_target(&moved, endpoint)));
  let chat = r.body(&id, &digest, &session, Action::Chat, None, Some("go on"));
  assert_eq!(r.answer_ack(&p, &chat).result, AckResult::Changed);
  assert_eq!(r.host.outcomes.lock().unwrap().as_slice(), [RouteOutcome::TargetChanged]);
  assert_eq!(owner_texts(&r, &id), ["go on"]);
}

#[test]
fn chat_on_a_closed_card_is_closed_and_stores_nothing() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  r.hub.answer(&id, AnswerIn { choice: Some("b".into()), ..Default::default() }).unwrap();
  let body = r.body(&id, &digest, &session, Action::Chat, None, Some("too late"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Closed);
  assert!(owner_texts(&r, &id).is_empty());
}

#[test]
fn chat_on_a_hook_card_that_is_not_stopped_is_not_eligible() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = plain_hook_card(&r, "Hook only");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Chat, None, Some("hello"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::NotEligible);
  assert!(owner_texts(&r, &id).is_empty());
  assert_eq!(r.typed(), 0);
}

#[test]
fn chat_with_empty_long_or_choice_input_is_invalid() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let long = "x".repeat(1001);
  let cases = [
    r.body(&id, &digest, &session, Action::Chat, None, None),
    r.body(&id, &digest, &session, Action::Chat, None, Some("   ")),
    r.body(&id, &digest, &session, Action::Chat, None, Some(&long)),
    r.body(&id, &digest, &session, Action::Chat, Some("a"), Some("hi")),
  ];
  for body in &cases {
    assert_eq!(r.answer_ack(&p, body).result, AckResult::Invalid);
  }
  assert!(owner_texts(&r, &id).is_empty());
}

#[test]
fn the_projection_is_v2_with_message_seq_chat_and_task_flags() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  r.hub.message(&id, tmgr_ipc_message("hi")).unwrap();
  let hook = plain_hook_card(&r, "Hook only");
  let stopped = r.hook_card("Stopped", "run-1");
  let linked = r
    .hub
    .create(CardIn {
      title: "Linked".into(),
      source: Source { agent: "claude".into(), ..Default::default() },
      links: tmgr_ipc::decisions::Links { task: Some("https://tmgr.dev/ws/tasks/5".into()), ..Default::default() },
      ..Default::default()
    })
    .unwrap()
    .id;
  let snap = r.snapshot(&p);
  let proj = |id: &str| -> serde_json::Value {
    serde_json::from_str(&snap.cards.iter().find(|c| c.id == id).unwrap().projection).unwrap()
  };
  let a = proj(&id);
  assert_eq!((a["p"].as_u64(), a["chat"].as_bool(), a["task"].as_bool()), (Some(3), Some(true), Some(false)));
  assert_eq!(a["messages"][0]["seq"], 1);
  assert!(a["messages"][0]["created_ms"].as_i64().unwrap() > 0);
  assert_eq!(proj(&hook)["chat"], false);
  assert_eq!(proj(&stopped)["chat"], true);
  assert_eq!(proj(&linked)["task"], true);
}

fn tmgr_ipc_message(text: &str) -> crate::decisions::store::MessageIn {
  crate::decisions::store::MessageIn { text: text.into(), ..Default::default() }
}

#[test]
fn the_snapshot_reports_listening_for_an_mcp_card_with_a_blocked_wait_and_nothing_for_hook_cards() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let hook = plain_hook_card(&r, "Hook only");
  let live = |s: &SnapshotBody, id: &str| s.cards.iter().find(|c| c.id == id).unwrap().live.clone().unwrap();
  let before = r.snapshot(&p);
  assert_eq!(live(&before, &id).listening, Some(false));
  let waiter = hold_wait(&r, &id);
  let during = r.snapshot(&p);
  assert_eq!(live(&during, &id).listening, Some(true));
  assert_eq!(live(&during, &hook).listening, None);
  assert_eq!(during.cards.iter().find(|c| c.id == id).unwrap().digest, before.cards.iter().find(|c| c.id == id).unwrap().digest);
  r.hub.answer(&id, AnswerIn { dismissed: true, ..Default::default() }).unwrap();
  waiter.join().unwrap();
}

#[test]
fn delivered_ms_appears_once_the_agent_picks_the_message_up() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Chat, None, Some("ping"));
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  let messages = |r: &Rig| r.snapshot(&p).cards.iter().find(|c| c.id == id).unwrap().live.clone().unwrap().messages;
  let first = messages(&r);
  assert_eq!((first.len(), first[0].seq, first[0].delivered_ms), (1, 1, None));
  assert!(r.hub.wait(&id, 0, std::time::Duration::ZERO, false).unwrap().1.is_some());
  let second = messages(&r);
  assert!(second[0].delivered_ms.is_some());
  assert_eq!(second[0].saved_ms, None);
}

#[test]
fn live_messages_cover_only_the_messages_the_projection_kept() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  for i in 0..12 {
    r.hub.message(&id, tmgr_ipc_message(&format!("{i}{}", "m".repeat(1900)))).unwrap();
  }
  let card = r.snapshot(&p).cards.into_iter().find(|c| c.id == id).unwrap();
  let parsed: serde_json::Value = serde_json::from_str(&card.projection).unwrap();
  let kept: Vec<u64> = parsed["messages"].as_array().unwrap().iter().map(|m| m["seq"].as_u64().unwrap()).collect();
  assert!(!kept.is_empty() && kept.len() < 12);
  assert_eq!(card.live.unwrap().messages.iter().map(|m| m.seq).collect::<Vec<_>>(), kept);
}

#[test]
fn a_listening_card_refreshes_every_minute_and_an_idle_one_every_five() {
  let r = rig();
  let _p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  r.phones.refresh_snapshots(false);
  let idle = snapshots_sent(&r);
  r.clock.fetch_add(61_000, Ordering::SeqCst);
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), idle);
  r.clock.fetch_add(5 * 60_000, Ordering::SeqCst);
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), idle + 1);
  let waiter = hold_wait(&r, &id);
  r.phones.refresh_snapshots(false);
  let base = snapshots_sent(&r);
  r.clock.fetch_add(30_000, Ordering::SeqCst);
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), base);
  r.clock.fetch_add(29_000, Ordering::SeqCst);
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), base + 1);
  r.clock.fetch_add(44_000, Ordering::SeqCst);
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), base + 1);
  r.clock.fetch_add(15_000, Ordering::SeqCst);
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), base + 2);
  r.hub.answer(&id, AnswerIn { dismissed: true, ..Default::default() }).unwrap();
  waiter.join().unwrap();
}

#[test]
fn the_pairing_qr_is_an_https_universal_link_around_the_raw_payload() {
  let link = super::pairing::pair_link(br#"{"v":1}"#);
  let body = link.strip_prefix("https://tmgr.dev/pair#tmgr-pair:v1:").unwrap();
  use base64::Engine;
  assert_eq!(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body).unwrap(), br#"{"v":1}"#);
  assert!(!link.contains('?') && link.matches('#').count() == 1);
}

#[test]
fn the_largest_pairing_link_still_fits_in_a_qr_code() {
  let link = super::pairing::pair_link(&vec![b'x'; 1100]);
  assert!(link.starts_with("https://tmgr.dev/pair#tmgr-pair:v1:"));
  assert!(super::pairing::qr_data_url(&link).is_ok());
}

fn two_options() -> Vec<Opt> {
  vec![
    Opt { id: "a".into(), label: "Ship".into(), recommended: true },
    Opt { id: "b".into(), label: "Hold".into(), recommended: false },
  ]
}

fn card_of(r: &Rig, reply_via: &str, options: Vec<Opt>) -> String {
  let card = CardIn {
    title: "Pick".into(),
    kind: "decision".into(),
    reply_via: reply_via.into(),
    source: Source {
      agent: "claude".into(),
      session: Some("s1".into()),
      runner_session: Some("run-9".into()),
      ..Default::default()
    },
    options,
    ..Default::default()
  };
  r.hub.create(card).unwrap().id
}

fn pick(id: &str, note: Option<&str>) -> Choice {
  Choice { id: id.into(), note: note.map(Into::into) }
}

fn v2_body(r: &Rig, id: &str, digest: &str, session: &str, choices: Vec<Choice>) -> AnswerBody {
  AnswerBody {
    choices: Some(choices.clone()),
    ..r.body(id, digest, session, Action::Answer, Some(&choices[0].id), None)
  }
}

fn projection_of(r: &Rig, p: &Phone, id: &str) -> serde_json::Value {
  let snap = r.snapshot(p);
  let c = snap.cards.iter().find(|c| c.id == id).unwrap();
  assert!(c.projection.len() <= projection::CARD_MAX);
  serde_json::from_str(&c.projection).unwrap()
}

#[test]
fn a_v2_answer_applies_every_choice_and_note() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let mut body = v2_body(&r, &id, &digest, &session, vec![pick("a", Some("after the release")), pick("b", None)]);
  body.text = Some("thanks".into());
  let ack = r.answer_ack(&p, &body);
  assert_eq!(ack.result, AckResult::Applied);
  assert_eq!(ack.label.as_deref(), Some("Ship, Hold"));
  let ev = r.hub.get(&id).unwrap().answer.unwrap();
  assert_eq!(ev.choice.as_deref(), Some("a"));
  assert_eq!(ev.choice_label.as_deref(), Some("Ship"));
  assert_eq!(
    serde_json::to_value(&ev.choices).unwrap(),
    serde_json::json!([{"id": "a", "label": "Ship", "note": "after the release"}, {"id": "b", "label": "Hold"}])
  );
  assert_eq!(ev.note.as_deref(), Some("Chosen: a, b\na: after the release"));
  assert_eq!(ev.free_text.as_deref(), Some("thanks"));
  assert_eq!(ev.via.as_deref(), Some("phone"));
  assert_eq!(r.host.notes.lock().unwrap().as_slice(), ["Answered from iPhone: Ship, Hold"]);
}

#[test]
fn a_v2_answer_with_one_choice_puts_its_note_in_the_summary() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = v2_body(&r, &id, &digest, &session, vec![pick("b", Some("not yet"))]);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  let ev = r.hub.get(&id).unwrap().answer.unwrap();
  assert_eq!((ev.choice.as_deref(), ev.note.as_deref()), (Some("b"), Some("not yet")));
  assert_eq!(ev.choices.len(), 1);
}

#[test]
fn a_v1_answer_keeps_the_event_without_choices() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  let ev = r.hub.get(&id).unwrap().answer.unwrap();
  assert!(ev.choices.is_empty() && ev.note.is_none());
  assert!(!serde_json::to_string(&ev).unwrap().contains("choices"));
}

fn invalid_v2(r: &Rig, p: &Phone, id: &str, choices: Vec<Choice>) {
  let (digest, session) = r.bind(p, id);
  let body = v2_body(r, id, &digest, &session, choices);
  assert_eq!(r.answer_ack(p, &body).result, AckResult::Invalid);
  assert_eq!(r.state(id), "open");
  assert!(r.host.notes.lock().unwrap().is_empty());
}

#[test]
fn a_v2_answer_with_an_unknown_option_is_invalid() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  invalid_v2(&r, &p, &id, vec![pick("a", None), pick("zzz", None)]);
}

#[test]
fn several_choices_need_a_multi_card() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let hook = card_of(&r, "hook", two_options());
  invalid_v2(&r, &p, &hook, vec![pick("a", None), pick("b", None)]);
}

#[test]
fn a_note_needs_a_notes_card() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let hook = card_of(&r, "hook", two_options());
  invalid_v2(&r, &p, &hook, vec![pick("a", Some("why"))]);
}

#[test]
fn a_single_option_card_takes_a_note_but_not_two_choices() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = card_of(&r, "mcp", vec![Opt { id: "a".into(), label: "Ship".into(), recommended: true }]);
  invalid_v2(&r, &p, &id, vec![pick("a", None), pick("b", None)]);
  let (digest, session) = r.bind(&p, &id);
  let body = v2_body(&r, &id, &digest, &session, vec![pick("a", Some("ok"))]);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
}

#[test]
fn a_replayed_v2_answer_is_a_duplicate_and_a_stale_digest_is_changed() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  let (digest, session) = r.bind(&p, &id);
  let stale = v2_body(&r, &id, &"0".repeat(64), &session, vec![pick("a", None), pick("b", None)]);
  assert_eq!(r.answer_ack(&p, &stale).result, AckResult::Changed);
  let body = v2_body(&r, &id, &digest, &session, vec![pick("a", None), pick("b", None)]);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Applied);
  let again = r.answer_ack(&p, &body);
  assert_eq!(again.result, AckResult::Duplicate);
  assert_eq!(again.label.as_deref(), Some("Ship, Hold"));
  assert_eq!(r.hub.get(&id).unwrap().answer.unwrap().seq, 1);
}

#[test]
fn the_task_comment_lists_every_label_and_note() {
  let card = CardIn { title: "Pick".into(), ..Default::default() };
  let ev = Event {
    kind: "answer".into(),
    seq: 4,
    choice: Some("a".into()),
    choice_label: Some("Ship".into()),
    choices: vec![
      tmgr_ipc::decisions::ChoiceOut { id: "a".into(), label: "Ship".into(), note: Some("after release".into()) },
      tmgr_ipc::decisions::ChoiceOut { id: "b".into(), label: "Hold".into(), note: None },
    ],
    note: Some("Chosen: a, b\na: after release".into()),
    ..Default::default()
  };
  let body = super::super::store::comment_body(&card, &ev, "cid");
  assert!(body.contains("Answer: Ship, Hold"), "{body}");
  assert!(body.contains("Note on Ship: after release"), "{body}");
  assert!(!body.contains("Chosen:"), "{body}");
}

#[test]
fn the_projection_advertises_multi_and_notes_by_reply_via_and_options() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let flags = |id: &str| {
    let v = projection_of(&r, &p, id);
    (v["p"].as_u64().unwrap(), v["multi"].as_bool().unwrap(), v["notes"].as_bool().unwrap())
  };
  assert_eq!(flags(&card_of(&r, "mcp", two_options())), (3, true, true));
  assert_eq!(flags(&card_of(&r, "cli", two_options())), (3, true, true));
  assert_eq!(flags(&card_of(&r, "mcp", two_options()[..1].to_vec())), (3, false, true));
  assert_eq!(flags(&card_of(&r, "mcp", vec![])), (3, false, false));
  assert_eq!(flags(&card_of(&r, "hook", two_options())), (3, false, false));
}

fn long_lines(n: usize, width: usize) -> String {
  (0..n).map(|i| format!("{i:04}{}", "x".repeat(width))).collect::<Vec<_>>().join("\n")
}

fn patch_of(lines: usize) -> String {
  let body: String = (0..lines).map(|i| format!("+added {i}\n")).collect();
  format!("diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,{} @@\n ctx\n-gone\n{body}", lines + 1)
}

#[test]
fn the_projection_carries_code_and_the_first_patch() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r
    .hub
    .create(CardIn {
      title: "Review".into(),
      options: two_options(),
      code: Some(CodeIn { file: "src/a.rs".into(), start: 10, text: "fn a() {\n  b();\n}".into() }),
      patches: vec![PatchIn { label: "one".into(), text: patch_of(2) }, PatchIn { label: "two".into(), text: patch_of(5) }],
      ..Default::default()
    })
    .unwrap()
    .id;
  let v = projection_of(&r, &p, &id);
  assert_eq!(v["code"], serde_json::json!({"file": "src/a.rs", "start": 10, "lines": ["fn a() {", "  b();", "}"]}));
  assert_eq!(v["code_cut"], false);
  assert_eq!(v["diff_cut"], false);
  assert_eq!(v["diff"]["file"], "src/a.rs");
  let lines = v["diff"]["lines"].as_array().unwrap();
  let kinds: Vec<&str> = lines.iter().map(|l| l["kind"].as_str().unwrap()).collect();
  assert_eq!(kinds, ["hunk", "ctx", "del", "add", "add"]);
  assert_eq!(lines[0]["text"], "@@ -1,1 +1,3 @@");
  assert_eq!(lines[3]["text"], "added 0");
  assert_eq!(v["title"], "Review");
  assert_eq!(v["options"].as_array().unwrap().len(), 2);
}

#[test]
fn a_card_without_code_or_patches_has_null_code_and_diff() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let v = projection_of(&r, &p, &r.card("Plain"));
  assert!(v["code"].is_null() && v["diff"].is_null());
  assert_eq!((v["code_cut"].as_bool(), v["diff_cut"].as_bool()), (Some(false), Some(false)));
}

#[test]
fn big_code_is_cut_before_context_and_dropped_when_it_still_does_not_fit() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let context = "c".repeat(6000);
  let mk = |code_lines: usize| {
    r.hub
      .create(CardIn {
        title: format!("Big {code_lines}"),
        context: Some(context.clone()),
        options: two_options(),
        code: Some(CodeIn { file: "f.rs".into(), start: 1, text: long_lines(code_lines, 200) }),
        patches: vec![PatchIn { label: "p".into(), text: patch_of(3000) }],
        ..Default::default()
      })
      .unwrap()
      .id
  };
  let v = projection_of(&r, &p, &mk(100));
  assert_eq!(v["context"].as_str().unwrap().len(), 6000);
  assert_eq!(v["context_cut"], false);
  assert_eq!(v["code_cut"], true);
  assert!(v["code"]["lines"].as_array().unwrap().len() <= 40);
  assert_eq!(v["diff_cut"], true);
  let tight = r
    .hub
    .create(CardIn {
      title: "Tight".into(),
      context: Some("c".repeat(8000)),
      facts: (0..5).map(|_| Fact { state: "ok".into(), text: "f".repeat(1000), link: None }).collect(),
      options: two_options(),
      code: Some(CodeIn { file: "f.rs".into(), start: 1, text: long_lines(50, 300) }),
      ..Default::default()
    })
    .unwrap()
    .id;
  let v = projection_of(&r, &p, &tight);
  assert!(v["code"].is_null());
  assert_eq!(v["code_cut"], true);
  assert_eq!(v["context"].as_str().unwrap().len(), 8000);
  assert_eq!(v["facts"].as_array().unwrap().len(), 5);
}

#[test]
fn a_very_long_line_is_cut_and_flagged() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r
    .hub
    .create(CardIn {
      title: "Wide".into(),
      code: Some(CodeIn { file: "w.rs".into(), start: 1, text: "y".repeat(1000) }),
      ..Default::default()
    })
    .unwrap()
    .id;
  let v = projection_of(&r, &p, &id);
  assert_eq!(v["code"]["lines"][0].as_str().unwrap().len(), 300);
  assert_eq!(v["code_cut"], true);
}

#[test]
fn a_chat_reply_to_carries_into_the_message_event_and_projection() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let id = r.card("Ship it?");
  r.hub.message(&id, tmgr_ipc_message("first")).unwrap();
  let (digest, session) = r.bind(&p, &id);
  let mut body = r.body(&id, &digest, &session, Action::Chat, None, Some("about that"));
  body.reply_to = Some(1);
  let ack = r.answer_ack(&p, &body);
  assert_eq!(ack.result, AckResult::Applied);
  let msgs = r.hub.get(&id).unwrap().messages;
  assert_eq!(msgs.iter().map(|m| m.reply_to).collect::<Vec<_>>(), [None, Some(1)]);
  let event = r.hub.wait(&id, 1, std::time::Duration::ZERO, false).unwrap().1.unwrap();
  assert_eq!((event.reply_to, event.reply_quote.as_deref()), (Some(1), Some("You: first")));
  let snap = r.snapshot(&p);
  let proj: serde_json::Value =
    serde_json::from_str(&snap.cards.iter().find(|c| c.id == id).unwrap().projection).unwrap();
  assert!(proj["messages"][0].get("reply_to").is_none());
  assert_eq!(proj["messages"][1]["reply_to"], 1);
}

fn creator_card(title: &str, creator: &str, inbox: Option<Inbox>) -> (CardIn, Option<Inbox>) {
  let card = CardIn {
    title: title.into(),
    source: Source { agent: "claude".into(), session: Some("s1".into()), ..Default::default() },
    options: vec![
      Opt { id: "a".into(), label: "Ship".into(), recommended: true },
      Opt { id: "b".into(), label: "Hold".into(), recommended: false },
    ],
    creator: vec![creator.into()],
    ..Default::default()
  };
  (card, inbox)
}

fn claude_inbox(endpoint: &str) -> Inbox {
  Inbox { kind: "claude".into(), endpoint: endpoint.into(), token: Some(Secret::new("tok")), session: Some("sess-1".into()) }
}

#[test]
fn the_snapshot_reports_reachable_for_a_card_with_a_session_socket_and_not_for_hook_cards() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let (c, i) = creator_card("Reachable", "pid:1", Some(claude_inbox("/tmp/cc-socks/1.sock")));
  let reachable = r.hub.create_with(c, i).unwrap().id;
  let lonely = r.card("No socket");
  let hook = plain_hook_card(&r, "Hook only");
  let snap = r.snapshot(&p);
  let live = |id: &str| snap.cards.iter().find(|c| c.id == id).unwrap().live.clone().unwrap();
  assert_eq!((live(&reachable).listening, live(&reachable).reachable), (Some(false), Some(true)));
  assert_eq!((live(&lonely).listening, live(&lonely).reachable), (Some(false), Some(false)));
  assert_eq!(live(&hook).reachable, None);
}

#[test]
fn a_card_whose_session_is_gone_is_not_reachable() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let (mut c, i) = creator_card("Gone soon", "pid:1", Some(claude_inbox("/tmp/cc-socks/1.sock")));
  c.source.pid = Some(4_000_000);
  let id = r.hub.create_with(c, i).unwrap().id;
  assert_eq!(r.snapshot(&p).cards[0].live.clone().unwrap().reachable, Some(true));
  r.hub.check_liveness(|_| false);
  let card = r.snapshot(&p).cards.into_iter().find(|c| c.id == id).unwrap();
  assert!(card.session_gone);
  assert_eq!(card.live.unwrap().reachable, Some(false));
}

#[test]
fn priority_is_in_the_snapshot_outside_the_digest_and_a_change_is_uploaded() {
  let r = rig();
  r.clock.store(crate::decisions::store::now_ms(), Ordering::SeqCst);
  let p = r.pair("mb1", "Pocket", 10);
  let (c, _) = creator_card("Ship it?", "pid:1", None);
  let id = r.hub.create(c).unwrap().id;
  let first = r.snapshot(&p);
  let before = first.cards.iter().find(|c| c.id == id).unwrap().clone();
  assert_eq!(before.priority, None);
  assert!(!serde_json::to_string(&first).unwrap().contains("priority"));
  r.phones.refresh_snapshots(false);
  let sent = snapshots_sent(&r);
  r.hub.set_priority(&id, "urgent", &["pid:1".to_owned()]).unwrap();
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), sent + 1);
  let after = r.snapshot(&p).cards.into_iter().find(|c| c.id == id).unwrap();
  assert_eq!(after.priority.as_deref(), Some("urgent"));
  assert_eq!(after.digest, before.digest);
  assert_eq!(after.projection, before.projection);
  r.hub.set_priority(&id, "medium", &["pid:1".to_owned()]).unwrap();
  assert_eq!(r.snapshot(&p).cards[0].priority, None);
}

#[test]
fn withdrawn_cards_travel_in_their_own_list_for_a_day_and_are_not_pending() {
  let r = rig();
  r.clock.store(crate::decisions::store::now_ms(), Ordering::SeqCst);
  let p = r.pair("mb1", "Pocket", 10);
  let (a, _) = creator_card("Old question", "pid:1", None);
  let (b, _) = creator_card("Open question", "pid:1", None);
  let withdrawn = r.hub.create(a).unwrap().id;
  let open = r.hub.create(b).unwrap().id;
  r.phones.refresh_snapshots(true);
  r.hub.withdraw(&withdrawn, "duplicate of the open one", &["pid:1".to_owned()]).unwrap();
  let snap = r.snapshot(&p);
  assert_eq!(snap.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), [open.as_str()]);
  assert_eq!(snap.more, 0);
  assert_eq!(snap.withdrawn.len(), 1);
  let w = &snap.withdrawn[0];
  assert_eq!((w.id.as_str(), w.title.as_str(), w.reason.as_str()), (withdrawn.as_str(), "Old question", "duplicate of the open one"));
  assert!(w.at_ms > 0);
  assert_eq!(pendings(&r).last(), Some(&1));
  r.clock.fetch_add(25 * HOUR, Ordering::SeqCst);
  assert!(r.snapshot(&p).withdrawn.is_empty());
}

#[test]
fn the_withdrawn_list_is_newest_first_and_capped_at_twenty() {
  let r = rig();
  r.clock.store(crate::decisions::store::now_ms(), Ordering::SeqCst);
  let p = r.pair("mb1", "Pocket", 10);
  let mut ids = Vec::new();
  for i in 0..22 {
    let (c, _) = creator_card(&format!("Q{i}"), "pid:1", None);
    let id = r.hub.create(c).unwrap().id;
    r.hub.withdraw(&id, "dup", &["pid:1".to_owned()]).unwrap();
    ids.push(id);
    std::thread::sleep(std::time::Duration::from_millis(2));
  }
  let snap = r.snapshot(&p);
  assert_eq!(snap.withdrawn.len(), 20);
  assert_eq!(snap.withdrawn[0].id, ids[21]);
  assert!(snap.withdrawn.windows(2).all(|w| w[0].at_ms >= w[1].at_ms));
  assert!(snap.cards.is_empty());
}

#[test]
fn a_withdrawn_card_changes_the_upload_signature() {
  let r = rig();
  r.clock.store(crate::decisions::store::now_ms(), Ordering::SeqCst);
  r.pair("mb1", "Pocket", 10);
  let (c, _) = creator_card("Q", "pid:1", None);
  let keep = r.hub.create(c).unwrap().id;
  let (c2, _) = creator_card("R", "pid:1", None);
  let gone = r.hub.create(c2).unwrap().id;
  r.phones.refresh_snapshots(false);
  r.hub.withdraw(&gone, "dup", &["pid:1".to_owned()]).unwrap();
  let sent = snapshots_sent(&r);
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), sent + 1);
  r.phones.refresh_snapshots(false);
  assert_eq!(snapshots_sent(&r), sent + 1);
  assert_eq!(r.hub.get(&keep).unwrap().state, "open");
}

#[test]
fn a_phone_answer_to_a_withdrawn_card_gets_the_closed_ack() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let (c, _) = creator_card("Ship it?", "pid:1", None);
  let id = r.hub.create(c).unwrap().id;
  let (digest, session) = r.bind(&p, &id);
  r.hub.withdraw(&id, "dup", &["pid:1".to_owned()]).unwrap();
  let body = r.body(&id, &digest, &session, Action::Answer, Some("a"), None);
  assert_eq!(r.answer_ack(&p, &body).result, AckResult::Closed);
  assert_eq!(r.state(&id), "closed");
  assert_eq!(r.hub.get(&id).unwrap().answer, None);
}

#[test]
fn the_phone_cut_off_keeps_urgent_cards_before_low_ones() {
  let r = rig();
  let p = r.pair("mb1", "Pocket", 10);
  let mut urgent = Vec::new();
  for (i, level) in ["urgent", "high"].iter().enumerate() {
    let (c, _) = creator_card(&format!("Q{i} {level}"), "pid:1", None);
    urgent.push(r.hub.create(CardIn { priority: Some((*level).into()), ..c }).unwrap().id);
  }
  for i in 0..35 {
    let (c, _) = creator_card(&format!("Low {i} {}", "z".repeat(i + 1)), "pid:1", None);
    r.hub.create(CardIn { priority: Some("low".into()), ..c }).unwrap();
  }
  let snap = r.snapshot(&p);
  assert_eq!(snap.cards.len(), 30);
  assert_eq!(snap.more, 7);
  let ids: Vec<&str> = snap.cards.iter().map(|c| c.id.as_str()).collect();
  assert_eq!(&ids[..2], [urgent[0].as_str(), urgent[1].as_str()]);
}
