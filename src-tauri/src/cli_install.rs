use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallState {
  Unsupported,
  NotBundled,
  Missing,
  UpToDate,
  UpdateAvailable,
  NewerInstalled,
  Foreign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceState {
  None,
  Ok,
  RepointNeeded,
  Foreign,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliInstallStatus {
  pub supported: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
  pub state: InstallState,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub bundled_version: Option<String>,
  pub installed_path: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub installed_version: Option<String>,
  pub on_path: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub shadowed_by: Option<String>,
  pub service: ServiceState,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub service_path: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub path_hint: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
  Installed,
  Updated,
  Unchanged,
  NeedsConfirm,
  Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Need {
  ReplaceBinary,
  RepointService,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliInstallResult {
  pub outcome: Outcome,
  pub message: String,
  pub needs: Vec<Need>,
  pub warnings: Vec<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub path_hint: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
  installed_sha: Option<String>,
  auto_run_sha: Option<String>,
}

const PATH_HINT: &str = "export PATH=\"$HOME/.local/bin:$PATH\"";

#[cfg(unix)]
pub use unix::*;

#[cfg(not(unix))]
mod other {
  use super::*;

  fn unsupported() -> CliInstallStatus {
    CliInstallStatus {
      supported: false,
      reason: Some("The tmgr command-line tool is not available on this platform.".into()),
      state: InstallState::Unsupported,
      bundled_version: None,
      installed_path: String::new(),
      installed_version: None,
      on_path: false,
      shadowed_by: None,
      service: ServiceState::None,
      service_path: None,
      path_hint: None,
    }
  }

  #[tauri::command]
  pub async fn cli_install_status() -> Result<CliInstallStatus, String> {
    Ok(unsupported())
  }

  #[tauri::command]
  pub async fn cli_install(_confirm_replace: bool, _register_service: bool) -> Result<CliInstallResult, String> {
    Ok(CliInstallResult {
      outcome: Outcome::Failed,
      message: unsupported().reason.unwrap_or_default(),
      needs: vec![],
      warnings: vec![],
      path_hint: None,
    })
  }

  pub fn startup<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {}
}

#[cfg(not(unix))]
pub use other::*;

#[cfg(unix)]
mod unix {
  use std::ffi::OsString;
  use std::fs;
  use std::io::{self, Read, Write};
  use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
  use std::path::{Path, PathBuf};
  use std::process::{Command, Stdio};
  use std::sync::Mutex;
  use std::time::{Duration, Instant};

  use sha2::{Digest, Sha256};
  use tauri::{AppHandle, Manager, Runtime, Window};
  use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
  use tmgr_service::{self as service, Exists, Platform, RunOut, ServicePaths, Sys};

  use super::*;

  const CLI_NAME: &str = "tmgr-cli";
  const STOP_WAIT: Duration = Duration::from_secs(30);
  const BOOTSTRAP_TRIES: u32 = 5;
  const RESTART_ARGS: [&str; 4] = ["runner", "restart", "--if-running", "--json"];

  pub struct CliOut {
    pub ok: bool,
    pub stdout: String,
  }

  pub trait Host: Sys {
    fn probe_version(&mut self, exe: &Path) -> Option<String>;
    fn cli(&mut self, exe: &Path, args: &[&str]) -> io::Result<CliOut>;
    fn login_path(&mut self) -> Option<String>;
    fn strip_quarantine(&mut self, path: &Path) -> io::Result<()>;
    fn sleep(&mut self, d: Duration);
  }

  pub struct Ctx {
    pub bundled: Option<PathBuf>,
    pub target: PathBuf,
    pub state_file: PathBuf,
    pub svc: ServicePaths,
    pub runner_log: Option<PathBuf>,
    pub path_env: Option<OsString>,
    pub snap: bool,
  }

  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum Kind {
    Missing,
    Symlink,
    File,
  }

  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum Decision {
    Install,
    Unchanged,
    Foreign,
    Keep { newer: bool },
    Silent,
    Ask,
  }

  pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().split(['-', '+']).next()?;
    let mut it = core.split('.');
    let mut n = || it.next()?.parse::<u64>().ok();
    let out = (n()?, n()?, n()?);
    it.next().is_none().then_some(out)
  }

  pub fn parse_version_json(out: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
    if v.get("schema")?.as_str()? != "tmgr.v1" || !v.get("ok")?.as_bool()? {
      return None;
    }
    Some(v.get("data")?.get("version")?.as_str()?.to_owned())
  }

  fn parse_sessions(out: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
    if !v.get("ok")?.as_bool()? {
      return None;
    }
    v.get("data")?.get("sessions")?.as_u64()
  }

  fn parse_restart(out: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value = serde_json::from_str(out.trim()).map_err(|_| "no JSON answer".to_owned())?;
    if v.get("ok").and_then(|o| o.as_bool()) != Some(true) {
      let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("unknown error");
      return Err(msg.to_owned());
    }
    Ok(
      v.pointer("/data/warnings")
        .and_then(|w| w.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
        .unwrap_or_default(),
    )
  }

  pub fn decide(
    kind: Kind,
    target_sha: Option<&str>,
    bundled_sha: &str,
    installed_ver: Option<&str>,
    bundled_ver: Option<&str>,
    recorded_sha: Option<&str>,
  ) -> Decision {
    if kind == Kind::Missing {
      return Decision::Install;
    }
    if target_sha == Some(bundled_sha) {
      return Decision::Unchanged;
    }
    let Some(installed) = installed_ver else {
      return Decision::Foreign;
    };
    if kind == Kind::Symlink || target_sha.is_none() {
      return Decision::Foreign;
    }
    if let (Some(i), Some(b)) = (parse_version(installed), bundled_ver.and_then(parse_version)) {
      if i >= b {
        return Decision::Keep { newer: i > b };
      }
    }
    if target_sha == recorded_sha {
      Decision::Silent
    } else {
      Decision::Ask
    }
  }

  fn sha256_file(path: &Path) -> io::Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
      let n = f.read(&mut buf)?;
      if n == 0 {
        break;
      }
      h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
  }

  fn read_state(path: &Path) -> State {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
  }

  fn write_state(path: &Path, state: &State) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| io::Error::other("state file has no parent"))?;
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(".cli-install.tmp{}", std::process::id()));
    let res = fs::write(&tmp, serde_json::to_vec_pretty(state).map_err(io::Error::other)?).and_then(|_| fs::rename(&tmp, path));
    if res.is_err() {
      let _ = fs::remove_file(&tmp);
    }
    res
  }

  struct Facts {
    kind: Kind,
    bundled_ver: Option<String>,
    installed_ver: Option<String>,
    decision: Decision,
  }

  fn unsupported_reason(ctx: &Ctx) -> Option<(InstallState, &'static str)> {
    if ctx.snap {
      return Some((InstallState::Unsupported, "Snap packages cannot write to ~/.local/bin. Install the tmgr CLI from tmgr.dev instead."));
    }
    if ctx.bundled.is_none() {
      return Some((InstallState::NotBundled, "This build does not include the tmgr command-line tool."));
    }
    None
  }

  fn inspect(ctx: &Ctx, host: &mut dyn Host) -> Result<Facts, String> {
    let bundled = ctx.bundled.as_ref().ok_or("The tmgr command-line tool is not bundled")?;
    let bundled_sha = sha256_file(bundled).map_err(|e| format!("Cannot read the bundled tmgr: {e}"))?;
    let bundled_ver = host.probe_version(bundled);
    let kind = match fs::symlink_metadata(&ctx.target) {
      Err(e) if e.kind() == io::ErrorKind::NotFound => Kind::Missing,
      Err(e) => return Err(format!("Cannot inspect {}: {e}", ctx.target.display())),
      Ok(m) if m.file_type().is_symlink() => Kind::Symlink,
      Ok(m) if m.is_file() => Kind::File,
      Ok(_) => return Err(format!("{} is not a file", ctx.target.display())),
    };
    let target_sha = (kind != Kind::Missing).then(|| sha256_file(&ctx.target).ok()).flatten();
    let installed_ver = (kind != Kind::Missing && target_sha.is_some()).then(|| host.probe_version(&ctx.target)).flatten();
    let recorded_sha = read_state(&ctx.state_file).installed_sha;
    let decision = decide(kind, target_sha.as_deref(), &bundled_sha, installed_ver.as_deref(), bundled_ver.as_deref(), recorded_sha.as_deref());
    Ok(Facts { kind, bundled_ver, installed_ver, decision })
  }

  fn read_service(ctx: &Ctx) -> Option<String> {
    fs::read(&ctx.svc.file).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
  }

  fn same_exe(ctx: &Ctx, exe: Option<&str>) -> bool {
    let Some(exe) = exe.map(Path::new) else { return false };
    if exe == ctx.target.as_path() {
      return true;
    }
    let (Some(dir), Some(name)) = (ctx.target.parent(), ctx.target.file_name()) else { return false };
    matches!((fs::canonicalize(exe), fs::canonicalize(dir)), (Ok(a), Ok(d)) if a == d.join(name))
  }

  fn service_state(ctx: &Ctx) -> (ServiceState, Option<String>) {
    let Some(content) = read_service(ctx) else {
      return (ServiceState::None, None);
    };
    if !service::is_ours(ctx.svc.platform, &content) {
      return (ServiceState::Foreign, None);
    }
    let exe = service::service_exe(ctx.svc.platform, &content);
    let state = if same_exe(ctx, exe.as_deref()) { ServiceState::Ok } else { ServiceState::RepointNeeded };
    (state, exe)
  }

  fn path_entries(ctx: &Ctx, host: &mut dyn Host) -> Vec<PathBuf> {
    let raw = host.login_path().map(OsString::from).or_else(|| ctx.path_env.clone()).unwrap_or_default();
    std::env::split_paths(&raw).filter(|p| p.is_absolute()).collect()
  }

  fn is_exec(p: &Path) -> bool {
    fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
  }

  pub fn status(ctx: &Ctx, host: &mut dyn Host) -> CliInstallStatus {
    let installed_path = ctx.target.display().to_string();
    let (service, service_path) = service_state(ctx);
    let mut out = CliInstallStatus {
      supported: false,
      reason: None,
      state: InstallState::Unsupported,
      bundled_version: None,
      installed_path,
      installed_version: None,
      on_path: false,
      shadowed_by: None,
      service,
      service_path,
      path_hint: None,
    };
    if let Some((state, reason)) = unsupported_reason(ctx) {
      out.state = state;
      out.reason = Some(reason.into());
      return out;
    }
    out.supported = true;
    let facts = match inspect(ctx, host) {
      Ok(f) => f,
      Err(e) => {
        out.supported = false;
        out.reason = Some(e);
        return out;
      }
    };
    out.bundled_version = facts.bundled_ver.clone();
    out.installed_version = facts.installed_ver.clone();
    out.state = match facts.decision {
      Decision::Install => InstallState::Missing,
      Decision::Unchanged | Decision::Keep { newer: false } => InstallState::UpToDate,
      Decision::Keep { newer: true } => InstallState::NewerInstalled,
      Decision::Foreign => InstallState::Foreign,
      Decision::Silent | Decision::Ask => InstallState::UpdateAvailable,
    };
    let dir = ctx.target.parent().map(Path::to_path_buf);
    let entries = path_entries(ctx, host);
    out.on_path = dir.as_ref().is_some_and(|d| entries.contains(d));
    if let Some(first) = entries.iter().map(|d| d.join("tmgr")).find(|p| is_exec(p)) {
      if first != ctx.target && (out.on_path || facts.kind != Kind::Missing) {
        out.shadowed_by = Some(first.display().to_string());
      }
    }
    if !out.on_path {
      out.path_hint = Some(PATH_HINT.into());
    }
    out
  }

  pub fn install_binary(ctx: &Ctx, host: &mut dyn Host) -> Result<String, String> {
    let bundled = ctx.bundled.as_ref().ok_or("The tmgr command-line tool is not bundled")?;
    let bytes = fs::read(bundled).map_err(|e| format!("Cannot read the bundled tmgr: {e}"))?;
    let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    let parent = ctx.target.parent().ok_or("Invalid install path")?;
    fs::DirBuilder::new().recursive(true).mode(0o755).create(parent).map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    let tmp = parent.join(format!(".tmgr.tmp{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let res = (|| -> io::Result<()> {
      let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o755).open(&tmp)?;
      f.write_all(&bytes)?;
      fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
      f.sync_all()?;
      drop(f);
      let _ = host.strip_quarantine(&tmp);
      Ok(())
    })();
    if let Err(e) = res {
      let _ = fs::remove_file(&tmp);
      return Err(format!("Cannot write {}: {e}", ctx.target.display()));
    }
    if host.probe_version(&tmp).is_none() {
      let _ = fs::remove_file(&tmp);
      return Err("The bundled tmgr does not run, so nothing was replaced".into());
    }
    if let Err(e) = fs::rename(&tmp, &ctx.target) {
      let _ = fs::remove_file(&tmp);
      return Err(format!("Cannot write {}: {e}", ctx.target.display()));
    }
    let mut state = read_state(&ctx.state_file);
    state.installed_sha = Some(sha.clone());
    write_state(&ctx.state_file, &state).map_err(|e| format!("Installed, but could not record the install: {e}"))?;
    Ok(sha)
  }

  fn runner_sessions(ctx: &Ctx, host: &mut dyn Host) -> Option<u64> {
    host.cli(&ctx.target, &["runner", "status", "--json"]).ok().filter(|o| o.ok).and_then(|o| parse_sessions(&o.stdout))
  }

  fn restart_if_running(ctx: &Ctx, host: &mut dyn Host, warnings: &mut Vec<String>) {
    match host.cli(&ctx.target, &RESTART_ARGS) {
      Ok(o) => match parse_restart(&o.stdout) {
        Ok(w) => warnings.extend(w),
        Err(e) => warnings.push(format!("The runner was not restarted: {e}")),
      },
      Err(e) => warnings.push(format!("The runner was not restarted: {e}")),
    }
  }

  fn default_log(ctx: &Ctx) -> Result<String, String> {
    ctx.runner_log.as_ref().map(|p| p.display().to_string()).ok_or_else(|| "Cannot locate the runner directory".to_owned())
  }

  fn create_service(ctx: &Ctx, host: &mut dyn Host, warnings: &mut Vec<String>) -> Result<(), String> {
    let path_env = host.login_path().unwrap_or_default();
    let plan = service::plan_install(&ctx.svc, &ctx.target.display().to_string(), &path_env, &default_log(ctx)?).map_err(|e| e.to_string())?;
    warnings.extend(service::exe_warnings(&ctx.target, ctx.svc.uid));
    service::install(&plan, host).map_err(|e| format!("Cannot register the runner service: {e}"))?;
    if ctx.svc.platform == Platform::Systemd {
      let argv = service::start_argv(&ctx.svc);
      let out = host.run(&argv).map_err(|e| e.to_string())?;
      if !out.ok {
        return Err(format!("Cannot start the runner service: {}", out.stderr.trim()));
      }
    }
    Ok(())
  }

  fn repoint_service(ctx: &Ctx, host: &mut dyn Host, content: &str, warnings: &mut Vec<String>) -> Result<bool, String> {
    let platform = ctx.svc.platform;
    let sessions = runner_sessions(ctx, host).unwrap_or(0);
    if platform == Platform::Systemd && !service::unit_keeps_children(content) && sessions > 0 {
      warnings.push(format!(
        "The runner service unit is outdated and would end {sessions} running session(s) if restarted. Finish them, then run `tmgr runner install-service --install`."
      ));
      return Ok(false);
    }
    let path_env = service::service_path(platform, content).or_else(|| host.login_path()).unwrap_or_default();
    let log = match platform {
      Platform::Launchd => service::plist_log(content).ok_or_else(|| default_log(ctx).unwrap_or_default()).unwrap_or_else(|d| d),
      Platform::Systemd => default_log(ctx)?,
    };
    let mut plan = service::plan_install(&ctx.svc, &ctx.target.display().to_string(), &path_env, &log).map_err(|e| e.to_string())?;
    warnings.extend(service::exe_warnings(&ctx.target, ctx.svc.uid));
    if runner_sessions(ctx, host).is_some() {
      let _ = host.cli(&ctx.target, &["runner", "stop"]);
      let end = Instant::now() + STOP_WAIT;
      while runner_sessions(ctx, host).is_some() {
        if Instant::now() >= end {
          return Err("The runner did not stop in time; the service was left unchanged".into());
        }
        host.sleep(Duration::from_millis(200));
      }
    }
    match platform {
      Platform::Launchd => {
        let commands = std::mem::take(&mut plan.commands);
        let bootout = commands.first().cloned().unwrap_or_default();
        let bootstrap = commands.get(1).cloned().unwrap_or_default();
        let _ = host.run(&bootout);
        if plan.existing != Exists::Same {
          service::install(&plan, host).map_err(|e| format!("Cannot write the service file: {e}"))?;
        }
        let mut last = String::new();
        for attempt in 0..BOOTSTRAP_TRIES {
          match host.run(&bootstrap) {
            Ok(o) if o.ok => return Ok(true),
            Ok(o) => last = o.stderr.trim().to_owned(),
            Err(e) => last = e.to_string(),
          }
          host.sleep(Duration::from_millis(200 << attempt));
        }
        Err(format!("Cannot load the runner service: {last}"))
      }
      Platform::Systemd => {
        service::install(&plan, host).map_err(|e| format!("Cannot update the runner service: {e}"))?;
        let out = host.run(&service::start_argv(&ctx.svc)).map_err(|e| e.to_string())?;
        if out.ok {
          Ok(true)
        } else {
          Err(format!("Cannot start the runner service: {}", out.stderr.trim()))
        }
      }
    }
  }

  fn result(outcome: Outcome, message: impl Into<String>, needs: Vec<Need>, warnings: Vec<String>, hint: Option<String>) -> CliInstallResult {
    CliInstallResult { outcome, message: message.into(), needs, warnings, path_hint: hint }
  }

  pub fn run_install(ctx: &Ctx, host: &mut dyn Host, confirm_replace: bool, register_service: bool) -> CliInstallResult {
    if let Some((_, reason)) = unsupported_reason(ctx) {
      return result(Outcome::Failed, reason, vec![], vec![], None);
    }
    let facts = match inspect(ctx, host) {
      Ok(f) => f,
      Err(e) => return result(Outcome::Failed, e, vec![], vec![], None),
    };
    if facts.bundled_ver.is_none() {
      return result(Outcome::Failed, "The bundled tmgr does not run.", vec![], vec![], None);
    }
    let mut warnings = Vec::new();
    let mut needs = Vec::new();
    let mut changed: Option<Outcome> = None;
    let replace = match facts.decision {
      Decision::Install => Some(Outcome::Installed),
      Decision::Silent => Some(Outcome::Updated),
      Decision::Foreign | Decision::Ask if confirm_replace => Some(Outcome::Updated),
      Decision::Foreign | Decision::Ask => {
        needs.push(Need::ReplaceBinary);
        if let (ServiceState::RepointNeeded, exe) = service_state(ctx) {
          needs.push(Need::RepointService);
          return result(
            Outcome::NeedsConfirm,
            format!("{} needs to be replaced and the runner service currently runs {}.", ctx.target.display(), exe.as_deref().unwrap_or("another copy")),
            needs,
            warnings,
            None,
          );
        }
        return result(Outcome::NeedsConfirm, format!("{} needs to be replaced.", ctx.target.display()), needs, warnings, None);
      }
      Decision::Unchanged | Decision::Keep { .. } => None,
    };
    if let Some(done) = replace {
      if let Err(e) = install_binary(ctx, host) {
        return result(Outcome::Failed, e, needs, warnings, None);
      }
      changed = Some(if facts.kind == Kind::Missing { Outcome::Installed } else { done });
    }
    let mut service_failed = None;
    match read_service(ctx) {
      None if register_service => {
        if let Err(e) = create_service(ctx, host, &mut warnings) {
          service_failed = Some(e);
        }
      }
      None => {}
      Some(content) if !service::is_ours(ctx.svc.platform, &content) => {
        warnings.push(format!("{} is not managed by TMGR and was left untouched.", ctx.svc.file.display()));
      }
      Some(content) => {
        let exe = service::service_exe(ctx.svc.platform, &content);
        if same_exe(ctx, exe.as_deref()) {
          if changed.is_some() {
            restart_if_running(ctx, host, &mut warnings);
          }
        } else if !confirm_replace {
          needs.push(Need::RepointService);
        } else if let Err(e) = repoint_service(ctx, host, &content, &mut warnings) {
          service_failed = Some(e);
        }
      }
    }
    if let Some(e) = service_failed {
      warnings.push(e);
    }
    let hint = {
      let entries = path_entries(ctx, host);
      let on_path = ctx.target.parent().is_some_and(|d| entries.contains(&d.to_path_buf()));
      (!on_path).then(|| PATH_HINT.to_owned())
    };
    let tool = ctx.target.display();
    match (changed, needs.is_empty()) {
      (Some(o), _) => {
        let verb = if o == Outcome::Installed { "installed" } else { "updated" };
        let mut msg = format!("The tmgr command was {verb} at {tool}.");
        if !needs.is_empty() {
          msg.push_str(" The runner service still runs another copy and needs your confirmation to switch.");
        }
        result(o, msg, needs, warnings, hint)
      }
      (None, true) => result(Outcome::Unchanged, format!("{tool} is already up to date."), needs, warnings, hint),
      (None, false) => result(Outcome::NeedsConfirm, "The runner service runs another copy of tmgr and needs your confirmation to switch.", needs, warnings, hint),
    }
  }

  fn bundled_path() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.join(CLI_NAME);
    p.is_file().then_some(p)
  }

  fn real_ctx<R: Runtime>(app: &AppHandle<R>) -> Result<Ctx, String> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).filter(|h| h.is_absolute()).ok_or("HOME is not set")?;
    let xdg = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    let state_file = app.path().app_data_dir().map_err(|e| e.to_string())?.join("cli-install.json");
    Ok(Ctx {
      bundled: bundled_path(),
      target: home.join(".local/bin/tmgr"),
      state_file,
      svc: ServicePaths::new(Platform::current(), &home, xdg.as_deref(), unsafe { libc::getuid() }),
      runner_log: tmgr_ipc::dirs::runner_dir().ok().map(|d| d.join("runner.log")),
      path_env: std::env::var_os("PATH"),
      snap: std::env::var_os("SNAP").is_some_and(|v| !v.is_empty()),
    })
  }

  struct RealHost;

  fn run_cleared(exe: &Path, args: &[&str], timeout: Duration) -> io::Result<CliOut> {
    let mut cmd = Command::new(exe);
    cmd.args(args).env_clear().stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    for key in ["HOME", "PATH"] {
      if let Some(v) = std::env::var_os(key) {
        cmd.env(key, v);
      }
    }
    let mut child = cmd.spawn()?;
    let mut stdout = child.stdout.take().ok_or_else(|| io::Error::other("no stdout"))?;
    let reader = std::thread::spawn(move || {
      let mut s = String::new();
      let _ = stdout.read_to_string(&mut s);
      s
    });
    let end = Instant::now() + timeout;
    let status = loop {
      if let Some(s) = child.try_wait()? {
        break s;
      }
      if Instant::now() >= end {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(io::ErrorKind::TimedOut, "command timed out"));
      }
      std::thread::sleep(Duration::from_millis(25));
    };
    Ok(CliOut { ok: status.success(), stdout: reader.join().unwrap_or_default() })
  }

  impl Sys for RealHost {
    fn run(&mut self, argv: &[String]) -> io::Result<RunOut> {
      let (prog, args) = argv.split_first().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty command"))?;
      if !prog.starts_with('/') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "service commands run by absolute path only"));
      }
      let mut cmd = Command::new(prog);
      cmd.args(args).env_clear().env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
      for k in ["HOME", "USER", "LOGNAME", "LANG", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "DBUS_SESSION_BUS_ADDRESS"] {
        if let Some(v) = std::env::var_os(k) {
          cmd.env(k, v);
        }
      }
      let out = cmd.output()?;
      Ok(RunOut { ok: out.status.success(), stderr: String::from_utf8_lossy(&out.stderr).into_owned() })
    }
  }

  impl Host for RealHost {
    fn probe_version(&mut self, exe: &Path) -> Option<String> {
      let out = run_cleared(exe, &["version", "--json"], Duration::from_secs(5)).ok()?;
      out.ok.then(|| parse_version_json(&out.stdout)).flatten()
    }

    fn cli(&mut self, exe: &Path, args: &[&str]) -> io::Result<CliOut> {
      run_cleared(exe, args, Duration::from_secs(45))
    }

    fn login_path(&mut self) -> Option<String> {
      static CACHE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
      CACHE.get_or_init(crate::agent_connect::login_path).clone()
    }

    #[cfg(target_os = "macos")]
    fn strip_quarantine(&mut self, path: &Path) -> io::Result<()> {
      use std::os::unix::ffi::OsStrExt;
      let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
      let name = std::ffi::CString::new("com.apple.quarantine").map_err(io::Error::other)?;
      if unsafe { libc::removexattr(c.as_ptr(), name.as_ptr(), 0) } == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::ENOATTR) {
        Ok(())
      } else {
        Err(io::Error::last_os_error())
      }
    }

    #[cfg(not(target_os = "macos"))]
    fn strip_quarantine(&mut self, _path: &Path) -> io::Result<()> {
      Ok(())
    }

    fn sleep(&mut self, d: Duration) {
      std::thread::sleep(d);
    }
  }

  static BUSY: Mutex<()> = Mutex::new(());

  fn ensure_main<R: Runtime>(window: &Window<R>) -> Result<(), String> {
    if window.label() == "main" {
      Ok(())
    } else {
      Err("The CLI install may only be used from the main window".into())
    }
  }

  async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
  }

  #[tauri::command]
  pub async fn cli_install_status<R: Runtime>(window: Window<R>, app: AppHandle<R>) -> Result<CliInstallStatus, String> {
    ensure_main(&window)?;
    blocking(move || {
      let ctx = real_ctx(&app)?;
      let _guard = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
      Ok(status(&ctx, &mut RealHost))
    })
    .await
  }

  #[tauri::command]
  pub async fn cli_install<R: Runtime>(window: Window<R>, app: AppHandle<R>, confirm_replace: bool, register_service: bool) -> Result<CliInstallResult, String> {
    ensure_main(&window)?;
    blocking(move || {
      let ctx = real_ctx(&app)?;
      let _guard = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
      Ok(run_install(&ctx, &mut RealHost, confirm_replace, register_service))
    })
    .await
  }

  fn ask_message(ctx: &Ctx, needs: &[Need]) -> String {
    let mut parts = Vec::new();
    if needs.contains(&Need::ReplaceBinary) {
      parts.push(format!("replace the existing file at {}", ctx.target.display()));
    }
    if needs.contains(&Need::RepointService) {
      let (_, exe) = service_state(ctx);
      parts.push(format!("restart the runner service with this copy (it currently runs {})", exe.unwrap_or_else(|| "another copy".into())));
    }
    format!("TMGR ships a matching tmgr command-line tool. Install it to {} and {}?", ctx.target.display(), parts.join(" and "))
  }

  fn auto_run<R: Runtime>(app: &AppHandle<R>) {
    let Ok(ctx) = real_ctx(app) else { return };
    if unsupported_reason(&ctx).is_some() {
      return;
    }
    let (bundled_sha, recorded) = {
      let _guard = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
      let Some(sha) = ctx.bundled.as_ref().and_then(|b| sha256_file(b).ok()) else { return };
      (sha, read_state(&ctx.state_file).auto_run_sha)
    };
    if recorded.as_deref() == Some(bundled_sha.as_str()) {
      return;
    }
    let mut res = {
      let _guard = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
      run_install(&ctx, &mut RealHost, false, false)
    };
    if res.outcome == Outcome::Failed {
      log::warn!("[cli-install] {}", res.message);
      return;
    }
    if !res.needs.is_empty() {
      let replace = app
        .dialog()
        .message(ask_message(&ctx, &res.needs))
        .title("tmgr command-line tool")
        .kind(MessageDialogKind::Info)
        .buttons(MessageDialogButtons::OkCancelCustom("Replace".to_owned(), "Keep".to_owned()))
        .blocking_show();
      if replace {
        let _guard = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        res = run_install(&ctx, &mut RealHost, true, false);
      }
    }
    for w in &res.warnings {
      log::warn!("[cli-install] {w}");
    }
    log::info!("[cli-install] {}", res.message);
    if res.outcome != Outcome::Failed {
      let _guard = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
      let mut state = read_state(&ctx.state_file);
      state.auto_run_sha = Some(bundled_sha);
      if let Err(e) = write_state(&ctx.state_file, &state) {
        log::warn!("[cli-install] cannot record auto-run: {e}");
      }
    }
  }

  pub fn startup<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    std::thread::spawn(move || auto_run(&app));
  }

  #[cfg(test)]
  mod tests;
}
