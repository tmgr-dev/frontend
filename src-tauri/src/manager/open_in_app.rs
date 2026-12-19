#[cfg(target_os = "macos")]
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{Runtime, Url};

use super::{blocking, is_manager_label, validate_external_url};

#[cfg(target_os = "macos")]
const MAX_PATH_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenAction {
  Reveal,
  OpenDefault,
  OpenIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenScope {
  Item,
  Parent,
  Folder,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct AppEntry {
  pub id: String,
  pub label: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OpenApps {
  pub supported: bool,
  pub browsers: Vec<AppEntry>,
  pub editors: Vec<AppEntry>,
  pub finder: bool,
}

fn validate_browser_url(raw: &str) -> Result<Url, String> {
  let invalid = || "invalid link".to_owned();
  let url = validate_external_url(raw).map_err(|_| invalid())?;
  if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
    return Err(invalid());
  }
  Ok(url)
}

#[cfg(target_os = "macos")]
fn is_automount(path: &std::path::Path) -> bool {
  path.starts_with("/net") || path.starts_with("/Network")
}

#[cfg(target_os = "macos")]
fn validate_path(raw: &str, scope: Option<OpenScope>) -> Result<PathBuf, String> {
  let invalid = || "invalid path".to_owned();
  if raw.is_empty() || raw.len() > MAX_PATH_BYTES || raw.contains('\0') {
    return Err(invalid());
  }
  let path = PathBuf::from(raw);
  if !path.is_absolute() || is_automount(&path) {
    return Err(invalid());
  }
  let canonical = std::fs::canonicalize(&path).map_err(|_| invalid())?;
  if is_automount(&canonical) {
    return Err(invalid());
  }
  match scope {
    Some(OpenScope::Parent) => canonical.parent().map(PathBuf::from).ok_or_else(invalid),
    Some(OpenScope::Folder) if canonical.is_dir() => Ok(canonical),
    Some(OpenScope::Folder) => canonical.parent().map(PathBuf::from).ok_or_else(invalid),
    _ => Ok(canonical),
  }
}

#[cfg(target_os = "macos")]
mod mac {
  use std::ffi::OsString;
  use std::io::ErrorKind;
  use std::path::Path;
  use std::process::{Command, Stdio};
  use std::time::{Duration, Instant};

  use objc2_app_kit::NSWorkspace;
  use objc2_foundation::NSString;
  use tauri::Url;

  use super::{AppEntry, OpenAction};

  const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
  const DEFAULT_EXTENSIONS: [&str; 11] = ["pdf", "png", "jpg", "jpeg", "gif", "webp", "txt", "md", "csv", "json", "log"];

  #[derive(Clone, Copy, PartialEq, Eq)]
  pub(super) enum Kind {
    Browser,
    Editor,
  }

  pub(super) struct App {
    pub id: &'static str,
    pub label: &'static str,
    pub bundle: &'static str,
    pub kind: Kind,
  }

  pub(super) const APPS: [App; 12] = [
    App { id: "chrome", label: "Chrome", bundle: "com.google.Chrome", kind: Kind::Browser },
    App { id: "safari", label: "Safari", bundle: "com.apple.Safari", kind: Kind::Browser },
    App { id: "firefox", label: "Firefox", bundle: "org.mozilla.firefox", kind: Kind::Browser },
    App { id: "arc", label: "Arc", bundle: "company.thebrowser.Browser", kind: Kind::Browser },
    App { id: "brave", label: "Brave", bundle: "com.brave.Browser", kind: Kind::Browser },
    App { id: "edge", label: "Edge", bundle: "com.microsoft.edgemac", kind: Kind::Browser },
    App { id: "zen", label: "Zen", bundle: "app.zen-browser.zen", kind: Kind::Browser },
    App { id: "opera", label: "Opera", bundle: "com.operasoftware.Opera", kind: Kind::Browser },
    App { id: "vivaldi", label: "Vivaldi", bundle: "com.vivaldi.Vivaldi", kind: Kind::Browser },
    App { id: "vscode", label: "VS Code", bundle: "com.microsoft.VSCode", kind: Kind::Editor },
    App { id: "cursor", label: "Cursor", bundle: "com.todesktop.230313mzl4w4u92", kind: Kind::Editor },
    App { id: "zed", label: "Zed", bundle: "dev.zed.Zed", kind: Kind::Editor },
  ];

  pub(super) fn app_by_id(id: &str, kind: Kind) -> Option<&'static App> {
    APPS.iter().find(|a| a.id == id && a.kind == kind)
  }

  fn is_installed(bundle: &str) -> bool {
    NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle)).is_some()
  }

  pub(super) fn is_package(path: &Path) -> bool {
    NSWorkspace::sharedWorkspace().isFilePackageAtPath(&NSString::from_str(&path.to_string_lossy()))
  }

  pub(super) fn installed(kind: Kind) -> Vec<AppEntry> {
    APPS.iter().filter(|a| a.kind == kind && is_installed(a.bundle)).map(|a| AppEntry { id: a.id.to_owned(), label: a.label.to_owned() }).collect()
  }

  pub(super) fn url_argv(app: &App, url: &Url) -> Vec<OsString> {
    vec!["-b".into(), app.bundle.into(), url.as_str().into()]
  }

  pub(super) fn path_argv(action: OpenAction, app: Option<&App>, path: &Path) -> Vec<OsString> {
    match (action, app) {
      (OpenAction::Reveal, _) => vec!["-R".into(), path.into()],
      (OpenAction::OpenDefault, _) => vec![path.into()],
      (OpenAction::OpenIn, Some(app)) => vec!["-b".into(), app.bundle.into(), path.into()],
      (OpenAction::OpenIn, None) => Vec::new(),
    }
  }

  pub(super) fn default_policy(path: &Path, is_package: impl Fn(&Path) -> bool) -> Result<(), String> {
    let denied = || "this file cannot be opened in the default app".to_owned();
    let meta = std::fs::metadata(path).map_err(|_| "invalid path".to_owned())?;
    if meta.is_dir() {
      return if is_package(path) { Err(denied()) } else { Ok(()) };
    }
    let allowed = meta.is_file() && path.extension().and_then(|e| e.to_str()).is_some_and(|e| DEFAULT_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
    if allowed {
      Ok(())
    } else {
      Err(denied())
    }
  }

  pub(super) fn command_for(args: &[OsString]) -> Command {
    let mut command = Command::new("/usr/bin/open");
    command.args(args).env_clear().env("PATH", "/usr/bin:/bin");
    command
  }

  pub(super) fn run_open(args: &[OsString]) -> Result<(), String> {
    let mut child = command_for(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| {
      if e.kind() == ErrorKind::NotFound {
        "app not found".to_owned()
      } else {
        "could not open".to_owned()
      }
    })?;
    let started = Instant::now();
    loop {
      match child.try_wait() {
        Ok(Some(status)) if status.success() => return Ok(()),
        Ok(Some(_)) => return Err("could not open".to_owned()),
        Ok(None) if started.elapsed() >= OPEN_TIMEOUT => {
          let _ = child.kill();
          let _ = child.wait();
          return Err("could not open".to_owned());
        }
        Ok(None) => std::thread::sleep(Duration::from_millis(50)),
        Err(_) => return Err("could not open".to_owned()),
      }
    }
  }

  #[cfg(test)]
  mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
      fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tmgr-open-in-app-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(std::fs::canonicalize(dir).unwrap())
      }
    }

    impl Drop for TempDir {
      fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
      }
    }

    #[test]
    fn allowlist_ids_are_unique_and_kind_scoped() {
      for app in APPS.iter() {
        assert_eq!(APPS.iter().filter(|a| a.id == app.id).count(), 1);
      }
      assert_eq!(app_by_id("chrome", Kind::Browser).unwrap().bundle, "com.google.Chrome");
      assert_eq!(app_by_id("cursor", Kind::Editor).unwrap().bundle, "com.todesktop.230313mzl4w4u92");
      assert!(app_by_id("chrome", Kind::Editor).is_none());
      assert!(app_by_id("vscode", Kind::Browser).is_none());
      assert!(app_by_id("com.google.Chrome", Kind::Browser).is_none());
      assert!(app_by_id("", Kind::Browser).is_none());
    }

    #[test]
    fn url_argv_uses_bundle_id_and_normalised_url() {
      let app = app_by_id("firefox", Kind::Browser).unwrap();
      let url = Url::parse("https://Example.com/a b?q=1").unwrap();
      let argv = url_argv(app, &url);
      assert_eq!(argv, vec![OsString::from("-b"), "org.mozilla.firefox".into(), "https://example.com/a%20b?q=1".into()]);
    }

    #[test]
    fn path_argv_per_action() {
      let path = Path::new("/tmp/some dir/file.txt");
      let editor = app_by_id("zed", Kind::Editor);
      assert_eq!(path_argv(OpenAction::Reveal, editor, path), vec![OsString::from("-R"), path.into()]);
      assert_eq!(path_argv(OpenAction::OpenDefault, editor, path), vec![OsString::from(path)]);
      assert_eq!(path_argv(OpenAction::OpenIn, editor, path), vec![OsString::from("-b"), "dev.zed.Zed".into(), path.into()]);
      assert!(path_argv(OpenAction::OpenIn, None, path).is_empty());
    }

    #[test]
    fn default_policy_allows_plain_files_and_non_package_dirs() {
      let tmp = TempDir::new("policy-ok");
      for name in ["a.pdf", "b.PNG", "c.md", "d.json", "e.log"] {
        let file = tmp.0.join(name);
        std::fs::write(&file, b"x").unwrap();
        assert!(default_policy(&file, |_| false).is_ok(), "{name}");
      }
      assert!(default_policy(&tmp.0, |_| false).is_ok());
    }

    #[test]
    fn default_policy_rejects_packages_and_risky_files() {
      let tmp = TempDir::new("policy-deny");
      let denied = "this file cannot be opened in the default app";
      for name in ["run.command", "run.sh", "x.app", "x.dmg", "x.pkg", "x.webloc", "noext", "x.pdf.command"] {
        let file = tmp.0.join(name);
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(default_policy(&file, |_| false).unwrap_err(), denied, "{name}");
      }
      let bundle = tmp.0.join("Thing.app");
      std::fs::create_dir(&bundle).unwrap();
      assert_eq!(default_policy(&bundle, |p| p.extension().is_some_and(|e| e == "app")).unwrap_err(), denied);
      assert_eq!(default_policy(&tmp.0.join("missing.pdf"), |_| false).unwrap_err(), "invalid path");
    }

    #[test]
    fn real_workspace_reports_directories_as_non_packages() {
      let tmp = TempDir::new("pkg");
      assert!(!is_package(&tmp.0));
    }

    #[test]
    fn command_for_uses_absolute_open_with_a_minimal_env() {
      let args = [OsString::from("-b"), "dev.zed.Zed".into()];
      let command = command_for(&args);
      assert_eq!(command.get_program(), "/usr/bin/open");
      assert_eq!(command.get_args().collect::<Vec<_>>(), vec!["-b", "dev.zed.Zed"]);
      let envs: Vec<_> = command.get_envs().collect();
      assert_eq!(envs, vec![(std::ffi::OsStr::new("PATH"), Some(std::ffi::OsStr::new("/usr/bin:/bin")))]);
    }

    #[test]
    fn open_runs_with_cleared_env_and_reports_failure() {
      assert_eq!(run_open(&["-b".into(), "invalid.bundle.id.that.does.not.exist".into()]).unwrap_err(), "could not open");
    }
  }
}

#[cfg(target_os = "macos")]
fn open_url_in_blocking(url: &Url, app_id: &str) -> Result<(), String> {
  let app = mac::app_by_id(app_id, mac::Kind::Browser).ok_or_else(|| "app not found".to_owned())?;
  if !mac::installed(mac::Kind::Browser).iter().any(|a| a.id == app.id) {
    return Err("app not found".to_owned());
  }
  mac::run_open(&mac::url_argv(app, url))
}

#[cfg(target_os = "macos")]
fn open_path_blocking(path: &std::path::Path, action: OpenAction, app_id: Option<&str>) -> Result<(), String> {
  let app = match action {
    OpenAction::OpenIn => {
      let app = app_id.and_then(|id| mac::app_by_id(id, mac::Kind::Editor)).ok_or_else(|| "app not found".to_owned())?;
      if !mac::installed(mac::Kind::Editor).iter().any(|a| a.id == app.id) {
        return Err("app not found".to_owned());
      }
      Some(app)
    }
    OpenAction::OpenDefault => {
      mac::default_policy(path, mac::is_package)?;
      None
    }
    OpenAction::Reveal => None,
  };
  mac::run_open(&mac::path_argv(action, app, path))
}

#[tauri::command]
pub async fn manager_open_apps<R: Runtime>(window: tauri::Webview<R>) -> Result<OpenApps, String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  #[cfg(target_os = "macos")]
  {
    blocking(|| Ok(OpenApps { supported: true, browsers: mac::installed(mac::Kind::Browser), editors: mac::installed(mac::Kind::Editor), finder: true })).await
  }
  #[cfg(not(target_os = "macos"))]
  {
    blocking(|| Ok(OpenApps { supported: false, browsers: Vec::new(), editors: Vec::new(), finder: false })).await
  }
}

#[tauri::command]
pub async fn manager_open_url_in<R: Runtime>(window: tauri::Webview<R>, url: String, app_id: String) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  let parsed = validate_browser_url(&url)?;
  #[cfg(target_os = "macos")]
  {
    blocking(move || open_url_in_blocking(&parsed, &app_id)).await
  }
  #[cfg(not(target_os = "macos"))]
  {
    let _ = (parsed, app_id);
    Err("only available on macOS".to_owned())
  }
}

#[tauri::command]
pub async fn manager_open_path<R: Runtime>(window: tauri::Webview<R>, path: String, action: OpenAction, app_id: Option<String>, scope: Option<OpenScope>) -> Result<(), String> {
  if !is_manager_label(window.label()) {
    return Err("not allowed from this window".to_owned());
  }
  #[cfg(target_os = "macos")]
  {
    blocking(move || {
      let resolved = validate_path(&path, scope)?;
      open_path_blocking(&resolved, action, app_id.as_deref())
    })
    .await
  }
  #[cfg(not(target_os = "macos"))]
  {
    let _ = (path, action, app_id, scope);
    Err("only available on macOS".to_owned())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn browser_url_accepts_plain_http_and_https() {
    assert_eq!(validate_browser_url("https://example.com/a?b=1").unwrap().as_str(), "https://example.com/a?b=1");
    assert_eq!(validate_browser_url("  http://Example.com  ").unwrap().as_str(), "http://example.com/");
  }

  #[test]
  fn browser_url_rejects_everything_else() {
    for raw in ["", "mailto:a@example.com", "file:///etc/passwd", "javascript:alert(1)", "https://user@example.com/", "https://user:pw@example.com/", "https://", "not a url", "ftp://example.com"] {
      assert_eq!(validate_browser_url(raw).unwrap_err(), "invalid link", "{raw}");
    }
    assert!(validate_browser_url(&format!("https://example.com/{}", "a".repeat(9000))).is_err());
  }

  #[cfg(target_os = "macos")]
  mod macos {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
      fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tmgr-open-path-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(std::fs::canonicalize(dir).unwrap())
      }
    }

    impl Drop for TempDir {
      fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
      }
    }

    #[test]
    fn path_is_canonicalised_and_symlinks_resolved() {
      let tmp = TempDir::new("canon");
      let file = tmp.0.join("a.txt");
      std::fs::write(&file, b"x").unwrap();
      let link = tmp.0.join("link.txt");
      std::os::unix::fs::symlink(&file, &link).unwrap();
      let dotted = format!("{}/sub/../a.txt", tmp.0.display());
      std::fs::create_dir(tmp.0.join("sub")).unwrap();
      assert_eq!(validate_path(&dotted, None).unwrap(), file);
      assert_eq!(validate_path(link.to_str().unwrap(), Some(OpenScope::Item)).unwrap(), file);
    }

    #[test]
    fn parent_scope_returns_the_containing_directory() {
      let tmp = TempDir::new("parent");
      let file = tmp.0.join("a.txt");
      std::fs::write(&file, b"x").unwrap();
      assert_eq!(validate_path(file.to_str().unwrap(), Some(OpenScope::Parent)).unwrap(), tmp.0);
      assert_eq!(validate_path("/", Some(OpenScope::Parent)).unwrap_err(), "invalid path");
      assert_eq!(validate_path("/", Some(OpenScope::Item)).unwrap(), PathBuf::from("/"));
    }

    #[test]
    fn folder_scope_keeps_directories_and_takes_the_parent_of_files() {
      let tmp = TempDir::new("folder");
      let file = tmp.0.join("a.txt");
      std::fs::write(&file, b"x").unwrap();
      assert_eq!(validate_path(file.to_str().unwrap(), Some(OpenScope::Folder)).unwrap(), tmp.0);
      assert_eq!(validate_path(tmp.0.to_str().unwrap(), Some(OpenScope::Folder)).unwrap(), tmp.0);
    }

    #[test]
    fn automount_paths_are_rejected_before_and_after_canonicalisation() {
      for raw in ["/net", "/net/host/share", "/Network/Servers/x", "//net/host", "/net/../etc/hosts"] {
        assert_eq!(validate_path(raw, None).unwrap_err(), "invalid path", "{raw}");
      }
      assert!(is_automount(std::path::Path::new("/net/x")));
      assert!(is_automount(std::path::Path::new("/Network/x")));
      assert!(!is_automount(std::path::Path::new("/netfoo/x")));
      assert!(!is_automount(std::path::Path::new("/tmp/net")));
      let tmp = TempDir::new("automount");
      let link = tmp.0.join("to-net");
      std::os::unix::fs::symlink("/net", &link).unwrap();
      assert_eq!(validate_path(link.to_str().unwrap(), None).unwrap_err(), "invalid path");
    }

    #[test]
    fn invalid_paths_are_rejected() {
      let tmp = TempDir::new("invalid");
      let missing = tmp.0.join("missing");
      let long = format!("/{}", "a".repeat(MAX_PATH_BYTES));
      for raw in ["", "relative/file.txt", "./x", "~/x", "/a\0b", missing.to_str().unwrap(), long.as_str()] {
        assert_eq!(validate_path(raw, None).unwrap_err(), "invalid path", "{raw:?}");
      }
    }
  }
}
