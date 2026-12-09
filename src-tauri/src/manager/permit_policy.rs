use serde_json::{json, Value};
use tmgr_ipc::api::{method, PermitPolicyChallenge, PermitPolicyInfo, PermitPolicyPresence};

use super::local::ChatCall;
use super::outdated;
use super::presence::NOT_SET_UP;

const VALUES: [&str; 4] = ["none", "safe", "presence", "all"];
pub const RAISE_HINT: &str = "Raising to All needs Touch ID: set up Desktop approvals and approve this Mac's key on the runner, or set desktop_may_answer in permit.toml from a terminal.";
const NO_SYNC: &str = "chat sync is not set up";

pub type Raise<'a> = &'a dyn Fn(&PermitPolicyChallenge) -> Result<PermitPolicyPresence, String>;

fn read(result: Value) -> Result<PermitPolicyInfo, String> {
  serde_json::from_value(result).map_err(|e| format!("the runner answered with an unexpected policy: {e}"))
}

pub fn get(call: &dyn ChatCall) -> Result<PermitPolicyInfo, String> {
  read(call.call(method::PERMIT_POLICY, json!({})).map_err(outdated)?)
}

pub fn set(call: &dyn ChatCall, desktop: &str, raise: Raise<'_>) -> Result<PermitPolicyInfo, String> {
  if !VALUES.contains(&desktop) {
    return Err("invalid policy value".to_owned());
  }
  let mut params = json!({ "desktop": desktop });
  if desktop == "all" && get(call)?.desktop != "all" {
    let challenge: PermitPolicyChallenge = serde_json::from_value(call.call(method::PERMIT_POLICY_CHALLENGE, json!({})).map_err(outdated)?)
      .map_err(|e| format!("the runner answered with an unexpected challenge: {e}"))?;
    let proof = raise(&challenge).map_err(|e| if e == NOT_SET_UP || e == NO_SYNC { RAISE_HINT.to_owned() } else { e })?;
    params["presence"] = serde_json::to_value(proof).map_err(|e| e.to_string())?;
  }
  read(call.call(method::PERMIT_POLICY_SET, params).map_err(outdated)?)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Mutex;

  type Reply = Box<dyn Fn(&str) -> Result<Value, String> + Send + Sync>;

  struct Fake {
    log: Mutex<Vec<(String, Value)>>,
    reply: Reply,
  }

  impl ChatCall for Fake {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
      self.log.lock().unwrap().push((method.into(), params));
      (self.reply)(method)
    }
  }

  fn fake(reply: Result<Value, String>) -> Fake {
    Fake { log: Mutex::new(Vec::new()), reply: Box::new(move |_| reply.clone()) }
  }

  fn runner(current: &'static str) -> Fake {
    Fake {
      log: Mutex::new(Vec::new()),
      reply: Box::new(move |m| match m {
        "permit.policy" => Ok(json!({ "desktop": current })),
        "permit.policy_challenge" => Ok(json!({ "user_id": "7", "runner_id": "mx_0a", "runner_fp": "f".repeat(64), "nonce": "n".repeat(32) })),
        _ => Ok(json!({ "desktop": "all" })),
      }),
    }
  }

  fn info() -> Value {
    json!({ "desktop": "presence", "warning": "careful" })
  }

  fn no_raise(_: &PermitPolicyChallenge) -> Result<PermitPolicyPresence, String> {
    panic!("no Touch ID expected")
  }

  fn methods(f: &Fake) -> Vec<String> {
    f.log.lock().unwrap().iter().map(|(m, _)| m.clone()).collect()
  }

  #[test]
  fn get_reads_the_policy_through_the_read_method() {
    let f = fake(Ok(info()));
    let out = get(&f).unwrap();
    assert_eq!(out.desktop, "presence");
    assert_eq!(out.warning.as_deref(), Some("careful"));
    assert_eq!(f.log.lock().unwrap()[0].0, "permit.policy");
  }

  #[test]
  fn lowering_or_keeping_all_sends_the_value_without_touch_id() {
    for v in ["none", "safe", "presence"] {
      let f = fake(Ok(info()));
      set(&f, v, &no_raise).unwrap();
      let log = f.log.lock().unwrap();
      assert_eq!(log.len(), 1);
      assert_eq!(log[0], ("permit.policy_set".to_owned(), json!({ "desktop": v })));
    }
    let f = runner("all");
    set(&f, "all", &no_raise).unwrap();
    assert_eq!(methods(&f), ["permit.policy", "permit.policy_set"]);
    assert_eq!(f.log.lock().unwrap()[1].1, json!({ "desktop": "all" }));
  }

  #[test]
  fn raising_to_all_signs_the_runner_challenge_with_touch_id() {
    let f = runner("presence");
    let seen = Mutex::new(None);
    let raise = |c: &PermitPolicyChallenge| {
      *seen.lock().unwrap() = Some(c.clone());
      Ok(PermitPolicyPresence { device_fp: "d".repeat(64), nonce: c.nonce.clone(), sig: "c2ln".into() })
    };
    set(&f, "all", &raise).unwrap();
    assert_eq!(methods(&f), ["permit.policy", "permit.policy_challenge", "permit.policy_set"]);
    let c = seen.lock().unwrap().clone().unwrap();
    assert_eq!((c.user_id.as_str(), c.runner_id.as_str()), ("7", "mx_0a"));
    assert_eq!(
      f.log.lock().unwrap()[2].1,
      json!({ "desktop": "all", "presence": { "device_fp": "d".repeat(64), "nonce": "n".repeat(32), "sig": "c2ln" } })
    );
  }

  #[test]
  fn without_touch_id_the_raise_stops_with_the_hint_and_never_sets() {
    for missing in [NOT_SET_UP, NO_SYNC] {
      let f = runner("safe");
      let e = set(&f, "all", &|_| Err(missing.to_owned())).unwrap_err();
      assert_eq!(e, RAISE_HINT);
      assert_eq!(methods(&f), ["permit.policy", "permit.policy_challenge"]);
    }
    let f = runner("safe");
    assert_eq!(set(&f, "all", &|_| Err("Canceled by user".into())).unwrap_err(), "Canceled by user");
    assert!(!methods(&f).contains(&"permit.policy_set".to_owned()));
  }

  #[test]
  fn a_bad_value_never_reaches_the_runner() {
    let f = fake(Ok(info()));
    for v in ["", "ALL", "everything", "all "] {
      assert_eq!(set(&f, v, &no_raise).unwrap_err(), "invalid policy value");
    }
    assert!(f.log.lock().unwrap().is_empty());
  }

  #[test]
  fn an_old_runner_is_reported_as_outdated_and_refusals_pass_through() {
    assert_eq!(get(&fake(Err("unknown method: permit.policy".into()))).unwrap_err(), "runner_outdated");
    assert_eq!(set(&fake(Err("unknown method: permit.policy_set".into())), "none", &no_raise).unwrap_err(), "runner_outdated");
    assert_eq!(set(&fake(Err("unknown method: permit.policy".into())), "all", &no_raise).unwrap_err(), "runner_outdated");
    let e = set(&fake(Err("forbidden: inside a session".into())), "none", &no_raise).unwrap_err();
    assert_eq!(e, "forbidden: inside a session");
  }
}
