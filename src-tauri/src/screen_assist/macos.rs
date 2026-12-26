use std::collections::VecDeque;
use std::ffi::c_void;
use std::process::Command;
use std::ptr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use core_foundation::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation::base::{CFGetTypeID, CFRelease, CFRetain, CFTypeRef, TCFType};
use core_foundation::data::{CFDataGetBytePtr, CFDataGetLength, CFMutableDataRef};
use core_foundation::dictionary::{CFDictionary, CFDictionaryGetValue, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringGetTypeID, CFStringRef};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use objc2_app_kit::NSWorkspace;

use super::policy::{
    compute_frame_diff, downsample_rgba_to_luma, resolve_action_target,
    scale_image_point_to_display, AppExclusionPolicy, AxElement, CaptureMetadata, RevisionGuard,
    ScreenShareMode,
};
use super::{ActionResult, CapturedFrame, ScreenActionRequest};

const MAX_CAPTURE_WIDTH: usize = 1280;
const MAX_JPEG_BYTES: usize = 180 * 1024;
const MAX_AX_ELEMENTS: usize = 80;
const MAX_AX_VISITED: usize = 400;
const MAX_AX_DEPTH: usize = 8;
const POST_ACTION_WAIT_MS: u64 = 180;
const K_AX_VALUE_CGPOINT: i32 = 1;
const K_AX_VALUE_CGSIZE: i32 = 2;
const K_VK_ESCAPE: u16 = 53;
// kCGWindowListOptionOnScreenOnly (1 << 0) | kCGWindowListExcludeDesktopElements (1 << 4)
const K_CG_WINDOW_LIST_VISIBLE: u32 = (1 << 0) | (1 << 4);

const INTERACTIVE_ROLES: &[&str] = &[
    "AXButton",
    "AXLink",
    "AXTextField",
    "AXMenuItem",
    "AXPopUpButton",
    "AXCheckBox",
    "AXTab",
    "AXTextArea",
    "AXComboBox",
    "AXRadioButton",
];

type AXUIElementRef = *const c_void;
type CGImageRef = *const c_void;
type CGColorSpaceRef = *const c_void;
type CGContextRef = *const c_void;
type CGImageDestinationRef = *const c_void;
type CGEventRefRaw = *mut c_void;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXValueGetValue(value: CFTypeRef, value_type: i32, value_ptr: *mut c_void) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGDisplayCreateImage(display: u32) -> CGImageRef;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
    fn CGImageGetWidth(image: CGImageRef) -> usize;
    fn CGImageGetHeight(image: CGImageRef) -> usize;
    fn CGImageRelease(image: CGImageRef);
    fn CGColorSpaceCreateDeviceRGB() -> CGColorSpaceRef;
    fn CGColorSpaceRelease(cs: CGColorSpaceRef);
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CGColorSpaceRef,
        bitmap_info: u32,
    ) -> CGContextRef;
    fn CGContextDrawImage(c: CGContextRef, rect: CGRect, image: CGImageRef);
    fn CGBitmapContextCreateImage(c: CGContextRef) -> CGImageRef;
    fn CGContextRelease(c: CGContextRef);
    fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
    fn CGEventCreateScrollWheelEvent(
        source: *const c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        wheel2: i32,
    ) -> CGEventRefRaw;
    fn CGEventPost(tap: u32, event: CGEventRefRaw);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataCreateMutable(allocator: *const c_void, capacity: isize) -> CFMutableDataRef;
}

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    fn CGImageDestinationCreateWithData(
        data: CFMutableDataRef,
        ty: CFStringRef,
        count: usize,
        options: CFDictionaryRef,
    ) -> CGImageDestinationRef;
    fn CGImageDestinationAddImage(
        idst: CGImageDestinationRef,
        image: CGImageRef,
        properties: CFDictionaryRef,
    );
    fn CGImageDestinationFinalize(idst: CGImageDestinationRef) -> bool;
}

struct OwnedCF(CFTypeRef);
impl Drop for OwnedCF {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

struct OwnedCGImage(CGImageRef);
impl Drop for OwnedCGImage {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CGImageRelease(self.0) };
        }
    }
}

struct OwnedCGColorSpace(CGColorSpaceRef);
impl Drop for OwnedCGColorSpace {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CGColorSpaceRelease(self.0) };
        }
    }
}

struct OwnedCGContext(CGContextRef);
impl Drop for OwnedCGContext {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CGContextRelease(self.0) };
        }
    }
}

struct FrontmostApp {
    pid: i32,
    app_name: String,
    bundle_id: String,
    window_title: String,
}

fn frontmost_app_info() -> FrontmostApp {
    let workspace = NSWorkspace::sharedWorkspace();
    let Some(app) = workspace.frontmostApplication() else {
        return FrontmostApp {
            pid: 0,
            app_name: String::new(),
            bundle_id: String::new(),
            window_title: String::new(),
        };
    };
    let pid = app.processIdentifier();
    let app_name = app
        .localizedName()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let bundle_id = app
        .bundleIdentifier()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let window_title = focused_window_title(pid).unwrap_or_default();
    FrontmostApp {
        pid,
        app_name,
        bundle_id,
        window_title,
    }
}

unsafe fn cf_type_to_string(val: CFTypeRef) -> Option<String> {
    if val.is_null() || CFGetTypeID(val) != CFStringGetTypeID() {
        return None;
    }
    let s = CFString::wrap_under_get_rule(val as CFStringRef).to_string();
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn check_visible_windows_allowed(policy: &AppExclusionPolicy) -> Result<(), String> {
    unsafe {
        let list = CGWindowListCopyWindowInfo(K_CG_WINDOW_LIST_VISIBLE, 0);
        if list.is_null() {
            return Ok(());
        }
        let _guard = OwnedCF(list.cast());
        let owner_key = CFString::new("kCGWindowOwnerName");
        let name_key = CFString::new("kCGWindowName");
        let count = CFArrayGetCount(list);
        for i in 0..count {
            let item = CFArrayGetValueAtIndex(list, i);
            if item.is_null() {
                continue;
            }
            let dict = item as CFDictionaryRef;
            let owner = cf_type_to_string(CFDictionaryGetValue(
                dict,
                owner_key.as_concrete_TypeRef().cast(),
            ))
            .unwrap_or_default();
            let title = cf_type_to_string(CFDictionaryGetValue(
                dict,
                name_key.as_concrete_TypeRef().cast(),
            ))
            .unwrap_or_default();
            policy.check_allowed("", &owner, &title)?;
        }
    }
    Ok(())
}

unsafe fn ax_copy_attr(element: AXUIElementRef, attr: &str) -> Option<CFTypeRef> {
    if element.is_null() {
        return None;
    }
    let key = CFString::new(attr);
    let mut value: CFTypeRef = ptr::null();
    let err = AXUIElementCopyAttributeValue(element, key.as_concrete_TypeRef(), &mut value);
    if err == 0 && !value.is_null() {
        Some(value)
    } else {
        None
    }
}

unsafe fn ax_string_attr(element: AXUIElementRef, attr: &str) -> Option<String> {
    let val = ax_copy_attr(element, attr)?;
    let _guard = OwnedCF(val);
    cf_type_to_string(val)
}

unsafe fn ax_point_attr(element: AXUIElementRef, attr: &str) -> Option<CGPoint> {
    let val = ax_copy_attr(element, attr)?;
    let _guard = OwnedCF(val);
    let mut pt = CGPoint::new(0.0, 0.0);
    let ok = AXValueGetValue(val, K_AX_VALUE_CGPOINT, (&mut pt as *mut CGPoint).cast());
    ok.then_some(pt)
}

unsafe fn ax_size_attr(element: AXUIElementRef, attr: &str) -> Option<CGSize> {
    let val = ax_copy_attr(element, attr)?;
    let _guard = OwnedCF(val);
    let mut sz = CGSize::new(0.0, 0.0);
    let ok = AXValueGetValue(val, K_AX_VALUE_CGSIZE, (&mut sz as *mut CGSize).cast());
    ok.then_some(sz)
}

fn focused_window_title(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    unsafe {
        if !AXIsProcessTrusted() {
            return None;
        }
        let app_el = AXUIElementCreateApplication(pid);
        if app_el.is_null() {
            return None;
        }
        let _app_guard = OwnedCF(app_el);
        ax_copy_attr(app_el, "AXFocusedWindow").and_then(|win| {
            let _win_guard = OwnedCF(win);
            ax_string_attr(win, "AXTitle")
        })
    }
}

fn collect_ax_elements(pid: i32) -> Vec<AxElement> {
    if pid <= 0 {
        return Vec::new();
    }
    unsafe {
        if !AXIsProcessTrusted() {
            return Vec::new();
        }
        let app_el = AXUIElementCreateApplication(pid);
        if app_el.is_null() {
            return Vec::new();
        }
        let root = ax_copy_attr(app_el, "AXFocusedWindow").unwrap_or_else(|| {
            CFRetain(app_el);
            app_el
        });
        CFRelease(app_el);

        let mut queue: VecDeque<(AXUIElementRef, usize)> = VecDeque::new();
        queue.push_back((root, 0));
        let mut visited = 0usize;
        let mut elements = Vec::new();

        while let Some((node, depth)) = queue.pop_front() {
            let _node_guard = OwnedCF(node);
            if visited >= MAX_AX_VISITED || elements.len() >= MAX_AX_ELEMENTS {
                continue;
            }
            visited += 1;

            if let Some(role) = ax_string_attr(node, "AXRole") {
                if INTERACTIVE_ROLES.contains(&role.as_str()) {
                    let label = ax_string_attr(node, "AXTitle")
                        .or_else(|| ax_string_attr(node, "AXDescription"))
                        .or_else(|| ax_string_attr(node, "AXValue"))
                        .or_else(|| ax_string_attr(node, "AXHelp"));
                    if let (Some(label), Some(pos), Some(size)) = (
                        label,
                        ax_point_attr(node, "AXPosition"),
                        ax_size_attr(node, "AXSize"),
                    ) {
                        if size.width > 1.0 && size.height > 1.0 {
                            elements.push(AxElement {
                                id: format!("e{}", elements.len() + 1),
                                role,
                                label: label.chars().take(80).collect(),
                                x: pos.x.round(),
                                y: pos.y.round(),
                                w: size.width.round(),
                                h: size.height.round(),
                            });
                        }
                    }
                }
            }

            if depth < MAX_AX_DEPTH && elements.len() < MAX_AX_ELEMENTS {
                if let Some(children_ref) = ax_copy_attr(node, "AXChildren") {
                    let _children_guard = OwnedCF(children_ref);
                    let arr = children_ref as CFArrayRef;
                    let count = CFArrayGetCount(arr);
                    for i in 0..count {
                        let child = CFArrayGetValueAtIndex(arr, i);
                        if !child.is_null() {
                            CFRetain(child);
                            queue.push_back((child, depth + 1));
                        }
                    }
                }
            }
        }

        while let Some((node, _)) = queue.pop_front() {
            CFRelease(node);
        }

        elements
    }
}

unsafe fn encode_cgimage_jpeg(image: CGImageRef, quality: f64) -> Option<Vec<u8>> {
    let data = CFDataCreateMutable(ptr::null(), 0);
    if data.is_null() {
        return None;
    }
    let _data_guard = OwnedCF(data.cast());

    let uti = CFString::new("public.jpeg");
    let dest = CGImageDestinationCreateWithData(data, uti.as_concrete_TypeRef(), 1, ptr::null());
    if dest.is_null() {
        return None;
    }
    let _dest_guard = OwnedCF(dest);

    let key = CFString::new("kCGImageDestinationLossyCompressionQuality");
    let val = CFNumber::from(quality);
    let props = CFDictionary::from_CFType_pairs(&[(key, val)]);
    CGImageDestinationAddImage(dest, image, props.as_concrete_TypeRef());
    if !CGImageDestinationFinalize(dest) {
        return None;
    }

    let len = CFDataGetLength(data as *const _);
    if len <= 0 {
        return None;
    }
    let bytes_ptr = CFDataGetBytePtr(data as *const _);
    if bytes_ptr.is_null() {
        return None;
    }
    Some(std::slice::from_raw_parts(bytes_ptr, len as usize).to_vec())
}

struct DisplayCapture {
    jpeg: Vec<u8>,
    width: u32,
    height: u32,
    display_width: f64,
    display_height: f64,
    luma: Vec<u8>,
}

fn capture_main_display(
    need_jpeg: bool,
    policy: Option<&AppExclusionPolicy>,
) -> Result<DisplayCapture, String> {
    if let Some(pol) = policy {
        check_visible_windows_allowed(pol)?;
    }
    unsafe {
        let display = CGMainDisplayID();
        let bounds = CGDisplayBounds(display);
        let raw_image = OwnedCGImage(CGDisplayCreateImage(display));
        if raw_image.0.is_null() {
            return Err("screen_capture_permission_required".to_owned());
        }
        if let Some(pol) = policy {
            check_visible_windows_allowed(pol)?;
        }

        let src_w = CGImageGetWidth(raw_image.0);
        let src_h = CGImageGetHeight(raw_image.0);
        if src_w == 0 || src_h == 0 {
            return Err("empty_screen_capture".to_owned());
        }

        let (dst_w, dst_h) = if src_w > MAX_CAPTURE_WIDTH {
            let scaled_h = (src_h.saturating_mul(MAX_CAPTURE_WIDTH) / src_w).max(1);
            (MAX_CAPTURE_WIDTH, scaled_h)
        } else {
            (src_w, src_h)
        };

        let color_space = OwnedCGColorSpace(CGColorSpaceCreateDeviceRGB());
        if color_space.0.is_null() {
            return Err("color_space_failed".to_owned());
        }

        let mut rgba = vec![0u8; dst_w * dst_h * 4];
        // kCGImageAlphaPremultipliedLast (1) | kCGBitmapByteOrder32Big (4 << 12)
        let bitmap_info: u32 = 1 | (4 << 12);
        let ctx = OwnedCGContext(CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            dst_w,
            dst_h,
            8,
            dst_w * 4,
            color_space.0,
            bitmap_info,
        ));
        if ctx.0.is_null() {
            return Err("bitmap_context_failed".to_owned());
        }

        let rect = CGRect::new(
            &CGPoint::new(0.0, 0.0),
            &CGSize::new(dst_w as f64, dst_h as f64),
        );
        CGContextDrawImage(ctx.0, rect, raw_image.0);

        let luma = downsample_rgba_to_luma(&rgba, dst_w, dst_h);

        let jpeg = if need_jpeg {
            let resized = OwnedCGImage(CGBitmapContextCreateImage(ctx.0));
            if resized.0.is_null() {
                return Err("resized_image_failed".to_owned());
            }
            let mut best: Option<Vec<u8>> = None;
            for quality in [0.76, 0.60, 0.45, 0.30] {
                if let Some(bytes) = encode_cgimage_jpeg(resized.0, quality) {
                    let fits = bytes.len() <= MAX_JPEG_BYTES;
                    best = Some(bytes);
                    if fits {
                        break;
                    }
                }
            }
            best.ok_or_else(|| "jpeg_encode_failed".to_owned())?
        } else {
            Vec::new()
        };

        let disp_w = if bounds.size.width > 0.0 {
            bounds.size.width
        } else {
            dst_w as f64
        };
        let disp_h = if bounds.size.height > 0.0 {
            bounds.size.height
        } else {
            dst_h as f64
        };
        Ok(DisplayCapture {
            jpeg,
            width: dst_w as u32,
            height: dst_h as u32,
            display_width: disp_w,
            display_height: disp_h,
            luma,
        })
    }
}

pub fn capture_frontmost_frame(
    policy: &AppExclusionPolicy,
) -> Result<(CapturedFrame, CaptureMetadata), String> {
    let front = frontmost_app_info();
    policy.check_allowed(&front.bundle_id, &front.app_name, &front.window_title)?;

    let cap = capture_main_display(true, Some(policy))?;
    let ax_elements = collect_ax_elements(front.pid);
    let data_b64 = base64::engine::general_purpose::STANDARD.encode(cap.jpeg);

    let meta = CaptureMetadata {
        revision: 0,
        target_pid: front.pid,
        display_width: cap.display_width,
        display_height: cap.display_height,
        image_width: cap.width,
        image_height: cap.height,
    };
    let frame = CapturedFrame {
        data_b64,
        width: cap.width,
        height: cap.height,
        app_name: front.app_name,
        window_title: front.window_title,
        luma_thumb: cap.luma,
        ax_elements,
    };
    Ok((frame, meta))
}

fn map_keycode(key: &str) -> Option<u16> {
    match key.trim().to_lowercase().as_str() {
        "a" => Some(0),
        "s" => Some(1),
        "d" => Some(2),
        "f" => Some(3),
        "h" => Some(4),
        "g" => Some(5),
        "z" => Some(6),
        "x" => Some(7),
        "c" => Some(8),
        "v" => Some(9),
        "b" => Some(11),
        "q" => Some(12),
        "w" => Some(13),
        "e" => Some(14),
        "r" => Some(15),
        "y" => Some(16),
        "t" => Some(17),
        "1" => Some(18),
        "2" => Some(19),
        "3" => Some(20),
        "4" => Some(21),
        "6" => Some(22),
        "5" => Some(23),
        "=" => Some(24),
        "9" => Some(25),
        "7" => Some(26),
        "-" => Some(27),
        "8" => Some(28),
        "0" => Some(29),
        "]" => Some(30),
        "o" => Some(31),
        "u" => Some(32),
        "[" => Some(33),
        "i" => Some(34),
        "p" => Some(35),
        "enter" | "return" => Some(36),
        "l" => Some(37),
        "j" => Some(38),
        "k" => Some(40),
        "n" => Some(45),
        "m" => Some(46),
        "tab" => Some(48),
        "space" => Some(49),
        "backspace" | "delete" => Some(51),
        "esc" | "escape" => Some(53),
        "left" | "arrowleft" => Some(123),
        "right" | "arrowright" => Some(124),
        "down" | "arrowdown" => Some(125),
        "up" | "arrowup" => Some(126),
        _ => None,
    }
}

fn modifier_flags(modifiers: Option<&[String]>) -> CGEventFlags {
    let mut flags = CGEventFlags::CGEventFlagNull;
    if let Some(mods) = modifiers {
        for m in mods {
            match m.trim().to_lowercase().as_str() {
                "cmd" | "command" | "meta" => flags |= CGEventFlags::CGEventFlagCommand,
                "shift" => flags |= CGEventFlags::CGEventFlagShift,
                "alt" | "opt" | "option" => flags |= CGEventFlags::CGEventFlagAlternate,
                "ctrl" | "control" => flags |= CGEventFlags::CGEventFlagControl,
                _ => {}
            }
        }
    }
    flags
}

fn verify_ready_to_post(
    guard: &RevisionGuard,
    expected_rev: u64,
    policy: &AppExclusionPolicy,
    required_target_pid: Option<i32>,
) -> Result<(), String> {
    if !guard.is_still_valid(expected_rev) {
        return Err("cancelled".to_owned());
    }
    let front = frontmost_app_info();
    policy.check_allowed(&front.bundle_id, &front.app_name, &front.window_title)?;
    if let Some(target_pid) = required_target_pid {
        if target_pid > 0 && front.pid != target_pid {
            return Err("target_changed".to_owned());
        }
    } else {
        check_visible_windows_allowed(policy)?;
    }
    Ok(())
}

fn post_mouse_click(
    x: f64,
    y: f64,
    double_click: bool,
    guard: &RevisionGuard,
    expected_rev: u64,
    policy: &AppExclusionPolicy,
    required_target_pid: Option<i32>,
) -> Result<(), String> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| "event_source_failed")?;
    let pt = CGPoint::new(x, y);
    let clicks = if double_click { 2 } else { 1 };
    for click_state in 1..=clicks {
        verify_ready_to_post(guard, expected_rev, policy, required_target_pid)?;
        let down = CGEvent::new_mouse_event(
            source.clone(),
            CGEventType::LeftMouseDown,
            pt,
            CGMouseButton::Left,
        )
        .map_err(|_| "mouse_down_failed")?;
        down.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, click_state);
        down.post(CGEventTapLocation::HID);

        let up = CGEvent::new_mouse_event(
            source.clone(),
            CGEventType::LeftMouseUp,
            pt,
            CGMouseButton::Left,
        )
        .map_err(|_| "mouse_up_failed")?;
        up.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, click_state);
        up.post(CGEventTapLocation::HID);
    }
    Ok(())
}

fn post_type_text(
    text: &str,
    guard: &RevisionGuard,
    expected_rev: u64,
    policy: &AppExclusionPolicy,
    required_target_pid: Option<i32>,
) -> Result<(), String> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| "event_source_failed")?;
    let chars: Vec<char> = text.chars().collect();
    for chunk in chars.chunks(16) {
        verify_ready_to_post(guard, expected_rev, policy, required_target_pid)?;
        let part: String = chunk.iter().collect();
        let down =
            CGEvent::new_keyboard_event(source.clone(), 0, true).map_err(|_| "key_event_failed")?;
        down.set_string(&part);
        down.post(CGEventTapLocation::HID);

        let up = CGEvent::new_keyboard_event(source.clone(), 0, false)
            .map_err(|_| "key_event_failed")?;
        up.post(CGEventTapLocation::HID);
    }
    Ok(())
}

fn post_key(
    key: &str,
    modifiers: Option<&[String]>,
    guard: &RevisionGuard,
    expected_rev: u64,
    policy: &AppExclusionPolicy,
    required_target_pid: Option<i32>,
) -> Result<(), String> {
    let code = map_keycode(key).ok_or_else(|| format!("unsupported_key:{key}"))?;
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| "event_source_failed")?;
    let flags = modifier_flags(modifiers);
    verify_ready_to_post(guard, expected_rev, policy, required_target_pid)?;
    for down in [true, false] {
        let ev = CGEvent::new_keyboard_event(source.clone(), code, down)
            .map_err(|_| "key_event_failed")?;
        if !flags.is_empty() {
            ev.set_flags(flags);
        }
        ev.post(CGEventTapLocation::HID);
    }
    Ok(())
}

fn post_scroll(
    dx: i32,
    dy: i32,
    guard: &RevisionGuard,
    expected_rev: u64,
    policy: &AppExclusionPolicy,
    required_target_pid: Option<i32>,
) -> Result<(), String> {
    verify_ready_to_post(guard, expected_rev, policy, required_target_pid)?;
    unsafe {
        // kCGScrollEventUnitPixel = 0, kCGHIDEventTap = 0
        let ev = CGEventCreateScrollWheelEvent(ptr::null(), 0, 2, dy, dx);
        if ev.is_null() {
            return Err("scroll_event_failed".to_owned());
        }
        let _ev_guard = OwnedCF(ev.cast());
        CGEventPost(0, ev);
    }
    Ok(())
}

pub fn execute_action(
    req: &ScreenActionRequest,
    guard: &RevisionGuard,
    policy: &AppExclusionPolicy,
    elements: &[AxElement],
    prev_luma: &[u8],
    last_capture: Option<CaptureMetadata>,
    action_lock: &Mutex<()>,
) -> ActionResult {
    let _serialized = action_lock.lock().unwrap_or_else(|e| e.into_inner());

    let expected_rev = match guard.validate_action(req.revision) {
        Ok(rev) => rev,
        Err(err) => {
            return ActionResult {
                ok: false,
                screen_changed: false,
                error: Some(err),
                revision: guard.current_revision(),
            };
        }
    };

    let front = frontmost_app_info();
    if let Err(err) = policy.check_allowed(&front.bundle_id, &front.app_name, &front.window_title) {
        return ActionResult {
            ok: false,
            screen_changed: false,
            error: Some(err),
            revision: guard.current_revision(),
        };
    }

    let required_target_pid = match resolve_action_target(
        &req.action,
        req.element_id.is_some(),
        req.x.is_some() && req.y.is_some(),
        expected_rev,
        last_capture,
    ) {
        Ok(pid) => pid,
        Err(err) => {
            return ActionResult {
                ok: false,
                screen_changed: false,
                error: Some(err),
                revision: expected_rev,
            };
        }
    };

    if let Err(err) = verify_ready_to_post(guard, expected_rev, policy, required_target_pid) {
        return ActionResult {
            ok: false,
            screen_changed: false,
            error: Some(err),
            revision: guard.current_revision(),
        };
    }

    let pre_luma = if prev_luma.is_empty() {
        match capture_main_display(false, Some(policy)) {
            Ok(c) => c.luma,
            Err(err) => {
                return ActionResult {
                    ok: false,
                    screen_changed: false,
                    error: Some(err),
                    revision: guard.current_revision(),
                };
            }
        }
    } else {
        prev_luma.to_vec()
    };

    let resolved_point = req
        .element_id
        .as_deref()
        .and_then(|id| {
            elements
                .iter()
                .find(|el| el.id == id)
                .map(AxElement::center)
        })
        .or_else(|| match (req.x, req.y) {
            (Some(x), Some(y)) => Some(match last_capture {
                Some(meta) => scale_image_point_to_display(x, y, &meta),
                None => (x.max(0.0), y.max(0.0)),
            }),
            _ => None,
        });

    let action_res = match req.action.as_str() {
        "click" => match resolved_point {
            Some((x, y)) => post_mouse_click(
                x,
                y,
                false,
                guard,
                expected_rev,
                policy,
                required_target_pid,
            ),
            None => Err("missing_coordinates".to_owned()),
        },
        "double_click" => match resolved_point {
            Some((x, y)) => {
                post_mouse_click(x, y, true, guard, expected_rev, policy, required_target_pid)
            }
            None => Err("missing_coordinates".to_owned()),
        },
        "type" => match req.text.as_deref() {
            Some(text) if !text.is_empty() => {
                post_type_text(text, guard, expected_rev, policy, required_target_pid)
            }
            _ => Err("missing_text".to_owned()),
        },
        "key" => match req.key.as_deref() {
            Some(k) if !k.is_empty() => post_key(
                k,
                req.modifiers.as_deref(),
                guard,
                expected_rev,
                policy,
                required_target_pid,
            ),
            _ => Err("missing_key".to_owned()),
        },
        "scroll" => post_scroll(
            req.dx.unwrap_or(0),
            req.dy.unwrap_or(-320),
            guard,
            expected_rev,
            policy,
            required_target_pid,
        ),
        "open_app" => match req.app_name.as_deref().map(str::trim) {
            Some(app) if !app.is_empty() => {
                if let Err(err) = policy.check_allowed("", app, "") {
                    Err(err)
                } else if !guard.is_still_valid(expected_rev) {
                    Err("cancelled".to_owned())
                } else {
                    Command::new("/usr/bin/open")
                        .arg("-a")
                        .arg(app)
                        .status()
                        .map_err(|e| format!("open_app_failed:{e}"))
                        .and_then(|s| {
                            if s.success() {
                                Ok(())
                            } else {
                                Err(format!("open_app_exit:{}", s.code().unwrap_or(-1)))
                            }
                        })
                }
            }
            _ => Err("missing_app_name".to_owned()),
        },
        other => Err(format!("unsupported_action:{other}")),
    };

    if let Err(err) = action_res {
        return ActionResult {
            ok: false,
            screen_changed: false,
            error: Some(err),
            revision: guard.current_revision(),
        };
    }

    let mut waited = 0u64;
    while waited < POST_ACTION_WAIT_MS {
        std::thread::sleep(Duration::from_millis(20));
        waited += 20;
        if !guard.is_still_valid(expected_rev) {
            return ActionResult {
                ok: false,
                screen_changed: false,
                error: Some("cancelled".to_owned()),
                revision: guard.current_revision(),
            };
        }
    }

    let post_luma = match capture_main_display(false, Some(policy)) {
        Ok(c) => c.luma,
        Err(err) if err == "excluded_app" => {
            return ActionResult {
                ok: false,
                screen_changed: false,
                error: Some(err),
                revision: guard.current_revision(),
            };
        }
        Err(_) => Vec::new(),
    };
    let screen_changed = compute_frame_diff(&pre_luma, &post_luma);

    ActionResult {
        ok: true,
        screen_changed,
        error: None,
        revision: guard.current_revision(),
    }
}

pub fn spawn_escape_kill_monitor(
    guard: Arc<RevisionGuard>,
    on_kill: Arc<dyn Fn(u64) + Send + Sync>,
) {
    std::thread::Builder::new()
        .name("screen-assist-esc-monitor".into())
        .spawn(move || {
            let mut was_pressed = false;
            loop {
                if guard.mode() == ScreenShareMode::Off {
                    was_pressed = false;
                    std::thread::sleep(Duration::from_millis(120));
                    continue;
                }
                // kCGEventSourceStateCombinedSessionState = 0
                let pressed = unsafe { CGEventSourceKeyState(0, K_VK_ESCAPE) };
                if pressed && !was_pressed {
                    let rev = guard.kill();
                    on_kill(rev);
                }
                was_pressed = pressed;
                std::thread::sleep(Duration::from_millis(25));
            }
        })
        .ok();
}

pub fn configure_overlay_window<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    let _ = window.set_content_protected(true);
    let _ = window.set_ignore_cursor_events(true);
    let _ = window.set_focusable(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click_req(revision: Option<u64>) -> ScreenActionRequest {
        ScreenActionRequest {
            action: "click".to_owned(),
            element_id: None,
            x: Some(120.0),
            y: Some(240.0),
            text: None,
            key: None,
            modifiers: None,
            dx: None,
            dy: None,
            app_name: None,
            revision,
        }
    }

    #[test]
    fn execute_action_returns_no_capture_instead_of_target_changed_when_capture_missing() {
        let guard = RevisionGuard::new();
        let rev = guard.set_mode(ScreenShareMode::Do);
        let policy = AppExclusionPolicy::with_custom(["__never_matches_test__".to_owned()]);
        let lock = Mutex::new(());

        let res = execute_action(
            &click_req(Some(rev)),
            &guard,
            &policy,
            &[],
            &[],
            None,
            &lock,
        );
        assert!(!res.ok);
        if res.error.as_deref() != Some("excluded_app") {
            assert_eq!(res.error.as_deref(), Some("no_capture"));
            assert_eq!(res.revision, rev);
        }
    }

    #[test]
    fn execute_action_strictly_blocks_after_esc_kill_and_in_non_do_mode() {
        let guard = RevisionGuard::new();
        let policy = AppExclusionPolicy::default();
        let lock = Mutex::new(());

        let show_rev = guard.set_mode(ScreenShareMode::ShowMe);
        let denied_mode = execute_action(
            &click_req(Some(show_rev)),
            &guard,
            &policy,
            &[],
            &[],
            None,
            &lock,
        );
        assert!(!denied_mode.ok);
        assert_eq!(denied_mode.error.as_deref(), Some("mode_not_do"));

        let do_rev = guard.set_mode(ScreenShareMode::Do);
        let kill_rev = guard.kill();
        assert!(kill_rev > do_rev);

        let denied_kill = execute_action(
            &click_req(Some(kill_rev)),
            &guard,
            &policy,
            &[],
            &[],
            None,
            &lock,
        );
        assert!(!denied_kill.ok);
        assert_eq!(denied_kill.error.as_deref(), Some("killed"));
    }

    #[test]
    fn execute_action_rejects_stale_capture_revision() {
        let guard = RevisionGuard::new();
        let rev = guard.set_mode(ScreenShareMode::Do);
        let policy = AppExclusionPolicy::default();
        let lock = Mutex::new(());
        let stale_meta = CaptureMetadata {
            revision: rev.saturating_sub(1),
            target_pid: 1234,
            display_width: 1440.0,
            display_height: 900.0,
            image_width: 1280,
            image_height: 800,
        };

        let res = execute_action(
            &click_req(Some(rev)),
            &guard,
            &policy,
            &[],
            &[],
            Some(stale_meta),
            &lock,
        );
        assert!(!res.ok);
        if res.error.as_deref() != Some("excluded_app") {
            assert_eq!(res.error.as_deref(), Some("stale_revision"));
        }
    }
}
