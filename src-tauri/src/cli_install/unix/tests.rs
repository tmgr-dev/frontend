use super::*;
use std::collections::HashMap;
use std::os::unix::fs::symlink;

#[derive(Default)]
struct Fake {
  versions: HashMap<PathBuf, String>,
  calls: Vec<Vec<String>>,
  cli_calls: Vec<Vec<String>>,
  sessions: Option<u64>,
  stopped: bool,
  login: Option<String>,
  quarantine: Vec<PathBuf>,
  quarantine_fails: bool,
  bootstrap_fail_times: usize,
  restart_json: String,
  broken_target: Option<PathBuf>,
  broken_temp: bool,
}

impl Sys for Fake {
  fn run(&mut self, argv: &[String]) -> io::Result<RunOut> {
    self.calls.push(argv.to_vec());
    let boot = argv.iter().any(|a| a == "bootstrap");
    let ok = if boot && self.bootstrap_fail_times > 0 {
      self.bootstrap_fail_times -= 1;
      false
    } else {
      true
    };
    Ok(RunOut { ok, stderr: if ok { String::new() } else { "EIO".into() } })
  }
}

impl Host for Fake {
  fn probe_version(&mut self, exe: &Path) -> Option<String> {
    if self.broken_target.as_deref() == Some(exe) {
      return None;
    }
    if self.broken_temp && exe.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".tmgr.tmp")) {
      return None;
    }
    if fs::read(exe).ok().as_deref() == Some(b"bundled-binary".as_slice()) {
      return Some("1.0.230".into());
    }
    self.versions.get(exe).cloned()
  }
  fn cli(&mut self, _exe: &Path, args: &[&str]) -> io::Result<CliOut> {
    self.cli_calls.push(args.iter().map(|s| s.to_string()).collect());
    match args {
      ["runner", "status", "--json"] => match self.sessions {
        Some(n) if !self.stopped => Ok(CliOut { ok: true, stdout: format!(r#"{{"schema":"tmgr.v1","ok":true,"data":{{"sessions":{n}}}}}"#) }),
        _ => Ok(CliOut { ok: false, stdout: r#"{"schema":"tmgr.v1","ok":false}"#.into() }),
      },
      ["runner", "stop"] => {
        self.stopped = true;
        Ok(CliOut { ok: true, stdout: String::new() })
      }
      ["runner", "restart", ..] => Ok(CliOut { ok: true, stdout: self.restart_json.clone() }),
      _ => Err(io::Error::other("unexpected")),
    }
  }
  fn login_path(&mut self) -> Option<String> {
    self.login.clone()
  }
  fn strip_quarantine(&mut self, path: &Path) -> io::Result<()> {
    self.quarantine.push(path.to_path_buf());
    if self.quarantine_fails {
      Err(io::Error::other("nope"))
    } else {
      Ok(())
    }
  }
  fn sleep(&mut self, _d: Duration) {}
}

struct Env {
  dir: tempfile::TempDir,
  ctx: Ctx,
  host: Fake,
}

fn env(platform: Platform) -> Env {
  let dir = tempfile::tempdir().unwrap();
  let home = dir.path().join("home");
  fs::create_dir_all(&home).unwrap();
  let bundled = dir.path().join("app/tmgr-cli");
  fs::create_dir_all(bundled.parent().unwrap()).unwrap();
  fs::write(&bundled, b"bundled-binary").unwrap();
  let target = home.join(".local/bin/tmgr");
  let ctx = Ctx {
    bundled: Some(bundled.clone()),
    target: target.clone(),
    state_file: dir.path().join("data/cli-install.json"),
    svc: ServicePaths::new(platform, &home, None, 501),
    runner_log: Some(dir.path().join("run/runner.log")),
    path_env: Some(std::env::join_paths([home.join(".local/bin"), PathBuf::from("/usr/bin")]).unwrap()),
    snap: false,
  };
  let mut host = Fake { restart_json: r#"{"ok":true,"data":{"warnings":[]}}"#.into(), ..Default::default() };
  host.versions.insert(bundled, "1.0.230".into());
  Env { dir, ctx, host }
}

fn put_target(e: &mut Env, bytes: &[u8], version: Option<&str>) {
  fs::create_dir_all(e.ctx.target.parent().unwrap()).unwrap();
  fs::write(&e.ctx.target, bytes).unwrap();
  if let Some(v) = version {
    e.host.versions.insert(e.ctx.target.clone(), v.into());
  }
}

fn sha(bytes: &[u8]) -> String {
  Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn record(e: &Env, bytes: &[u8]) {
  write_state(&e.ctx.state_file, &State { installed_sha: Some(sha(bytes)), auto_run_sha: None }).unwrap();
}

fn plist_with(exe: &str, path: &str) -> String {
  service::plist(exe, path, "/log/runner.log").unwrap()
}

fn put_service(e: &Env, content: &str) {
  fs::create_dir_all(e.ctx.svc.file.parent().unwrap()).unwrap();
  fs::write(&e.ctx.svc.file, content).unwrap();
}

#[test]
fn version_json_requires_schema_and_ok() {
  assert_eq!(parse_version_json(r#"{"schema":"tmgr.v1","ok":true,"data":{"version":"1.2.3"}}"#).as_deref(), Some("1.2.3"));
  assert_eq!(parse_version_json(r#"{"schema":"other","ok":true,"data":{"version":"1.2.3"}}"#), None);
  assert_eq!(parse_version_json(r#"{"schema":"tmgr.v1","ok":false,"data":{"version":"1.2.3"}}"#), None);
  assert_eq!(parse_version_json("not json"), None);
}

#[test]
fn decision_table_rows() {
  let b = "bb";
  assert_eq!(decide(Kind::Missing, None, b, None, Some("1.0.5"), None), Decision::Install);
  assert_eq!(decide(Kind::File, Some(b), b, Some("1.0.5"), Some("1.0.5"), None), Decision::Unchanged);
  assert_eq!(decide(Kind::Symlink, Some("x"), b, Some("1.0.9"), Some("1.0.5"), None), Decision::Foreign);
  assert_eq!(decide(Kind::File, Some("x"), b, None, Some("1.0.5"), None), Decision::Foreign);
  assert_eq!(decide(Kind::File, None, b, Some("1.0.1"), Some("1.0.5"), None), Decision::Foreign);
  assert_eq!(decide(Kind::File, Some("x"), b, Some("1.0.9"), Some("1.0.5"), Some("x")), Decision::Keep { newer: true });
  assert_eq!(decide(Kind::File, Some("x"), b, Some("1.0.5"), Some("1.0.5"), Some("x")), Decision::Keep { newer: false });
  assert_eq!(decide(Kind::File, Some("x"), b, Some("1.0.1"), Some("1.0.5"), Some("x")), Decision::Silent);
  assert_eq!(decide(Kind::File, Some("x"), b, Some("1.0.1"), Some("1.0.5"), Some("y")), Decision::Ask);
  assert_eq!(decide(Kind::File, Some("x"), b, Some("1.0.1"), Some("1.0.5"), None), Decision::Ask);
  assert_eq!(decide(Kind::File, Some("x"), b, Some("weird"), Some("1.0.5"), Some("x")), Decision::Silent);
}

#[test]
fn missing_target_installs_atomically_and_records_sha() {
  let mut e = env(Platform::Launchd);
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::Installed, "{}", r.message);
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"bundled-binary");
  let mode = fs::metadata(&e.ctx.target).unwrap().permissions().mode() & 0o777;
  assert_eq!(mode, 0o755);
  let dir_mode = fs::metadata(e.ctx.target.parent().unwrap()).unwrap().permissions().mode() & 0o777;
  assert_eq!(dir_mode, 0o755);
  assert_eq!(read_state(&e.ctx.state_file).installed_sha, Some(sha(b"bundled-binary")));
  assert_eq!(e.host.quarantine.len(), 1);
  let leftovers: Vec<_> = fs::read_dir(e.ctx.target.parent().unwrap()).unwrap().map(|x| x.unwrap().file_name()).collect();
  assert_eq!(leftovers, vec![std::ffi::OsString::from("tmgr")]);
  assert!(r.path_hint.is_none());
}

#[test]
fn quarantine_failure_does_not_block_install() {
  let mut e = env(Platform::Launchd);
  e.host.quarantine_fails = true;
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::Installed, "{}", r.message);
}

#[test]
fn same_sha_is_unchanged() {
  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"bundled-binary", Some("1.0.230"));
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::Unchanged);
  assert_eq!(status(&e.ctx, &mut e.host).state, InstallState::UpToDate);
}

#[test]
fn newer_installed_is_left_alone() {
  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"newer", Some("1.0.300"));
  let st = status(&e.ctx, &mut e.host);
  assert_eq!(st.state, InstallState::NewerInstalled);
  assert_eq!(st.installed_version.as_deref(), Some("1.0.300"));
  let r = run_install(&e.ctx, &mut e.host, true, false);
  assert_eq!(r.outcome, Outcome::Unchanged);
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"newer");
}

#[test]
fn older_recorded_copy_is_replaced_silently() {
  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"old", Some("1.0.100"));
  record(&e, b"old");
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::Updated, "{}", r.message);
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"bundled-binary");
}

#[test]
fn older_unrecorded_copy_asks_then_replaces_on_confirm() {
  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"old", Some("1.0.100"));
  assert_eq!(status(&e.ctx, &mut e.host).state, InstallState::UpdateAvailable);
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::NeedsConfirm);
  assert_eq!(r.needs, vec![Need::ReplaceBinary]);
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"old");
  let r = run_install(&e.ctx, &mut e.host, true, false);
  assert_eq!(r.outcome, Outcome::Updated, "{}", r.message);
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"bundled-binary");
}

#[test]
fn self_updated_copy_after_recorded_sha_goes_stale_asks() {
  let mut e = env(Platform::Launchd);
  record(&e, b"what-we-wrote");
  put_target(&mut e, b"self-updated-but-older", Some("1.0.200"));
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::NeedsConfirm);
}

#[test]
fn symlink_and_non_tmgr_are_foreign_and_symlink_is_replaced_not_followed() {
  let mut e = env(Platform::Launchd);
  let real = e.dir.path().join("elsewhere/tmgr");
  fs::create_dir_all(real.parent().unwrap()).unwrap();
  fs::write(&real, b"dev-build").unwrap();
  fs::create_dir_all(e.ctx.target.parent().unwrap()).unwrap();
  symlink(&real, &e.ctx.target).unwrap();
  e.host.versions.insert(e.ctx.target.clone(), "9.9.9".into());
  assert_eq!(status(&e.ctx, &mut e.host).state, InstallState::Foreign);
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!((r.outcome, r.needs.clone()), (Outcome::NeedsConfirm, vec![Need::ReplaceBinary]));
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, true, false);
  assert_eq!(r.outcome, Outcome::Updated, "{}", r.message);
  assert_eq!(fs::read(&real).unwrap(), b"dev-build");
  assert!(!fs::symlink_metadata(&e.ctx.target).unwrap().file_type().is_symlink());

  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"#!/bin/sh\necho hi", None);
  assert_eq!(status(&e.ctx, &mut e.host).state, InstallState::Foreign);
  assert_eq!(run_install(&e.ctx, &mut e.host, false, false).outcome, Outcome::NeedsConfirm);
}

#[test]
fn atomic_replace_leaves_old_file_intact_on_failure() {
  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"old", Some("1.0.100"));
  let bin_dir = e.ctx.target.parent().unwrap().to_path_buf();
  fs::set_permissions(&bin_dir, fs::Permissions::from_mode(0o555)).unwrap();
  let res = install_binary(&e.ctx, &mut e.host);
  fs::set_permissions(&bin_dir, fs::Permissions::from_mode(0o755)).unwrap();
  assert!(res.is_err());
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"old");
  assert_eq!(fs::read_dir(&bin_dir).unwrap().count(), 1);
  assert!(read_state(&e.ctx.state_file).installed_sha.is_none());
}

#[test]
fn failed_rename_removes_temp_file() {
  let mut e = env(Platform::Launchd);
  fs::create_dir_all(e.ctx.target.join("child")).unwrap();
  let bin_dir = e.ctx.target.parent().unwrap().to_path_buf();
  assert!(install_binary(&e.ctx, &mut e.host).is_err());
  let names: Vec<_> = fs::read_dir(&bin_dir).unwrap().map(|x| x.unwrap().file_name()).collect();
  assert_eq!(names, vec![std::ffi::OsString::from("tmgr")]);
}

#[test]
fn snap_is_unsupported_and_dev_build_is_not_bundled() {
  let mut e = env(Platform::Launchd);
  e.ctx.snap = true;
  let st = status(&e.ctx, &mut e.host);
  assert_eq!((st.state, st.supported), (InstallState::Unsupported, false));
  assert_eq!(run_install(&e.ctx, &mut e.host, true, true).outcome, Outcome::Failed);
  assert!(!e.ctx.target.exists());

  let mut e = env(Platform::Launchd);
  e.ctx.bundled = None;
  let st = status(&e.ctx, &mut e.host);
  assert_eq!(st.state, InstallState::NotBundled);
  assert_eq!(run_install(&e.ctx, &mut e.host, true, true).outcome, Outcome::Failed);
}

#[test]
fn status_reports_path_shadowing_and_hint() {
  let mut e = env(Platform::Launchd);
  let other = e.dir.path().join("other-bin");
  fs::create_dir_all(&other).unwrap();
  fs::write(other.join("tmgr"), b"x").unwrap();
  fs::set_permissions(other.join("tmgr"), fs::Permissions::from_mode(0o755)).unwrap();
  e.ctx.path_env = Some(std::env::join_paths([other.clone(), e.ctx.target.parent().unwrap().to_path_buf()]).unwrap());
  let st = status(&e.ctx, &mut e.host);
  assert!(st.on_path);
  assert_eq!(st.shadowed_by, Some(other.join("tmgr").display().to_string()));

  e.ctx.path_env = Some("/usr/bin".into());
  let st = status(&e.ctx, &mut e.host);
  assert!(!st.on_path);
  assert!(st.path_hint.is_some());
}

#[test]
fn service_none_is_not_created_without_consent() {
  let mut e = env(Platform::Launchd);
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::Installed);
  assert!(!e.ctx.svc.file.exists());
  assert!(e.host.calls.is_empty());
}

#[test]
fn registering_a_new_service_uses_login_path_not_process_path() {
  let mut e = env(Platform::Launchd);
  e.host.login = Some("/login/bin:/usr/bin".into());
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, false, true);
  assert_eq!(r.outcome, Outcome::Installed, "{:?}", r.warnings);
  let content = fs::read_to_string(&e.ctx.svc.file).unwrap();
  assert_eq!(service::plist_exe(&content).as_deref(), Some(e.ctx.target.to_str().unwrap()));
  assert_eq!(service::plist_path(&content).as_deref(), Some("/login/bin:/usr/bin"));
  assert!(e.host.calls.iter().any(|c| c.iter().any(|a| a == "bootstrap")));
}

#[test]
fn registering_systemd_service_also_starts_it() {
  let mut e = env(Platform::Systemd);
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, false, true);
  assert_eq!(r.outcome, Outcome::Installed, "{:?}", r.warnings);
  let last = e.host.calls.last().unwrap();
  assert_eq!(last.iter().map(String::as_str).collect::<Vec<_>>(), vec![service::SYSTEMCTL, "--user", "start", service::UNIT]);
}

#[test]
fn foreign_service_file_is_left_untouched() {
  let mut e = env(Platform::Launchd);
  let theirs = "<plist>someone else's job</plist>";
  put_service(&e, theirs);
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, true, true);
  assert_eq!(r.outcome, Outcome::Installed);
  assert_eq!(fs::read_to_string(&e.ctx.svc.file).unwrap(), theirs);
  assert!(e.host.calls.is_empty());
  assert!(r.warnings.iter().any(|w| w.contains("not managed")));
  assert_eq!(status(&e.ctx, &mut e.host).service, ServiceState::Foreign);
}

#[test]
fn service_pointing_at_target_restarts_if_running_after_binary_change_only() {
  let mut e = env(Platform::Launchd);
  put_service(&e, &plist_with(e.ctx.target.to_str().unwrap(), "/a:/b"));
  e.host.restart_json = r#"{"ok":true,"data":{"warnings":["sessions kept"]}}"#.into();
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::Installed);
  assert_eq!(r.warnings, vec!["sessions kept".to_string()]);
  let restarts: Vec<_> = e.host.cli_calls.iter().filter(|c| c[1] == "restart").collect();
  assert_eq!(restarts.len(), 1);
  assert!(!restarts[0].iter().any(|a| a == "--force"));
  assert_eq!(status(&e.ctx, &mut e.host).service, ServiceState::Ok);

  e.host.cli_calls.clear();
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::Unchanged);
  assert!(e.host.cli_calls.is_empty());
}

#[test]
fn restart_failure_is_a_warning() {
  let mut e = env(Platform::Launchd);
  put_service(&e, &plist_with(e.ctx.target.to_str().unwrap(), "/a"));
  e.host.restart_json = r#"{"ok":false,"error":{"message":"busy"}}"#.into();
  e.host.versions.insert(e.ctx.target.clone(), "1.0.230".into());
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!(r.outcome, Outcome::Installed);
  assert!(r.warnings.iter().any(|w| w.contains("busy")));
}

#[test]
fn repoint_needs_confirmation_and_shows_nothing_changed_without_it() {
  let mut e = env(Platform::Launchd);
  let old = plist_with("/old/place/tmgr", "/keep/me:/and/me");
  put_service(&e, &old);
  put_target(&mut e, b"bundled-binary", Some("1.0.230"));
  let st = status(&e.ctx, &mut e.host);
  assert_eq!((st.service, st.service_path.as_deref()), (ServiceState::RepointNeeded, Some("/old/place/tmgr")));
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!((r.outcome, r.needs), (Outcome::NeedsConfirm, vec![Need::RepointService]));
  assert_eq!(fs::read_to_string(&e.ctx.svc.file).unwrap(), old);
  assert!(e.host.calls.is_empty());
}

#[test]
fn launchd_repoint_stops_waits_boots_out_rewrites_keeping_path_and_retries_bootstrap() {
  let mut e = env(Platform::Launchd);
  put_service(&e, &plist_with("/old/place/tmgr", "/keep/me:/and/me"));
  put_target(&mut e, b"bundled-binary", Some("1.0.230"));
  e.host.sessions = Some(3);
  e.host.login = Some("/login/only".into());
  e.host.bootstrap_fail_times = 2;
  let r = run_install(&e.ctx, &mut e.host, true, false);
  assert!(r.needs.is_empty());
  assert!(r.warnings.iter().all(|w| !w.contains("Cannot")), "{:?}", r.warnings);
  let content = fs::read_to_string(&e.ctx.svc.file).unwrap();
  assert_eq!(service::plist_exe(&content).as_deref(), Some(e.ctx.target.to_str().unwrap()));
  assert_eq!(service::plist_path(&content).as_deref(), Some("/keep/me:/and/me"));
  assert_eq!(service::plist_log(&content).as_deref(), Some("/log/runner.log"));
  assert!(e.host.cli_calls.iter().any(|c| c == &["runner", "stop"]));
  let verbs: Vec<_> = e.host.calls.iter().map(|c| c[1].clone()).collect();
  assert_eq!(verbs, vec!["bootout", "bootstrap", "bootstrap", "bootstrap"]);
  assert!(e.host.cli_calls.iter().all(|c| c[1] != "restart"));
}

#[test]
fn launchd_repoint_reports_bootstrap_failure() {
  let mut e = env(Platform::Launchd);
  put_service(&e, &plist_with("/old/place/tmgr", "/p"));
  put_target(&mut e, b"bundled-binary", Some("1.0.230"));
  e.host.bootstrap_fail_times = 99;
  let r = run_install(&e.ctx, &mut e.host, true, false);
  assert!(r.warnings.iter().any(|w| w.contains("Cannot load the runner service")));
}

#[test]
fn systemd_unit_without_killmode_and_live_sessions_is_not_repointed() {
  let mut e = env(Platform::Systemd);
  let mut unit = service::unit("/old/place/tmgr", "/p").unwrap();
  unit = unit.replace("KillMode=process\n", "");
  assert!(!service::unit_keeps_children(&unit));
  put_service(&e, &unit);
  put_target(&mut e, b"bundled-binary", Some("1.0.230"));
  e.host.sessions = Some(2);
  let r = run_install(&e.ctx, &mut e.host, true, false);
  assert_eq!(fs::read_to_string(&e.ctx.svc.file).unwrap(), unit);
  assert!(r.warnings.iter().any(|w| w.contains("outdated")));
  assert!(e.host.calls.is_empty());
  assert!(e.host.cli_calls.iter().all(|c| c[1] != "stop"));
}

#[test]
fn systemd_repoint_keeps_path_and_starts_the_unit() {
  let mut e = env(Platform::Systemd);
  put_service(&e, &service::unit("/old/place/tmgr", "/keep/me:/x").unwrap());
  put_target(&mut e, b"bundled-binary", Some("1.0.230"));
  e.host.sessions = Some(0);
  let r = run_install(&e.ctx, &mut e.host, true, false);
  assert!(r.warnings.iter().all(|w| !w.contains("Cannot")), "{:?}", r.warnings);
  let content = fs::read_to_string(&e.ctx.svc.file).unwrap();
  assert_eq!(service::unit_exe(&content).as_deref(), Some(e.ctx.target.to_str().unwrap()));
  assert_eq!(service::unit_path(&content).as_deref(), Some("/keep/me:/x"));
  assert_eq!(e.host.calls.last().unwrap().last().map(String::as_str), Some(service::UNIT));
  assert!(e.host.calls.last().unwrap().iter().any(|a| a == "start"));
}

#[test]
fn install_that_does_not_run_is_failed_and_leaves_the_old_target() {
  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"old", Some("1.0.100"));
  e.host.broken_temp = true;
  let r = run_install(&e.ctx, &mut e.host, true, false);
  assert_eq!(r.outcome, Outcome::Failed);
  assert!(r.message.contains("does not run"));
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"old");
  let left: Vec<_> = fs::read_dir(e.ctx.target.parent().unwrap()).unwrap().map(|f| f.unwrap().file_name()).collect();
  assert_eq!(left.len(), 1);
}

#[test]
fn unrunnable_bundled_cli_fails_before_touching_anything() {
  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"newer-cli", Some("9.0.0"));
  e.host.broken_target = e.ctx.bundled.clone();
  for confirm in [false, true] {
    let r = run_install(&e.ctx, &mut e.host, confirm, false);
    assert_eq!((r.outcome, r.needs.is_empty()), (Outcome::Failed, true));
    assert!(r.message.contains("bundled"));
  }
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"newer-cli");
  assert!(e.host.calls.is_empty());
}

#[test]
fn replace_and_repoint_are_asked_together_before_anything_changes() {
  let mut e = env(Platform::Launchd);
  let old = plist_with("/old/place/tmgr", "/keep/me");
  put_service(&e, &old);
  put_target(&mut e, b"old", Some("1.0.100"));
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!((r.outcome, r.needs), (Outcome::NeedsConfirm, vec![Need::ReplaceBinary, Need::RepointService]));
  assert!(r.message.contains("/old/place/tmgr"));
  assert!(e.host.calls.is_empty());
  assert_eq!(fs::read_to_string(&e.ctx.svc.file).unwrap(), old);
  assert_eq!(fs::read(&e.ctx.target).unwrap(), b"old");
}

#[test]
fn service_exe_through_a_symlink_to_the_target_counts_as_the_target() {
  let mut e = env(Platform::Launchd);
  put_target(&mut e, b"bundled-binary", Some("1.0.230"));
  let link = e.dir.path().join("link-to-tmgr");
  symlink(&e.ctx.target, &link).unwrap();
  put_service(&e, &plist_with(link.to_str().unwrap(), "/p"));
  assert_eq!(status(&e.ctx, &mut e.host).service, ServiceState::Ok);
}

#[test]
fn symlinked_target_with_service_on_the_real_file_asks_about_the_service_too() {
  let mut e = env(Platform::Launchd);
  let real = e.dir.path().join("real-place").join("tmgr");
  fs::create_dir_all(real.parent().unwrap()).unwrap();
  fs::write(&real, b"old").unwrap();
  fs::create_dir_all(e.ctx.target.parent().unwrap()).unwrap();
  symlink(&real, &e.ctx.target).unwrap();
  e.host.versions.insert(e.ctx.target.clone(), "1.0.100".into());
  let plist = plist_with(real.to_str().unwrap(), "/p");
  put_service(&e, &plist);
  let r = run_install(&e.ctx, &mut e.host, false, false);
  assert_eq!((r.outcome, r.needs), (Outcome::NeedsConfirm, vec![Need::ReplaceBinary, Need::RepointService]));
  assert!(e.host.calls.is_empty());
  assert_eq!(fs::read_to_string(&e.ctx.svc.file).unwrap(), plist);
  assert!(fs::symlink_metadata(&e.ctx.target).unwrap().file_type().is_symlink());
}
