use serde_json::{json, Value};
use tmgr_ipc::api::{method, PermitPolicyInfo};

use super::local::ChatCall;
use super::outdated;

const VALUES: [&str; 4] = ["none", "safe", "presence", "all"];

fn read(result: Value) -> Result<PermitPolicyInfo, String> {
  serde_json::from_value(result).map_err(|e| format!("the runner answered with an unexpected policy: {e}"))
}

pub fn get(call: &dyn ChatCall) -> Result<PermitPolicyInfo, String> {
  read(call.call(method::PERMIT_POLICY, json!({})).map_err(outdated)?)
}

pub fn set(call: &dyn ChatCall, desktop: &str, confirm: &dyn Fn() -> Result<(), String>) -> Result<PermitPolicyInfo, String> {
  if !VALUES.contains(&desktop) {
    return Err("invalid policy value".to_owned());
  }
  if desktop == "all" {
    confirm().map_err(|e| format!("Touch ID was not confirmed, so Desktop may answer was not changed to All ({e})"))?;
  }
  read(call.call(method::PERMIT_POLICY_SET, json!({ "desktop": desktop })).map_err(outdated)?)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Mutex;

  struct Fake {
    log: Mutex<Vec<(String, Value)>>,
    reply: Result<Value, String>,
  }

  impl ChatCall for Fake {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
      self.log.lock().unwrap().push((method.into(), params));
      self.reply.clone()
    }
  }

  fn fake(reply: Result<Value, String>) -> Fake {
    Fake { log: Mutex::new(Vec::new()), reply }
  }

  fn yes() -> Result<(), String> {
    Ok(())
  }

  fn info() -> Value {
    json!({ "desktop": "presence", "warning": "careful" })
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
  fn set_sends_the_value_to_the_set_method() {
    for v in VALUES {
      let f = fake(Ok(info()));
      set(&f, v, &yes).unwrap();
      let log = f.log.lock().unwrap();
      assert_eq!(log[0].0, "permit.policy_set");
      assert_eq!(log[0].1, json!({ "desktop": v }));
    }
  }

  #[test]
  fn a_bad_value_never_reaches_the_runner() {
    let f = fake(Ok(info()));
    for v in ["", "ALL", "everything", "all "] {
      assert_eq!(set(&f, v, &yes).unwrap_err(), "invalid policy value");
    }
    assert!(f.log.lock().unwrap().is_empty());
  }

  #[test]
  fn an_old_runner_is_reported_as_outdated_and_refusals_pass_through() {
    assert_eq!(get(&fake(Err("unknown method: permit.policy".into()))).unwrap_err(), "runner_outdated");
    assert_eq!(set(&fake(Err("unknown method: permit.policy_set".into())), "all", &yes).unwrap_err(), "runner_outdated");
    let e = set(&fake(Err("forbidden: inside a session".into())), "none", &yes).unwrap_err();
    assert_eq!(e, "forbidden: inside a session");
  }

  #[test]
  fn raising_to_all_needs_a_confirmed_touch_id_and_a_refusal_never_reaches_the_runner() {
    let f = fake(Ok(info()));
    for why in ["Canceled by user", "Touch ID is not available"] {
      let e = set(&f, "all", &|| Err(why.to_owned())).unwrap_err();
      assert!(e.starts_with("Touch ID was not confirmed") && e.contains(why), "{e}");
    }
    assert!(f.log.lock().unwrap().is_empty());
    let asked = Mutex::new(0);
    set(&f, "all", &|| {
      *asked.lock().unwrap() += 1;
      Ok(())
    })
    .unwrap();
    assert_eq!(*asked.lock().unwrap(), 1);
    assert_eq!(f.log.lock().unwrap()[0].1, json!({ "desktop": "all" }));
  }

  #[test]
  fn lowering_or_any_value_below_all_never_asks_for_touch_id() {
    for v in ["none", "safe", "presence"] {
      let f = fake(Ok(info()));
      set(&f, v, &|| panic!("Touch ID asked for {v}")).unwrap();
      assert_eq!(f.log.lock().unwrap()[0].1, json!({ "desktop": v }));
    }
  }
}
