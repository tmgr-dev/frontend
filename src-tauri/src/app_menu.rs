use tauri::menu::{Menu, MenuItemBuilder, PredefinedMenuItem};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::native_i18n::{tr, Key};
use crate::tray;

pub const CHECK_FOR_UPDATES_ID: &str = "check_for_updates";
pub const TERMINAL_ID: &str = "open_terminal";
pub const TASKS_ID: &str = "rail_tasks";
pub const PAGES_ID: &str = "rail_pages";
pub const MANAGER_ID: &str = "open_manager";
pub const DECISIONS_ID: &str = "open_decisions";
pub const OUTBOX_ID: &str = "open_outbox";
pub const TOGGLE_SIDEBAR_ID: &str = "toggle_sidebar";
pub const NAV_BACK_ID: &str = "nav_back";
pub const NAV_FORWARD_ID: &str = "nav_forward";

/// Starts from Tauri's default macOS app menu (App/File/Edit/View/Window/Help) so every stock
/// item keeps working, and adds "Check for Updates…" to the top of File.
pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
  let menu = Menu::default(app)?;
  let file_menu = menu.items()?.into_iter().find_map(|item| {
    item
      .as_submenu()
      .filter(|submenu| submenu.text().ok().as_deref() == Some("File"))
      .cloned()
  });
  if let Some(file_menu) = file_menu {
    let check_for_updates =
      MenuItemBuilder::with_id(CHECK_FOR_UPDATES_ID, tr(Key::CheckForUpdates)).build(app)?;
    file_menu.insert(&PredefinedMenuItem::separator(app)?, 0)?;
    file_menu.insert(&check_for_updates, 0)?;
  }
  let view_menu = menu.items()?.into_iter().find_map(|item| {
    item
      .as_submenu()
      .filter(|submenu| submenu.text().ok().as_deref() == Some("View"))
      .cloned()
  });
  if let Some(view_menu) = view_menu {
    let back = MenuItemBuilder::with_id(NAV_BACK_ID, tr(Key::Back)).build(app)?;
    let forward = MenuItemBuilder::with_id(NAV_FORWARD_ID, tr(Key::Forward)).build(app)?;
    let toggle_sidebar = MenuItemBuilder::with_id(TOGGLE_SIDEBAR_ID, "Toggle Sidebar")
      .accelerator("CmdOrCtrl+\\")
      .build(app)?;
    view_menu.insert(&PredefinedMenuItem::separator(app)?, 0)?;
    view_menu.insert(&toggle_sidebar, 0)?;
    view_menu.insert(&forward, 0)?;
    view_menu.insert(&back, 0)?;
  }
  let window_menu = menu.items()?.into_iter().find_map(|item| {
    item
      .as_submenu()
      .filter(|submenu| submenu.text().ok().as_deref() == Some("Window"))
      .cloned()
  });
  if let Some(window_menu) = window_menu {
    let terminal = MenuItemBuilder::with_id(TERMINAL_ID, crate::terminal::TITLE)
      .accelerator("Alt+Shift+X")
      .build(app)?;
    let tasks = MenuItemBuilder::with_id(TASKS_ID, "Tasks").accelerator("Alt+Shift+H").build(app)?;
    let pages = MenuItemBuilder::with_id(PAGES_ID, "Pages").accelerator("Alt+Shift+P").build(app)?;
    let manager = MenuItemBuilder::with_id(MANAGER_ID, crate::manager::TITLE).build(app)?;
    let decisions = MenuItemBuilder::with_id(DECISIONS_ID, "Decisions").build(app)?;
    let outbox = MenuItemBuilder::with_id(OUTBOX_ID, "Outbox").accelerator("Alt+Shift+O").build(app)?;
    window_menu.append(&PredefinedMenuItem::separator(app)?)?;
    window_menu.append(&tasks)?;
    window_menu.append(&pages)?;
    window_menu.append(&manager)?;
    window_menu.append(&decisions)?;
    window_menu.append(&outbox)?;
    window_menu.append(&terminal)?;
  }
  Ok(menu)
}

fn nav_event_name(id: &str) -> Option<&'static str> {
  match id {
    NAV_BACK_ID => Some("menu://nav-back"),
    NAV_FORWARD_ID => Some("menu://nav-forward"),
    _ => None,
  }
}

pub fn on_menu_event<R: Runtime>(app: &AppHandle<R>, id: &str) {
  if id == CHECK_FOR_UPDATES_ID {
    tray::show_main(app);
    let _ = app.emit("menu://check-for-updates", ());
  }
  if id == TERMINAL_ID {
    crate::screens::show(app, crate::screens::Screen::Terminal);
  }
  match id {
    MANAGER_ID => crate::screens::show(app, crate::screens::Screen::Manager),
    DECISIONS_ID => crate::screens::show(app, crate::screens::Screen::Decisions),
    OUTBOX_ID => crate::screens::show(app, crate::screens::Screen::Outbox),
    TASKS_ID | PAGES_ID => {
      tray::show_main(app);
      let _ = app.emit_to("main", "rail://go", if id == TASKS_ID { "tasks" } else { "pages" });
    }
    TOGGLE_SIDEBAR_ID => {
      let _ = app.emit_to("main", "rail://toggle", ());
    }
    _ => {}
  }
  if let Some(event) = nav_event_name(id) {
    let focused = app
      .windows()
      .into_values()
      .find(|window| window.is_focused().unwrap_or(false));
    if let Some(window) = focused {
      let _ = app.emit_to(window.label(), event, ());
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn nav_ids_map_to_events() {
    assert_eq!(nav_event_name(NAV_BACK_ID), Some("menu://nav-back"));
    assert_eq!(nav_event_name(NAV_FORWARD_ID), Some("menu://nav-forward"));
    assert_eq!(nav_event_name(CHECK_FOR_UPDATES_ID), None);
  }
}
