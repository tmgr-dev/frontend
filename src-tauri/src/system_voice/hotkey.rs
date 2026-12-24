use std::str::FromStr;
use std::sync::mpsc::Sender;

use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
  Pressed,
  Released,
  LockHandsFree,
  Cancel,
  RetryLast,
  ActionPressed,
  ActionReleased,
}

const RESERVED: &[(Modifiers, Code)] = &[
  (Modifiers::SUPER, Code::Space),
  (Modifiers::SUPER, Code::Tab),
  (Modifiers::CONTROL, Code::Space),
  (Modifiers::SUPER.union(Modifiers::ALT), Code::Space),
  (Modifiers::SUPER.union(Modifiers::CONTROL), Code::Space),
  (Modifiers::CONTROL.union(Modifiers::ALT), Code::Space),
  (Modifiers::SUPER.union(Modifiers::SHIFT), Code::Tab),
  (Modifiers::SUPER.union(Modifiers::CONTROL), Code::KeyQ),
  (Modifiers::SUPER, Code::KeyQ),
  (Modifiers::SUPER, Code::KeyW),
  (Modifiers::SUPER, Code::KeyH),
  (Modifiers::SUPER, Code::KeyM),
  (Modifiers::SUPER, Code::KeyC),
  (Modifiers::SUPER, Code::KeyV),
  (Modifiers::SUPER, Code::KeyX),
  (Modifiers::SUPER, Code::KeyZ),
  (Modifiers::SUPER, Code::KeyA),
  (Modifiers::SUPER.union(Modifiers::SHIFT), Code::Digit3),
  (Modifiers::SUPER.union(Modifiers::SHIFT), Code::Digit4),
  (Modifiers::SUPER.union(Modifiers::SHIFT), Code::Digit5),
];

pub fn validate(accelerator: &str) -> Result<Shortcut, String> {
  let shortcut = Shortcut::from_str(accelerator.trim()).map_err(|e| format!("Invalid hotkey: {e}"))?;
  if !shortcut.mods.intersects(Modifiers::SUPER | Modifiers::CONTROL) {
    return Err("The hotkey must include Command or Control".to_owned());
  }
  if RESERVED.iter().any(|&(mods, key)| shortcut.mods == mods && shortcut.key == key) {
    return Err("This combination is reserved by macOS, choose another hotkey".to_owned());
  }
  Ok(shortcut)
}

pub fn hotkeys_collide(first: &str, second: &str) -> bool {
  match (Shortcut::from_str(first.trim()), Shortcut::from_str(second.trim())) {
    (Ok(a), Ok(b)) => a == b,
    _ => false,
  }
}

pub fn register_with<R: Runtime>(
  app: &AppHandle<R>,
  shortcut: Shortcut,
  tx: Sender<HotkeyEvent>,
  pressed: HotkeyEvent,
  released: HotkeyEvent,
) -> Result<(), String> {
  app
    .global_shortcut()
    .on_shortcut(shortcut, move |_, _, event| {
      let kind = match event.state() {
        ShortcutState::Pressed => pressed,
        ShortcutState::Released => released,
      };
      let _ = tx.send(kind);
    })
    .map_err(|e| format!("Hotkey unavailable: {e}"))
}

pub fn register<R: Runtime>(app: &AppHandle<R>, shortcut: Shortcut, tx: Sender<HotkeyEvent>) -> Result<(), String> {
  register_with(app, shortcut, tx, HotkeyEvent::Pressed, HotkeyEvent::Released)
}

pub fn unregister<R: Runtime>(app: &AppHandle<R>, shortcut: Shortcut) {
  let _ = app.global_shortcut().unregister(shortcut);
}

pub fn register_session_keys<R: Runtime>(app: &AppHandle<R>, tx: Sender<HotkeyEvent>, enable_space_lock: bool) -> Vec<Shortcut> {
  let mut registered = Vec::new();
  let esc = Shortcut::new(None, Code::Escape);
  let tx_cancel = tx.clone();
  if app
    .global_shortcut()
    .on_shortcut(esc, move |_, _, event| {
      if event.state() == ShortcutState::Pressed {
        let _ = tx_cancel.send(HotkeyEvent::Cancel);
      }
    })
    .is_ok()
  {
    registered.push(esc);
  }
  if enable_space_lock {
    let space = Shortcut::new(None, Code::Space);
    if app
      .global_shortcut()
      .on_shortcut(space, move |_, _, event| {
        if event.state() == ShortcutState::Pressed {
          let _ = tx.send(HotkeyEvent::LockHandsFree);
        }
      })
      .is_ok()
    {
      registered.push(space);
    }
  }
  registered
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn accepts_modifier_combinations_with_command_or_control() {
    for ok in ["Control+Shift+Space", "Command+Shift+V", "Control+Alt+Shift+F5", "Command+Alt+K", "Control+Shift+Digit1"] {
      assert!(validate(ok).is_ok(), "{ok}: {:?}", validate(ok));
    }
  }

  #[test]
  fn rejects_option_only_shift_only_and_bare_keys() {
    for bad in ["Alt+Space", "Shift+Space", "Alt+Shift+Space", "Space", "F5"] {
      assert!(validate(bad).unwrap_err().contains("Command or Control"), "{bad}");
    }
  }

  #[test]
  fn rejects_combinations_taken_by_the_system() {
    for taken in [
      "Control+Alt+Space",
      "Command+Space",
      "Control+Command+Space",
      "Command+Alt+Space",
      "Command+Tab",
      "Control+Space",
      "Command+Shift+4",
      "Command+Q",
      "Option+Control+Space",
    ] {
      assert!(validate(taken).unwrap_err().contains("reserved"), "{taken}");
    }
  }

  #[test]
  fn rejects_garbage() {
    for bad in ["", "Control+", "Control+Shift+Space+K", "Control+Bogus"] {
      assert!(validate(bad).unwrap_err().starts_with("Invalid hotkey"), "{bad}");
    }
  }

  #[test]
  fn the_default_hotkey_is_valid() {
    assert!(validate(super::super::types::DEFAULT_HOTKEY).is_ok());
  }

  #[test]
  fn the_default_action_hotkey_is_valid_and_distinct() {
    let default_action = super::super::types::DEFAULT_ACTION_HOTKEY;
    let default_dictation = super::super::types::DEFAULT_HOTKEY;
    assert!(validate(default_action).is_ok(), "{default_action}");
    assert!(!hotkeys_collide(default_dictation, default_action));
  }

  #[test]
  fn detects_hotkey_collisions_across_aliases_and_whitespace() {
    assert!(hotkeys_collide("Control+Shift+A", "  Control+Shift+A  "));
    assert!(hotkeys_collide("Control+Shift+A", "Ctrl+Shift+KeyA"));
    assert!(!hotkeys_collide("Control+Shift+Space", "Control+Shift+A"));
    assert!(!hotkeys_collide("invalid", "invalid"));
  }
}
