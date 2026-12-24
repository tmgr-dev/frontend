use core_foundation::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation::base::{CFRelease, CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::{CFData, CFDataRef};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting, NSWorkspace};
use objc2_foundation::{NSArray, NSData, NSString};
use std::ffi::c_void;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::{
  enter_with, is_promised_type, parse_input_source_lang, paste_with, undo_with, Board, FrontApp, InsertError, Keys, PasteItems,
  SizeBudget, System, UndoTracker,
};

const KEY_V: u16 = 9;
const KEY_Z: u16 = 6;
const KEY_RETURN: u16 = 36;
const HID_SYSTEM_STATE: i32 = 1;
const MODIFIER_MASK: u64 = 0x0002_0000 | 0x0004_0000 | 0x0008_0000 | 0x0010_0000;
const PLAIN_TEXT: &str = "public.utf8-plain-text";
const TRANSIENT: &str = "org.nspasteboard.TransientType";
const CONCEALED: &str = "org.nspasteboard.ConcealedType";
const BROWSER_URL_TIMEOUT: Duration = Duration::from_millis(200);
const BROWSER_URL_POLL: Duration = Duration::from_millis(10);

type AxError = i32;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
  fn AXIsProcessTrusted() -> bool;
  fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
  fn AXUIElementCreateSystemWide() -> CFTypeRef;
  fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
  fn AXUIElementCopyAttributeValue(element: CFTypeRef, attribute: CFStringRef, value: *mut CFTypeRef) -> AxError;
  fn AXUIElementPerformAction(element: CFTypeRef, action: CFStringRef) -> AxError;
  fn CGPreflightPostEventAccess() -> bool;
  fn CGRequestPostEventAccess() -> bool;
  fn CGEventSourceFlagsState(state_id: i32) -> u64;
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
  fn IsSecureEventInputEnabled() -> bool;
  fn TISCopyCurrentKeyboardInputSource() -> CFTypeRef;
  fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> CFTypeRef;
  fn TISGetInputSourceProperty(source: CFTypeRef, key: CFStringRef) -> CFTypeRef;
  static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
  static kTISPropertyInputSourceLanguages: CFStringRef;
  static kTISPropertyInputSourceID: CFStringRef;
  fn UCKeyTranslate(
    layout: *const c_void,
    virtual_key_code: u16,
    key_action: u16,
    modifier_key_state: u32,
    keyboard_type: u32,
    key_translate_options: u32,
    dead_key_state: *mut u32,
    max_length: usize,
    actual_length: *mut usize,
    unicode_string: *mut u16,
  ) -> i32;
  fn LMGetKbdType() -> u8;
}

pub fn accessibility_trusted() -> bool {
  unsafe { AXIsProcessTrusted() && CGPreflightPostEventAccess() }
}

pub fn request_accessibility() -> bool {
  let key = CFString::from_static_string("AXTrustedCheckOptionPrompt");
  let options = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
  unsafe {
    AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef());
    CGRequestPostEventAccess();
  }
  accessibility_trusted()
}

pub fn frontmost() -> Option<FrontApp> {
  let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
  Some(FrontApp {
    pid: app.processIdentifier(),
    bundle_id: app.bundleIdentifier().map(|b| b.to_string()).unwrap_or_default(),
    app_name: app.localizedName().map(|n| n.to_string()).unwrap_or_default(),
  })
}

fn browser_applescript(bundle_id: &str, app_name: &str) -> Option<&'static str> {
  let bid = bundle_id.trim().to_ascii_lowercase();
  let name = app_name.trim().to_ascii_lowercase();
  if bid == "com.apple.safari" || name == "safari" {
    return Some(r#"tell application "Safari" to get URL of front document"#);
  }
  if bid == "com.google.chrome" || name == "google chrome" {
    return Some(r#"tell application "Google Chrome" to get URL of active tab of front window"#);
  }
  if bid == "company.thebrowser.browser" || name == "arc" {
    return Some(r#"tell application "Arc" to get URL of active tab of front window"#);
  }
  if bid == "com.brave.browser" || name == "brave browser" {
    return Some(r#"tell application "Brave Browser" to get URL of active tab of front window"#);
  }
  if bid == "com.microsoft.edgemac" || name == "microsoft edge" {
    return Some(r#"tell application "Microsoft Edge" to get URL of active tab of front window"#);
  }
  if bid == "org.chromium.chromium" || name == "chromium" {
    return Some(r#"tell application "Chromium" to get URL of active tab of front window"#);
  }
  if bid == "com.operasoftware.opera" || name == "opera" {
    return Some(r#"tell application "Opera" to get URL of active tab of front window"#);
  }
  if bid == "com.vivaldi.vivaldi" || name == "vivaldi" {
    return Some(r#"tell application "Vivaldi" to get URL of active tab of front window"#);
  }
  if bid == "company.thebrowser.dia" || name == "dia" {
    return Some(r#"tell application "Dia" to get URL of active tab of front window"#);
  }
  None
}

pub fn active_browser_url(front: &FrontApp) -> Option<String> {
  let script = browser_applescript(&front.bundle_id, &front.app_name)?;
  let mut child = Command::new("/usr/bin/osascript")
    .args(["-e", script])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .ok()?;
  let deadline = Instant::now() + BROWSER_URL_TIMEOUT;
  loop {
    match child.try_wait() {
      Ok(Some(status)) => {
        if !status.success() {
          return None;
        }
        let mut out = String::new();
        child.stdout.take()?.read_to_string(&mut out).ok()?;
        let trimmed = out.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
      }
      Ok(None) => {
        if Instant::now() >= deadline {
          let _ = child.kill();
          let _ = child.wait();
          return None;
        }
        std::thread::sleep(BROWSER_URL_POLL);
      }
      Err(_) => {
        let _ = child.kill();
        let _ = child.wait();
        return None;
      }
    }
  }
}

fn ax_attr(element: CFTypeRef, attribute: &str) -> Option<CFType> {
  let attr = CFString::new(attribute);
  let mut value: CFTypeRef = std::ptr::null();
  let err = unsafe { AXUIElementCopyAttributeValue(element, attr.as_concrete_TypeRef(), &mut value) };
  if err != 0 || value.is_null() {
    return None;
  }
  Some(unsafe { CFType::wrap_under_create_rule(value) })
}

fn ax_children(element: CFTypeRef) -> Vec<CFType> {
  let Some(raw) = ax_attr(element, "AXChildren") else {
    return Vec::new();
  };
  let arr = raw.as_CFTypeRef() as CFArrayRef;
  let count = unsafe { CFArrayGetCount(arr) };
  let mut out = Vec::with_capacity(count.max(0) as usize);
  for i in 0..count {
    let item = unsafe { CFArrayGetValueAtIndex(arr, i) } as CFTypeRef;
    if !item.is_null() {
      out.push(unsafe { CFType::wrap_under_get_rule(item) });
    }
  }
  out
}

fn ax_is_paste_item(item: CFTypeRef) -> bool {
  if ax_string(item, "AXMenuItemCmdChar").as_deref().is_some_and(|c| c.eq_ignore_ascii_case("v")) {
    let mods = ax_attr(item, "AXMenuItemCmdModifiers")
      .and_then(|v| v.downcast::<CFNumber>())
      .and_then(|n| n.to_i32())
      .unwrap_or(0);
    if mods == 0 {
      return true;
    }
  }
  if let Some(title) = ax_string(item, "AXTitle") {
    let lower = title.trim().to_ascii_lowercase();
    if lower == "paste" || lower == "вставить" {
      return true;
    }
  }
  false
}

fn ax_menu_paste(pid: i32) -> Result<(), String> {
  let app = unsafe {
    let raw = AXUIElementCreateApplication(pid);
    if raw.is_null() {
      return Err("AXUIElementCreateApplication failed".to_owned());
    }
    CFType::wrap_under_create_rule(raw)
  };
  let menu_bar = ax_attr(app.as_CFTypeRef(), "AXMenuBar").ok_or_else(|| "no AXMenuBar".to_owned())?;
  let press = CFString::from_static_string("AXPress");
  for bar_item in ax_children(menu_bar.as_CFTypeRef()) {
    let title = ax_string(bar_item.as_CFTypeRef(), "AXTitle").unwrap_or_default();
    let lower = title.trim().to_ascii_lowercase();
    let is_edit = lower == "edit" || lower == "правка" || lower == "bearbeiten" || lower == "édition" || lower == "edición";
    if !is_edit {
      continue;
    }
    for submenu in ax_children(bar_item.as_CFTypeRef()) {
      for item in ax_children(submenu.as_CFTypeRef()) {
        if ax_is_paste_item(item.as_CFTypeRef()) {
          let err = unsafe { AXUIElementPerformAction(item.as_CFTypeRef(), press.as_concrete_TypeRef()) };
          if err == 0 {
            return Ok(());
          }
          return Err(format!("AXPress Paste failed ({err})"));
        }
      }
    }
  }
  Err("Edit > Paste menu item not found".to_owned())
}

pub fn current_keyboard_layout_lang() -> Option<String> {
  unsafe {
    let source = TISCopyCurrentKeyboardInputSource();
    if source.is_null() {
      return None;
    }
    let source = CFType::wrap_under_create_rule(source);
    let langs = TISGetInputSourceProperty(source.as_CFTypeRef(), kTISPropertyInputSourceLanguages);
    if !langs.is_null() {
      let arr = langs as CFArrayRef;
      let count = CFArrayGetCount(arr);
      for i in 0..count {
        let item = CFArrayGetValueAtIndex(arr, i) as CFTypeRef;
        if item.is_null() {
          continue;
        }
        let val = CFType::wrap_under_get_rule(item);
        if let Some(s) = val.downcast::<CFString>() {
          if let Some(code) = parse_input_source_lang(&s.to_string()) {
            return Some(code);
          }
        }
      }
    }
    let id = TISGetInputSourceProperty(source.as_CFTypeRef(), kTISPropertyInputSourceID);
    if !id.is_null() {
      let val = CFType::wrap_under_get_rule(id);
      if let Some(s) = val.downcast::<CFString>() {
        return parse_input_source_lang(&s.to_string());
      }
    }
  }
  None
}

fn ax_string(element: CFTypeRef, attribute: &str) -> Option<String> {
  let attr = CFString::new(attribute);
  let mut value: CFTypeRef = std::ptr::null();
  let err = unsafe { AXUIElementCopyAttributeValue(element, attr.as_concrete_TypeRef(), &mut value) };
  if err != 0 || value.is_null() {
    return None;
  }
  let value = unsafe { CFType::wrap_under_create_rule(value) };
  value.downcast::<CFString>().map(|s| s.to_string())
}

fn ax_focused_element() -> Option<CFType> {
  unsafe {
    let system = AXUIElementCreateSystemWide();
    if system.is_null() {
      return None;
    }
    let attr = CFString::from_static_string("AXFocusedUIElement");
    let mut focused: CFTypeRef = std::ptr::null();
    let err = AXUIElementCopyAttributeValue(system, attr.as_concrete_TypeRef(), &mut focused);
    CFRelease(system);
    if err != 0 || focused.is_null() {
      return None;
    }
    Some(CFType::wrap_under_create_rule(focused))
  }
}

pub fn focused_element_is_secure() -> bool {
  let Some(focused) = ax_focused_element() else {
    return false;
  };
  let element = focused.as_CFTypeRef();
  ax_string(element, "AXRole").as_deref() == Some("AXTextField")
    && ax_string(element, "AXSubrole").as_deref() == Some("AXSecureTextField")
}

pub fn selected_text() -> Option<String> {
  if !accessibility_trusted() {
    return None;
  }
  if (unsafe { IsSecureEventInputEnabled() }) || focused_element_is_secure() {
    return None;
  }
  let focused = ax_focused_element()?;
  let text = ax_string(focused.as_CFTypeRef(), "AXSelectedText")?;
  if text.trim().is_empty() {
    return None;
  }
  Some(text.chars().take(super::MAX_CHARS).collect())
}

struct MacSystem;

impl System for MacSystem {
  fn trusted(&self) -> bool {
    accessibility_trusted()
  }

  fn secure_input(&self) -> bool {
    (unsafe { IsSecureEventInputEnabled() }) || focused_element_is_secure()
  }

  fn frontmost(&self) -> Option<FrontApp> {
    frontmost()
  }

  fn sleep(&mut self, d: Duration) {
    std::thread::sleep(d);
  }
}

fn on_main_thread() -> bool {
  unsafe { libc::pthread_main_np() == 1 }
}

fn resolve_key_code(ch: u16) -> Option<u16> {
  unsafe {
    let source = TISCopyCurrentASCIICapableKeyboardLayoutInputSource();
    if source.is_null() {
      return None;
    }
    let source = CFType::wrap_under_create_rule(source);
    let data = TISGetInputSourceProperty(source.as_CFTypeRef(), kTISPropertyUnicodeKeyLayoutData);
    if data.is_null() {
      return None;
    }
    let data = CFData::wrap_under_get_rule(data as CFDataRef);
    let layout = data.bytes().as_ptr() as *const c_void;
    let kbd = LMGetKbdType() as u32;
    for code in 0u16..128 {
      let mut dead = 0u32;
      let mut len = 0usize;
      let mut buf = [0u16; 4];
      let status = UCKeyTranslate(layout, code, 0, 0, kbd, 1, &mut dead, buf.len(), &mut len, buf.as_mut_ptr());
      if status == 0 && len == 1 && buf[0] == ch {
        return Some(code);
      }
    }
  }
  None
}

fn cached_key_code(cell: &'static OnceLock<u16>, ch: char, fallback: u16) -> u16 {
  if let Some(code) = cell.get() {
    return *code;
  }
  if !on_main_thread() {
    return fallback;
  }
  *cell.get_or_init(|| resolve_key_code(ch as u16).unwrap_or(fallback))
}

pub fn v_key_code() -> u16 {
  static CELL: OnceLock<u16> = OnceLock::new();
  cached_key_code(&CELL, 'v', KEY_V)
}

fn z_key_code() -> u16 {
  static CELL: OnceLock<u16> = OnceLock::new();
  cached_key_code(&CELL, 'z', KEY_Z)
}

struct MacKeys {
  source: CGEventSource,
}

impl MacKeys {
  fn new() -> Result<Self, InsertError> {
    CGEventSource::new(CGEventSourceStateID::Private)
      .map(|source| Self { source })
      .map_err(|_| InsertError::Event("event source".into()))
  }

  fn tap(&self, code: u16, flags: CGEventFlags) -> Result<(), String> {
    for down in [true, false] {
      let event = CGEvent::new_keyboard_event(self.source.clone(), code, down).map_err(|_| "keyboard event".to_string())?;
      event.set_flags(flags);
      event.post(CGEventTapLocation::HID);
    }
    Ok(())
  }
}

impl Keys for MacKeys {
  fn wait_modifiers_clear(&mut self, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
      if unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) } & MODIFIER_MASK == 0 {
        return true;
      }
      if Instant::now() >= deadline {
        return false;
      }
      std::thread::sleep(Duration::from_millis(10));
    }
  }

  fn post_cmd_v(&mut self) -> Result<(), String> {
    self.tap(v_key_code(), CGEventFlags::CGEventFlagCommand)
  }

  fn post_ax_paste(&mut self, pid: i32) -> Result<(), String> {
    ax_menu_paste(pid)
  }

  fn post_return(&mut self) -> Result<(), String> {
    self.tap(KEY_RETURN, CGEventFlags::CGEventFlagNull)
  }

  fn post_cmd_z(&mut self) -> Result<(), String> {
    self.tap(z_key_code(), CGEventFlags::CGEventFlagCommand)
  }
}

struct MacBoard {
  pb: Retained<NSPasteboard>,
}

impl MacBoard {
  fn new() -> Self {
    Self {
      pb: NSPasteboard::generalPasteboard(),
    }
  }
}

impl Board for MacBoard {
  type Snap = PasteItems;

  fn snapshot(&mut self) -> Result<PasteItems, String> {
    let mut budget = SizeBudget::new();
    let mut out: PasteItems = Vec::new();
    let Some(items) = self.pb.pasteboardItems() else {
      return Ok(out);
    };
    for item in items.iter() {
      let mut kept = Vec::new();
      for ty in item.types().iter() {
        let name = ty.to_string();
        if is_promised_type(&name) {
          continue;
        }
        let Some(data) = item.dataForType(&ty) else {
          continue;
        };
        let bytes = data.to_vec();
        if budget.take(bytes.len()) {
          kept.push((name, bytes));
        }
      }
      out.push(kept);
    }
    Ok(out)
  }

  fn write_transient(&mut self, text: &str) -> Result<i64, String> {
    self.pb.clearContents();
    let ok = self
      .pb
      .setString_forType(&NSString::from_str(text), &NSString::from_str(PLAIN_TEXT));
    if !ok {
      return Err("setString failed".into());
    }
    for marker in [TRANSIENT, CONCEALED] {
      self.pb.setString_forType(&NSString::from_str(""), &NSString::from_str(marker));
    }
    Ok(self.pb.changeCount() as i64)
  }

  fn change_count(&self) -> i64 {
    self.pb.changeCount() as i64
  }

  fn restore(&mut self, snap: &PasteItems) {
    self.pb.clearContents();
    let items: Vec<Retained<NSPasteboardItem>> = snap
      .iter()
      .filter(|types| !types.is_empty())
      .map(|types| {
        let item = NSPasteboardItem::new();
        for (name, bytes) in types {
          item.setData_forType(&NSData::with_bytes(bytes), &NSString::from_str(name));
        }
        item
      })
      .collect();
    if items.is_empty() {
      return;
    }
    let writers: Vec<&ProtocolObject<dyn NSPasteboardWriting>> = items.iter().map(|i| ProtocolObject::from_ref(&**i)).collect();
    self.pb.writeObjects(&NSArray::from_slice(&writers));
  }
}

static TRACKER: std::sync::LazyLock<UndoTracker> = std::sync::LazyLock::new(UndoTracker::default);

pub fn paste_text(text: &str, expect_pid: i32, blocked: &[String]) -> Result<(), InsertError> {
  let mut keys = MacKeys::new()?;
  paste_with(&mut MacBoard::new(), &mut keys, &mut MacSystem, &TRACKER, text, expect_pid, blocked)
}

pub fn press_enter(expect_pid: i32, blocked: &[String]) -> Result<(), InsertError> {
  let mut keys = MacKeys::new()?;
  enter_with(&mut keys, &MacSystem, expect_pid, blocked)
}

pub fn undo_paste(expect_pid: i32) -> Result<(), InsertError> {
  let mut keys = MacKeys::new()?;
  undo_with(&mut keys, &MacSystem, &TRACKER, expect_pid, Instant::now())
}
