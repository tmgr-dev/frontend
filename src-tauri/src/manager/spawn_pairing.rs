use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Runtime};
use tmgr_chat_relay::fields::{check_device_id, check_fp};
use tmgr_ipc::mgr_rpc::valid_machine_id;

use super::{blocking, is_manager_label, outdated, runner_of};

const CLI_TIMEOUT: Duration = Duration::from_secs(20);
const LABEL_MAX: usize = 64;
const MACHINES_MAX: usize = 256;
const ERROR_MAX: usize = 400;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpawnTarget {
  pub id: String,
  pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpawnTargets {
  pub machine: String,
  pub relay_ready: bool,
  pub machines: Vec<SpawnTarget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineLine {
  pub id: String,
  pub device_id: String,
  pub fp: String,
}

fn valid_label(label: &str) -> bool {
  let n = label.chars().count();
  (1..=LABEL_MAX).contains(&n) && !label.chars().any(char::is_control)
}

fn check_line(line: MachineLine) -> Result<MachineLine, String> {
  if !valid_machine_id(&line.id) || check_device_id(&line.device_id).is_err() || check_fp(&line.fp).is_err() {
    return Err("that is not a valid machine line".to_owned());
  }
  Ok(line)
}

pub(crate) fn parse_machine_line(line: &str) -> Result<MachineLine, String> {
  let parsed: MachineLine = serde_json::from_str(line.trim()).map_err(|_| "paste the JSON line printed by `tmgr runner manager machine show`".to_owned())?;
  check_line(parsed)
}

pub(crate) fn parse_show_output(stdout: &str) -> Result<MachineLine, String> {
  let bad = || "could not read this computer's pairing line".to_owned();
  let env: Value = serde_json::from_str(stdout.trim()).map_err(|_| bad())?;
  let data = env.get("data").ok_or_else(bad)?;
  let field = |k: &str| data.get(k).and_then(Value::as_str).map(str::to_owned).ok_or_else(bad);
  check_line(MachineLine { id: field("id")?, device_id: field("device_id")?, fp: field("fp")? }).map_err(|_| bad())
}

pub(crate) fn parse_spawn_targets(reply: &Value) -> Result<SpawnTargets, String> {
  let bad = || "unexpected runner reply".to_owned();
  let machine = reply.get("machine").and_then(Value::as_str).filter(|m| valid_machine_id(m)).ok_or_else(bad)?;
  let relay_ready = reply.get("relay_ready").and_then(Value::as_bool).ok_or_else(bad)?;
  let rows = reply.get("machines").and_then(Value::as_array).filter(|a| a.len() <= MACHINES_MAX).ok_or_else(bad)?;
  let machines = rows
    .iter()
    .map(|row| {
      let id = row.get("id").and_then(Value::as_str).filter(|i| valid_machine_id(i)).ok_or_else(bad)?;
      let label = row.get("label").and_then(Value::as_str).filter(|l| valid_label(l)).ok_or_else(bad)?;
      Ok(SpawnTarget { id: id.to_owned(), label: label.to_owned() })
    })
    .collect::<Result<Vec<_>, String>>()?;
  Ok(SpawnTargets { machine: machine.to_owned(), relay_ready, machines })
}

pub(crate) fn show_args() -> Vec<String> {
  ["--json", "runner", "manager", "machine", "show"].iter().map(|s| (*s).to_owned()).collect()
}

pub(crate) fn add_args(line: &MachineLine, label: &str) -> Result<Vec<String>, String> {
  if !valid_label(label) {
    return Err(format!("the label must be 1 to {LABEL_MAX} characters without control characters"));
  }
  let line = serde_json::to_string(line).map_err(|e| e.to_string())?;
  Ok(["runner", "manager", "machine", "add"].iter().map(|s| (*s).to_owned()).chain([line, format!("--label={label}")]).collect())
}

pub(crate) fn clean_cli_error(raw: &str) -> String {
  let line = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("the tmgr command failed");
  let line = line.strip_prefix("error:").map_or(line, str::trim);
  let cleaned: String = line.chars().filter(|c| !c.is_control()).take(ERROR_MAX).collect();
  if cleaned.is_empty() {
    "the tmgr command failed".to_owned()
  } else {
    cleaned
  }
}

fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
  std::thread::spawn(move || {
    let mut s = String::new();
    let _ = (&mut pipe).take(64 * 1024).read_to_string(&mut s);
    s
  })
}

#[cfg(unix)]
fn runner_dir() -> Option<PathBuf> {
  tmgr_ipc::dirs::runner_dir().ok()
}

#[cfg(not(unix))]
fn runner_dir() -> Option<PathBuf> {
  None
}

pub(crate) fn cli_env(var: impl Fn(&str) -> Option<OsString>, runner_dir: Option<PathBuf>) -> Vec<(String, OsString)> {
  let mut env: Vec<(String, OsString)> = ["HOME", "PATH"].iter().filter_map(|k| var(k).map(|v| ((*k).to_owned(), v))).collect();
  if let Some(dir) = runner_dir {
    env.push(("TMGR_RUNNER_DIR".to_owned(), dir.into_os_string()));
  }
  env
}

fn run_cli(args: Vec<String>) -> Result<String, String> {
  let cli = crate::agent_connect::resolve_tmgr_cli().ok_or_else(|| "the tmgr command was not found".to_owned())?;
  let mut cmd = Command::new(cli);
  cmd.args(args).env_clear().stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
  cmd.envs(cli_env(|k| std::env::var_os(k), runner_dir()));
  let mut child = cmd.spawn().map_err(|e| format!("could not start the tmgr command: {e}"))?;
  let out = drain(child.stdout.take().ok_or_else(|| "no output from the tmgr command".to_owned())?);
  let err = drain(child.stderr.take().ok_or_else(|| "no output from the tmgr command".to_owned())?);
  let deadline = Instant::now() + CLI_TIMEOUT;
  let status = loop {
    if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
      break status;
    }
    if Instant::now() >= deadline {
      let _ = child.kill();
      let _ = child.wait();
      return Err("the tmgr command timed out".to_owned());
    }
    std::thread::sleep(Duration::from_millis(50));
  };
  let stdout = out.join().unwrap_or_default();
  let stderr = err.join().unwrap_or_default();
  if status.success() {
    Ok(stdout)
  } else {
    Err(clean_cli_error(if stderr.trim().is_empty() { &stdout } else { &stderr }))
  }
}

fn manager_only<R: Runtime>(window: &tauri::Webview<R>) -> Result<(), String> {
  if is_manager_label(window.label()) {
    Ok(())
  } else {
    Err("not allowed from this window".to_owned())
  }
}

#[tauri::command]
pub async fn manager_spawn_targets<R: Runtime>(window: tauri::Webview<R>, app: AppHandle<R>) -> Result<Option<SpawnTargets>, String> {
  manager_only(&window)?;
  let runner = runner_of(&app)?;
  blocking(move || match runner.chat_call(tmgr_ipc::chat::method::SPAWN_TARGETS, serde_json::json!({})).map_err(outdated) {
    Err(e) if e == "runner_outdated" => Ok(None),
    Err(e) => Err(e),
    Ok(reply) => parse_spawn_targets(&reply).map(Some),
  })
  .await
}

#[tauri::command]
pub async fn manager_machine_show<R: Runtime>(window: tauri::Webview<R>) -> Result<MachineLine, String> {
  manager_only(&window)?;
  blocking(|| parse_show_output(&run_cli(show_args())?)).await
}

#[tauri::command]
pub async fn manager_machine_add<R: Runtime>(window: tauri::Webview<R>, line: String, label: String) -> Result<(), String> {
  manager_only(&window)?;
  blocking(move || {
    let args = add_args(&parse_machine_line(&line)?, label.trim())?;
    run_cli(args).map(|_| ())
  })
  .await
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  const ID: &str = "mx_0123456789abcdef";
  const DEV: &str = "0a1b2c3d-0000-4000-8000-0123456789ab";

  fn fp() -> String {
    "a".repeat(64)
  }

  #[test]
  fn spawn_targets_reply_is_validated() {
    let ok = json!({"machine": ID, "relay_ready": true, "machines": [{"id": "mx_fedcba9876543210", "label": "Mac mini"}]});
    let t = parse_spawn_targets(&ok).unwrap();
    assert_eq!(t.machine, ID);
    assert!(t.relay_ready);
    assert_eq!(t.machines, vec![SpawnTarget { id: "mx_fedcba9876543210".into(), label: "Mac mini".into() }]);
    for bad in [
      json!({"machine": "x", "relay_ready": true, "machines": []}),
      json!({"machine": ID, "machines": []}),
      json!({"machine": ID, "relay_ready": true}),
      json!({"machine": ID, "relay_ready": true, "machines": [{"id": "nope", "label": "a"}]}),
      json!({"machine": ID, "relay_ready": true, "machines": [{"id": ID, "label": ""}]}),
      json!({"machine": ID, "relay_ready": true, "machines": [{"id": ID, "label": "a\nb"}]}),
      json!({"machine": ID, "relay_ready": true, "machines": [{"id": ID, "label": "x".repeat(65)}]}),
    ] {
      assert!(parse_spawn_targets(&bad).is_err(), "{bad}");
    }
  }

  #[test]
  fn machine_line_needs_exactly_three_valid_fields() {
    let line = json!({"id": ID, "device_id": DEV, "fp": fp()}).to_string();
    assert_eq!(parse_machine_line(&format!("  {line}\n")).unwrap().id, ID);
    for bad in [
      "not json".to_owned(),
      json!({"id": ID, "device_id": DEV}).to_string(),
      json!({"id": ID, "device_id": DEV, "fp": fp(), "extra": 1}).to_string(),
      json!({"id": "x", "device_id": DEV, "fp": fp()}).to_string(),
      json!({"id": ID, "device_id": "x", "fp": fp()}).to_string(),
      json!({"id": ID, "device_id": DEV, "fp": "A".repeat(64)}).to_string(),
    ] {
      assert!(parse_machine_line(&bad).is_err(), "{bad}");
    }
  }

  #[test]
  fn show_output_is_read_from_the_json_envelope() {
    let env = json!({"schema": "tmgr.v1", "ok": true, "data": {"id": ID, "device_id": DEV, "fp": fp(), "hint": "h"}, "warnings": []}).to_string();
    let line = parse_show_output(&env).unwrap();
    assert_eq!((line.id.as_str(), line.device_id.as_str()), (ID, DEV));
    assert!(parse_show_output("{}").is_err());
    assert!(parse_show_output("garbage").is_err());
  }

  #[test]
  fn add_args_are_an_argv_without_a_shell() {
    let line = MachineLine { id: ID.into(), device_id: DEV.into(), fp: fp() };
    let args = add_args(&line, "it's; rm -rf").unwrap();
    assert_eq!(&args[..4], ["runner", "manager", "machine", "add"]);
    assert_eq!(args[5], "--label=it's; rm -rf");
    assert_eq!(add_args(&line, "--help").unwrap()[5], "--label=--help");
    assert!(add_args(&line, "").is_err());
    assert!(add_args(&line, "a\tb").is_err());
    assert!(add_args(&line, &"x".repeat(65)).is_err());
    assert_eq!(show_args().last().map(String::as_str), Some("show"));
  }

  #[test]
  fn the_cli_gets_the_desktop_runner_dir_and_nothing_else_from_the_environment() {
    let var = |k: &str| match k {
      "HOME" => Some(OsString::from("/h")),
      "PATH" => Some(OsString::from("/bin")),
      _ => Some(OsString::from("leak")),
    };
    let env = cli_env(var, Some(PathBuf::from("/r/run")));
    assert_eq!(
      env,
      vec![("HOME".to_owned(), "/h".into()), ("PATH".to_owned(), "/bin".into()), ("TMGR_RUNNER_DIR".to_owned(), "/r/run".into())]
    );
    assert_eq!(cli_env(|_| None, None), vec![]);
  }

  #[test]
  fn cli_errors_are_sanitized() {
    assert_eq!(clean_cli_error("error: machine mx_1 is already paired\nmore"), "machine mx_1 is already paired");
    assert_eq!(clean_cli_error("\n\n"), "the tmgr command failed");
    assert_eq!(clean_cli_error(&"é\u{7}".repeat(1000)).chars().count(), ERROR_MAX);
  }
}
