use tauri::{AppHandle, Runtime, Webview};

use crate::terminal::require_label;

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
}
