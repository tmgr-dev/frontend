#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub const LUMA_THUMB_W: usize = 32;
pub const LUMA_THUMB_H: usize = 18;
pub const LUMA_THUMB_LEN: usize = LUMA_THUMB_W * LUMA_THUMB_H;
const LUMA_DIFF_MAD_THRESHOLD: u64 = 4;

pub const DEFAULT_EXCLUDED_PATTERNS: &[&str] = &[
    "1password",
    "keychain access",
    "passwords",
    "bitwarden",
    "keepassxc",
    "auth",
    "banking",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenShareMode {
    #[default]
    Off,
    ShowMe,
    Do,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxElement {
    pub id: String,
    pub role: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl AxElement {
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaptureMetadata {
    pub revision: u64,
    pub target_pid: i32,
    pub display_width: f64,
    pub display_height: f64,
    pub image_width: u32,
    pub image_height: u32,
}

pub fn scale_image_point_to_display(x: f64, y: f64, meta: &CaptureMetadata) -> (f64, f64) {
    if meta.image_width == 0
        || meta.image_height == 0
        || meta.display_width <= 0.0
        || meta.display_height <= 0.0
    {
        return (x.max(0.0), y.max(0.0));
    }
    let max_x = (meta.display_width - 1.0).max(0.0);
    let max_y = (meta.display_height - 1.0).max(0.0);
    let sx = (x * meta.display_width / f64::from(meta.image_width)).clamp(0.0, max_x);
    let sy = (y * meta.display_height / f64::from(meta.image_height)).clamp(0.0, max_y);
    (sx, sy)
}

pub fn resolve_action_target(
    action: &str,
    has_element_id: bool,
    has_explicit_coords: bool,
    expected_rev: u64,
    last_capture: Option<CaptureMetadata>,
) -> Result<Option<i32>, String> {
    if action == "open_app" {
        return Ok(None);
    }
    let meta = last_capture.ok_or_else(|| "no_capture".to_owned())?;
    if meta.revision != expected_rev {
        return Err("stale_revision".to_owned());
    }
    let is_explicit_coord_click =
        matches!(action, "click" | "double_click") && !has_element_id && has_explicit_coords;
    if is_explicit_coord_click {
        return Ok(None);
    }
    if meta.target_pid <= 0 {
        return Err("no_capture".to_owned());
    }
    Ok(Some(meta.target_pid))
}

#[derive(Debug, Clone)]
pub struct AppExclusionPolicy {
    patterns: Vec<String>,
}

impl Default for AppExclusionPolicy {
    fn default() -> Self {
        Self {
            patterns: DEFAULT_EXCLUDED_PATTERNS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        }
    }
}

impl AppExclusionPolicy {
    #[allow(dead_code)]
    pub fn with_custom(extra: impl IntoIterator<Item = String>) -> Self {
        let mut policy = Self::default();
        for item in extra {
            policy.add_pattern(item);
        }
        policy
    }

    #[allow(dead_code)]
    pub fn add_pattern(&mut self, pattern: impl AsRef<str>) {
        let norm = pattern.as_ref().trim().to_lowercase();
        if !norm.is_empty() && !self.patterns.contains(&norm) {
            self.patterns.push(norm);
        }
    }

    pub fn is_excluded(&self, bundle_id: &str, app_name: &str, window_title: &str) -> bool {
        let b = bundle_id.to_lowercase();
        let a = app_name.to_lowercase();
        let w = window_title.to_lowercase();
        self.patterns.iter().any(|pat| {
            !pat.is_empty()
                && (b.contains(pat.as_str())
                    || a.contains(pat.as_str())
                    || w.contains(pat.as_str()))
        })
    }

    pub fn check_allowed(
        &self,
        bundle_id: &str,
        app_name: &str,
        window_title: &str,
    ) -> Result<(), String> {
        if self.is_excluded(bundle_id, app_name, window_title) {
            return Err("excluded_app".to_owned());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
struct GuardState {
    revision: u64,
    killed: bool,
    mode: ScreenShareMode,
}

pub struct RevisionGuard {
    state: Mutex<GuardState>,
}

impl Default for RevisionGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl RevisionGuard {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(GuardState {
                revision: 1,
                killed: false,
                mode: ScreenShareMode::Off,
            }),
        }
    }

    pub fn snapshot(&self) -> (ScreenShareMode, u64, bool) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (st.mode, st.revision, st.killed)
    }

    pub fn current_revision(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revision
    }

    pub fn is_killed(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).killed
    }

    pub fn mode(&self) -> ScreenShareMode {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).mode
    }

    pub fn set_mode(&self, next: ScreenShareMode) -> u64 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let prev = st.mode;
        st.mode = next;
        if next != ScreenShareMode::Off {
            st.killed = false;
        }
        if prev != next
            && (prev == ScreenShareMode::Do
                || next == ScreenShareMode::Do
                || next == ScreenShareMode::Off)
        {
            st.revision = st.revision.saturating_add(1);
        }
        st.revision
    }

    pub fn cancel(&self, min_rev: Option<u64>) -> u64 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.revision = match min_rev {
            Some(min) => st.revision.max(min).saturating_add(1),
            None => st.revision.saturating_add(1),
        };
        st.revision
    }

    pub fn kill(&self) -> u64 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.killed = true;
        st.mode = ScreenShareMode::Off;
        st.revision = st.revision.saturating_add(1);
        st.revision
    }

    pub fn validate_action(&self, action_revision: Option<u64>) -> Result<u64, String> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.killed {
            return Err("killed".to_owned());
        }
        if st.mode != ScreenShareMode::Do {
            return Err("mode_not_do".to_owned());
        }
        let Some(rev) = action_revision else {
            return Err("missing_revision".to_owned());
        };
        if rev != st.revision {
            return Err("stale_revision".to_owned());
        }
        Ok(st.revision)
    }

    pub fn is_still_valid(&self, expected_revision: u64) -> bool {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        !st.killed && st.mode == ScreenShareMode::Do && st.revision == expected_revision
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LocalFastAction {
    Click {
        element_id: String,
        label: String,
        x: f64,
        y: f64,
    },
    OpenApp {
        app_name: String,
    },
    Scroll {
        dy: i32,
    },
}

fn normalize_phrase(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_matches(|c: char| {
            matches!(
                c,
                '.' | ',' | '!' | '?' | ';' | ':' | '"' | '\'' | '«' | '»'
            )
        })
        .trim();
    trimmed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn has_multi_clause_conjunction(text: &str) -> bool {
    let padded = format!(" {text} ");
    [" and ", " then ", " и ", " потом ", " затем ", " а потом "]
        .iter()
        .any(|c| padded.contains(c))
}

fn strip_prefix_ci<'a>(text: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    for p in prefixes {
        if let Some(rest) = text.strip_prefix(p) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return Some(rest);
            }
        }
    }
    None
}

fn match_ax_element<'a>(needle: &str, elements: &'a [AxElement]) -> Option<&'a AxElement> {
    let target = normalize_phrase(needle);
    if target.is_empty() {
        return None;
    }

    let exact: Vec<&AxElement> = elements
        .iter()
        .filter(|el| normalize_phrase(&el.label) == target)
        .collect();
    if exact.len() == 1 {
        return Some(exact[0]);
    }
    if exact.len() > 1 {
        return None;
    }

    if target.chars().count() < 2 {
        return None;
    }

    let prefix_matches: Vec<&AxElement> = elements
        .iter()
        .filter(|el| {
            let lbl = normalize_phrase(&el.label);
            !lbl.is_empty()
                && (lbl.starts_with(&target) || lbl.split_whitespace().any(|w| w == target))
        })
        .collect();
    if prefix_matches.len() == 1 {
        return Some(prefix_matches[0]);
    }

    None
}

pub fn try_local_fast_path(transcript: &str, elements: &[AxElement]) -> Option<LocalFastAction> {
    let norm = normalize_phrase(transcript);
    if norm.is_empty() || norm.chars().count() > 80 || has_multi_clause_conjunction(&norm) {
        return None;
    }

    match norm.as_str() {
        "scroll down" | "проскролль вниз" | "прокрути вниз" | "листай вниз" | "скролл вниз" =>
        {
            return Some(LocalFastAction::Scroll { dy: -320 });
        }
        "scroll up" | "проскролль вверх" | "прокрути вверх" | "листай вверх" | "скролл вверх" =>
        {
            return Some(LocalFastAction::Scroll { dy: 320 });
        }
        _ => {}
    }

    if let Some(rest) = strip_prefix_ci(
        &norm,
        &[
            "click on the ",
            "click the ",
            "click on ",
            "click ",
            "tap on ",
            "tap ",
            "press ",
            "нажми на кнопку ",
            "нажми кнопку ",
            "нажми на ",
            "нажми ",
            "кликни по ",
            "кликни на ",
            "кликни ",
        ],
    ) {
        let target = rest
            .strip_suffix(" button")
            .or_else(|| rest.strip_suffix(" кнопку"))
            .unwrap_or(rest)
            .trim();
        if let Some(el) = match_ax_element(target, elements) {
            let (cx, cy) = el.center();
            return Some(LocalFastAction::Click {
                element_id: el.id.clone(),
                label: el.label.clone(),
                x: cx,
                y: cy,
            });
        }
        return None;
    }

    if let Some(rest) = strip_prefix_ci(
        &norm,
        &[
            "open app ",
            "open the ",
            "open ",
            "launch ",
            "открой приложение ",
            "открой ",
            "запусти приложение ",
            "запусти ",
        ],
    ) {
        let app = rest
            .strip_suffix(" app")
            .or_else(|| rest.strip_suffix(" application"))
            .unwrap_or(rest)
            .trim();
        if !app.is_empty() && app.chars().count() <= 48 && app.split_whitespace().count() <= 4 {
            return Some(LocalFastAction::OpenApp {
                app_name: app.to_owned(),
            });
        }
    }

    None
}

pub fn downsample_rgba_to_luma(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    if width == 0 || height == 0 || rgba.len() < width.saturating_mul(height).saturating_mul(4) {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(LUMA_THUMB_LEN);
    for ty in 0..LUMA_THUMB_H {
        let sy = (ty * height) / LUMA_THUMB_H;
        let row_offset = sy * width * 4;
        for tx in 0..LUMA_THUMB_W {
            let sx = (tx * width) / LUMA_THUMB_W;
            let idx = row_offset + sx * 4;
            let r = u32::from(rgba[idx]);
            let g = u32::from(rgba[idx + 1]);
            let b = u32::from(rgba[idx + 2]);
            let y = ((77 * r + 150 * g + 29 * b) >> 8) as u8;
            out.push(y);
        }
    }
    out
}

pub fn compute_frame_diff(prev_luma: &[u8], next_luma: &[u8]) -> bool {
    if prev_luma.is_empty() && next_luma.is_empty() {
        return false;
    }
    if prev_luma.len() != next_luma.len() {
        return true;
    }
    let total_diff: u64 = prev_luma
        .iter()
        .zip(next_luma.iter())
        .map(|(&a, &b)| u64::from(a.abs_diff(b)))
        .sum();
    total_diff >= LUMA_DIFF_MAD_THRESHOLD * (prev_luma.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_elements() -> Vec<AxElement> {
        vec![
            AxElement {
                id: "e1".into(),
                role: "AXButton".into(),
                label: "Save".into(),
                x: 100.0,
                y: 200.0,
                w: 80.0,
                h: 32.0,
            },
            AxElement {
                id: "e2".into(),
                role: "AXButton".into(),
                label: "Отправить".into(),
                x: 300.0,
                y: 400.0,
                w: 120.0,
                h: 36.0,
            },
            AxElement {
                id: "e3".into(),
                role: "AXButton".into(),
                label: "Cancel".into(),
                x: 10.0,
                y: 20.0,
                w: 60.0,
                h: 24.0,
            },
            AxElement {
                id: "e4".into(),
                role: "AXButton".into(),
                label: "Open File".into(),
                x: 40.0,
                y: 50.0,
                w: 90.0,
                h: 30.0,
            },
            AxElement {
                id: "e5".into(),
                role: "AXButton".into(),
                label: "Open Folder".into(),
                x: 140.0,
                y: 50.0,
                w: 90.0,
                h: 30.0,
            },
        ]
    }

    #[test]
    fn exclusion_policy_blocks_sensitive_apps_case_insensitively() {
        let policy = AppExclusionPolicy::default();
        assert!(policy.is_excluded("com.agilebits.onepassword7", "1Password", "Vault"));
        assert!(policy.is_excluded("com.apple.keychainaccess", "Keychain Access", "login"));
        assert!(policy.is_excluded("com.apple.Passwords", "Passwords", "All Passwords"));
        assert!(policy.is_excluded("com.bitwarden.desktop", "Bitwarden", ""));
        assert!(policy.is_excluded("org.keepassxc.keepassxc", "KeePassXC", "db.kdbx"));
        assert!(policy.is_excluded("com.google.Chrome", "Chrome", "Two-Factor Auth Login"));
        assert!(policy.is_excluded("com.apple.Safari", "Safari", "Online Banking — Balance"));

        assert_eq!(
            policy.check_allowed("com.agilebits.onepassword7", "1Password", ""),
            Err("excluded_app".to_owned())
        );
        assert!(policy
            .check_allowed("com.apple.dt.Xcode", "Xcode", "main.rs")
            .is_ok());
    }

    #[test]
    fn exclusion_policy_supports_custom_patterns() {
        let mut policy = AppExclusionPolicy::with_custom(["Signal".into()]);
        policy.add_pattern("  Private Vault  ");
        assert!(policy.is_excluded("org.whispersystems.signal-desktop", "Signal", "Chat"));
        assert!(policy.is_excluded("com.example.app", "Notes", "My Private Vault"));
        assert!(!policy.is_excluded("com.example.app", "Notes", "Public Draft"));
    }

    #[test]
    fn revision_guard_enforces_exact_revision_mode_cancel_and_kill() {
        let guard = RevisionGuard::new();
        assert_eq!(guard.mode(), ScreenShareMode::Off);
        assert_eq!(
            guard.validate_action(Some(1)),
            Err("mode_not_do".to_owned())
        );

        let r1 = guard.set_mode(ScreenShareMode::ShowMe);
        assert_eq!(
            guard.validate_action(Some(r1)),
            Err("mode_not_do".to_owned())
        );

        let r2 = guard.set_mode(ScreenShareMode::Do);
        assert!(r2 > r1, "entering Do mode must increment revision");
        assert_eq!(
            guard.validate_action(None),
            Err("missing_revision".to_owned())
        );
        assert_eq!(
            guard.validate_action(Some(r2 + 1)),
            Err("stale_revision".to_owned())
        );
        assert_eq!(guard.validate_action(Some(r2)), Ok(r2));
        assert!(guard.is_still_valid(r2));

        let r3 = guard.cancel(Some(r2));
        assert!(r3 > r2);
        assert_eq!(
            guard.validate_action(Some(r2)),
            Err("stale_revision".to_owned())
        );
        assert_eq!(
            guard.validate_action(Some(r3 + 5)),
            Err("stale_revision".to_owned())
        );
        assert!(!guard.is_still_valid(r2));
        assert_eq!(guard.validate_action(Some(r3)), Ok(r3));

        let r4 = guard.kill();
        assert!(r4 > r3);
        assert!(guard.is_killed());
        assert_eq!(guard.mode(), ScreenShareMode::Off);
        assert_eq!(guard.validate_action(Some(r4)), Err("killed".to_owned()));
        assert!(!guard.is_still_valid(r4));

        let r5 = guard.set_mode(ScreenShareMode::Do);
        assert!(!guard.is_killed());
        assert_eq!(guard.validate_action(Some(r5)), Ok(r5));
    }

    #[test]
    fn scale_image_point_maps_resized_coords_into_logical_display_bounds() {
        let meta = CaptureMetadata {
            revision: 2,
            target_pid: 42,
            display_width: 1920.0,
            display_height: 1080.0,
            image_width: 1280,
            image_height: 720,
        };
        assert_eq!(
            scale_image_point_to_display(640.0, 360.0, &meta),
            (960.0, 540.0)
        );
        assert_eq!(scale_image_point_to_display(-10.0, -5.0, &meta), (0.0, 0.0));
        assert_eq!(
            scale_image_point_to_display(5000.0, 5000.0, &meta),
            (1919.0, 1079.0)
        );
    }

    #[test]
    fn fast_path_matches_english_and_russian_commands() {
        let els = sample_elements();

        assert_eq!(
            try_local_fast_path("Click Save!", &els),
            Some(LocalFastAction::Click {
                element_id: "e1".into(),
                label: "Save".into(),
                x: 140.0,
                y: 216.0,
            })
        );
        assert_eq!(
            try_local_fast_path("Нажми на кнопку Отправить.", &els),
            Some(LocalFastAction::Click {
                element_id: "e2".into(),
                label: "Отправить".into(),
                x: 360.0,
                y: 418.0,
            })
        );
        assert_eq!(
            try_local_fast_path("Open Safari", &els),
            Some(LocalFastAction::OpenApp {
                app_name: "safari".into(),
            })
        );
        assert_eq!(
            try_local_fast_path("Открой Slack", &els),
            Some(LocalFastAction::OpenApp {
                app_name: "slack".into(),
            })
        );
        assert_eq!(
            try_local_fast_path("scroll down", &els),
            Some(LocalFastAction::Scroll { dy: -320 })
        );
        assert_eq!(
            try_local_fast_path("Проскролль вверх!", &els),
            Some(LocalFastAction::Scroll { dy: 320 })
        );
    }

    #[test]
    fn fast_path_rejects_ambiguous_or_complex_transcripts() {
        let els = sample_elements();
        assert_eq!(try_local_fast_path("click Open", &els), None);
        assert_eq!(
            try_local_fast_path("click Save and then Cancel", &els),
            None
        );
        assert_eq!(
            try_local_fast_path("открой Slack и напиши Пете", &els),
            None
        );
        assert_eq!(try_local_fast_path("click NonExistentButton", &els), None);
    }

    #[test]
    fn luma_diff_detects_real_change_and_ignores_minor_noise() {
        let base = vec![100u8; LUMA_THUMB_LEN];
        let same = vec![100u8; LUMA_THUMB_LEN];
        assert!(!compute_frame_diff(&base, &same));

        let slight_noise: Vec<u8> = base
            .iter()
            .enumerate()
            .map(|(i, &v)| if i % 4 == 0 { v + 2 } else { v })
            .collect();
        assert!(!compute_frame_diff(&base, &slight_noise));

        let changed = vec![120u8; LUMA_THUMB_LEN];
        assert!(compute_frame_diff(&base, &changed));
        assert!(!compute_frame_diff(&[], &[]));
        assert!(compute_frame_diff(&[], &changed));
    }

    #[test]
    fn downsample_rgba_produces_expected_luma_thumb() {
        let mut rgba = vec![0u8; 64 * 36 * 4];
        for px in rgba.as_chunks_mut::<4>().0 {
            px[0] = 200;
            px[1] = 200;
            px[2] = 200;
            px[3] = 255;
        }
        let thumb = downsample_rgba_to_luma(&rgba, 64, 36);
        assert_eq!(thumb.len(), LUMA_THUMB_LEN);
        assert!(thumb.iter().all(|&y| (198..=201).contains(&y)));
    }

    #[test]
    fn resolve_action_target_distinguishes_missing_stale_and_explicit_coord_clicks() {
        let meta = CaptureMetadata {
            revision: 3,
            target_pid: 4242,
            display_width: 1440.0,
            display_height: 900.0,
            image_width: 1280,
            image_height: 800,
        };

        assert_eq!(
            resolve_action_target("open_app", false, false, 3, None),
            Ok(None)
        );
        assert_eq!(
            resolve_action_target("click", false, true, 3, None),
            Err("no_capture".to_owned())
        );
        assert_eq!(
            resolve_action_target("click", false, true, 4, Some(meta)),
            Err("stale_revision".to_owned())
        );
        assert_eq!(
            resolve_action_target("click", false, true, 3, Some(meta)),
            Ok(None)
        );
        assert_eq!(
            resolve_action_target("double_click", false, true, 3, Some(meta)),
            Ok(None)
        );
        assert_eq!(
            resolve_action_target("click", true, true, 3, Some(meta)),
            Ok(Some(4242))
        );
        assert_eq!(
            resolve_action_target("type", false, false, 3, Some(meta)),
            Ok(Some(4242))
        );
        assert_eq!(
            resolve_action_target("key", false, false, 3, Some(meta)),
            Ok(Some(4242))
        );
        assert_eq!(
            resolve_action_target("scroll", false, false, 3, Some(meta)),
            Ok(Some(4242))
        );

        let zero_pid = CaptureMetadata {
            target_pid: 0,
            ..meta
        };
        assert_eq!(
            resolve_action_target("type", false, false, 3, Some(zero_pid)),
            Err("no_capture".to_owned())
        );
        assert_eq!(
            resolve_action_target("click", false, true, 3, Some(zero_pid)),
            Ok(None)
        );
    }
}
