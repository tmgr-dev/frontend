use tauri::{AppHandle, Manager, Runtime, Webview, WebviewWindow, Window};

use crate::terminal::require_label;

pub fn main_window<R: Runtime>(app: &AppHandle<R>) -> Option<Window<R>> {
  app.get_window("main")
}

pub enum Surface<R: Runtime> {
  Docked(Webview<R>),
  Standalone(WebviewWindow<R>),
}

pub fn find<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<Surface<R>> {
  if let Some(window) = app.get_webview_window(label) {
    return Some(Surface::Standalone(window));
  }
  app.get_webview(label).map(Surface::Docked)
}

impl<R: Runtime> Surface<R> {
  pub fn is_visible(&self) -> bool {
    match self {
      Self::Docked(w) => w.window().is_visible().unwrap_or(false),
      Self::Standalone(w) => w.is_visible().unwrap_or(false),
    }
  }

  pub fn is_minimized(&self) -> bool {
    match self {
      Self::Docked(w) => w.window().is_minimized().unwrap_or(false),
      Self::Standalone(w) => w.is_minimized().unwrap_or(false),
    }
  }

  pub fn reveal(&self) {
    match self {
      Self::Docked(w) => {
        let window = w.window();
        let _ = window.unminimize();
        let _ = window.show();
        let _ = w.set_focus();
      }
      Self::Standalone(w) => {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
      }
    }
  }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Screen {
  Manager,
  Decisions,
  Outbox,
  Terminal,
}

impl Screen {
  fn parse(name: &str) -> Option<Self> {
    match name {
      "manager" => Some(Self::Manager),
      "decisions" => Some(Self::Decisions),
      "outbox" => Some(Self::Outbox),
      "terminal" => Some(Self::Terminal),
      _ => None,
    }
  }
}

#[tauri::command]
pub fn screen_show<R: Runtime>(webview: Webview<R>, app: AppHandle<R>, screen: String) -> Result<(), String> {
  require_label(webview.label(), "main")?;
  match Screen::parse(&screen).ok_or_else(|| format!("unknown screen: {screen}"))? {
    Screen::Manager => crate::manager::open_window(&app),
    #[cfg(unix)]
    Screen::Decisions => crate::decisions::open_window(&app),
    #[cfg(unix)]
    Screen::Outbox => crate::outbox::open_window(&app),
    #[cfg(not(unix))]
    Screen::Decisions | Screen::Outbox => return Err(format!("{screen} is not available on this platform")),
    Screen::Terminal => crate::terminal::open_window(&app),
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn maps_the_four_windows() {
    assert_eq!(Screen::parse("manager"), Some(Screen::Manager));
    assert_eq!(Screen::parse("decisions"), Some(Screen::Decisions));
    assert_eq!(Screen::parse("outbox"), Some(Screen::Outbox));
    assert_eq!(Screen::parse("terminal"), Some(Screen::Terminal));
  }

  #[test]
  fn rejects_anything_else() {
    assert_eq!(Screen::parse("tasks"), None);
    assert_eq!(Screen::parse(""), None);
  }

  fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
      let path = entry.unwrap().path();
      if path.is_dir() {
        rust_files(&path, out);
      } else if path.extension().is_some_and(|e| e == "rs") {
        out.push(path);
      }
    }
  }

  #[test]
  fn docked_surfaces_never_take_a_webview_window_argument() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.join("manager/mod.rs"), src.join("manager/open_in_app.rs"), src.join("manager/secret_drop.rs"), src.join("outbox/mod.rs")];
    rust_files(&src.join("decisions"), &mut files);
    for file in files {
      let text = std::fs::read_to_string(&file).unwrap();
      assert!(!text.contains("WebviewWindow<R>"), "{}", file.display());
    }
  }
}
