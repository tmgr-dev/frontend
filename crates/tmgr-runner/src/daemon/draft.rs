use super::*;
use sha2::{Digest, Sha256};
use std::ops::RangeInclusive;
use tmgr_ipc::chat::{limits::MAX_TERMINAL_DRAFT, valid_draft_fingerprint, TerminalDraft};

pub(super) const CLEAR_VERIFY_WAIT: Duration = Duration::from_millis(400);
pub(super) const CLEAR_VERIFY_STEP: Duration = Duration::from_millis(25);
const MAX_CLEARABLE_BOX_ROWS: usize = 8;

fn conflict(msg: &'static str) -> ApiErr {
    api(ErrorCode::Other("conflict".into()), msg)
}

pub(super) struct DraftActionOutcome {
    pub wrote: bool,
    pub result: Result<(), ApiErr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ExtractedDraft {
    pub draft: TerminalDraft,
    pub row_range: RangeInclusive<usize>,
}

struct Candidate {
    row_range: RangeInclusive<usize>,
    boxed: bool,
    has_open_rule: bool,
    has_close_rule: bool,
    unframed_clean_end: bool,
}

fn is_rule(line: &str) -> bool {
    let t = line.trim();
    t.chars().count() >= 20 && t.chars().all(|c| matches!(c, '─' | '━' | '═' | '╌'))
}

fn password_prompt() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?i)\b(password|passphrase)\b").unwrap())
}

fn is_unframed_footer(matcher: &Matcher, line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || is_rule(t) || matcher.idle_in(&[line.to_owned()]) {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    lower.contains("tab to queue")
        || lower.contains("esc to interrupt")
        || lower.contains("esc to cancel")
        || lower.contains("for shortcuts")
        || lower.contains("shift+tab to cycle")
        || lower.contains(" · /")
        || lower.contains(" · ~")
}

fn locate_candidate(matcher: &Matcher, lines: &[String]) -> Option<Candidate> {
    if lines.is_empty() {
        return None;
    }
    if let Some(close) = (1..lines.len()).rev().find(|&c| {
        is_rule(&lines[c])
            && lines[c.saturating_sub(PROMPT_ROWS)..c]
                .iter()
                .any(|l| is_rule(l))
    }) {
        let box_start = (close + 1).saturating_sub(PROMPT_ROWS);
        let box_slice = &lines[box_start..=close];
        if matcher.draft_in(box_slice) {
            let rel_start = (0..box_slice.len())
                .rev()
                .find(|&idx| matcher.draft_in(&box_slice[idx..=idx]))?;
            let start = box_start + rel_start;
            let open_rule = (box_start..start).rev().find(|&r| is_rule(&lines[r]));
            let end = close.saturating_sub(1);
            if start <= end {
                let mut trimmed_end = end;
                while trimmed_end > start && lines[trimmed_end].trim().is_empty() {
                    trimmed_end -= 1;
                }
                let has_open_rule = open_rule.is_some_and(|r| r + 1 == start);
                let has_close_rule = trimmed_end + 1 == close;
                return Some(Candidate {
                    row_range: start..=trimmed_end,
                    boxed: true,
                    has_open_rule,
                    has_close_rule,
                    unframed_clean_end: false,
                });
            }
        }
    }

    let bottom_start = lines.len().saturating_sub(PROMPT_ROWS);
    let bottom = &lines[bottom_start..];
    if !matcher.draft_in(bottom) {
        return None;
    }
    let rel_start = (0..bottom.len())
        .rev()
        .find(|&idx| matcher.draft_in(&bottom[idx..=idx]))?;
    let start = bottom_start + rel_start;
    let mut end = start;
    let mut clean_end = true;
    for r in (start + 1)..lines.len() {
        if is_unframed_footer(matcher, &lines[r]) {
            break;
        }
        if matcher.draft_in(&lines[r..=r]) {
            clean_end = false;
            break;
        }
        end = r;
    }
    if end + 1 < lines.len() && !is_unframed_footer(matcher, &lines[end + 1]) {
        clean_end = false;
    }
    Some(Candidate {
        row_range: start..=end,
        boxed: false,
        has_open_rule: false,
        has_close_rule: false,
        unframed_clean_end: clean_end,
    })
}

fn sanitize_draft_line(raw: &str, is_first: bool, boxed: bool) -> String {
    let base = if boxed {
        strip_paired_box(raw).unwrap_or(raw)
    } else {
        raw
    };
    let text = if is_first {
        strip_prompt_prefix(base)
    } else {
        base.trim_end()
    };
    text.chars()
        .map(|c| if c == '\u{a0}' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn has_collapsed_marker(text: &str) -> bool {
    text.contains("[Pasted text #") || text.contains("[Image #")
}

fn has_scroll_ellipsis(first_line: &str, last_line: &str) -> bool {
    first_line.trim_start().starts_with('…') || last_line.trim_end().ends_with('…')
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

fn draft_fingerprint(
    raw_rows: &[String],
    full_canonical: &str,
    truncated: bool,
    clearable: bool,
) -> String {
    let mut hasher = Sha256::new();
    for (idx, row) in raw_rows.iter().enumerate() {
        if idx > 0 {
            hasher.update(b"\n");
        }
        hasher.update(row.as_bytes());
    }
    hasher.update(b"\0");
    hasher.update(full_canonical.as_bytes());
    hasher.update(b"\0");
    hasher.update([u8::from(truncated)]);
    hasher.update(b"\0");
    hasher.update([u8::from(clearable)]);
    let digest = hasher.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn inspect_terminal_draft(
    matcher: &Matcher,
    agent: Option<permit::Agent>,
    kind: StateKind,
    mid_frame: bool,
    screen: &mut ScreenModel,
) -> Result<Option<ExtractedDraft>, &'static str> {
    let lines = screen.bottom_text_without_ghosts(usize::MAX);
    let (_rows_count, cols, _scroll_max, rows, wrapped) = screen.text_lines(None);
    let bottom = bottom_rows(&lines);

    let blocked_rule = matcher
        .check(bottom)
        .is_some_and(|(rule, _)| rule.starts_with("blocked"));
    if kind == StateKind::Blocked
        || blocked_rule
        || agent.is_some_and(|a| permit::parse_dialog(a, &rows).is_some())
    {
        return Err("blocked on a dialog");
    }

    if !matcher.has_draft() || !prompt_draft(matcher, &lines) {
        if generic_dialog(bottom) {
            return Err("blocked on a dialog");
        }
        return Ok(None);
    }

    let Some(cand) = locate_candidate(matcher, &lines) else {
        if generic_dialog(bottom) {
            return Err("blocked on a dialog");
        }
        return Ok(None);
    };

    let start_line = &lines[*cand.row_range.start()];
    if option_cursor().is_match(start_line) || password_prompt().is_match(start_line) {
        return Err("blocked on a dialog");
    }

    let mut redacted = lines.clone();
    for r in cand.row_range.clone() {
        redacted[r].clear();
    }
    if generic_dialog(bottom_rows(&redacted)) {
        return Err("blocked on a dialog");
    }

    let raw_rows: Vec<String> = cand.row_range.clone().map(|r| lines[r].clone()).collect();
    let cleaned_lines: Vec<String> = raw_rows
        .iter()
        .enumerate()
        .map(|(i, raw)| sanitize_draft_line(raw, i == 0, cand.boxed))
        .collect();
    let full_canonical = cleaned_lines.join("\n").trim().to_owned();
    if full_canonical.is_empty() {
        return Ok(None);
    }

    let row_count = cand.row_range.end() - cand.row_range.start() + 1;
    let first_cleaned = cleaned_lines.first().map(String::as_str).unwrap_or("");
    let last_cleaned = cleaned_lines.last().map(String::as_str).unwrap_or("");
    let max_cols = usize::from(cols.saturating_sub(2));
    let near_edge = raw_rows
        .iter()
        .any(|r| max_cols > 0 && r.chars().count() >= max_cols);
    let any_wrapped = cand
        .row_range
        .clone()
        .any(|r| wrapped.get(r).copied().unwrap_or(false));

    let truncated = has_collapsed_marker(&full_canonical)
        || has_scroll_ellipsis(first_cleaned, last_cleaned)
        || (cand.boxed && (!cand.has_open_rule || row_count >= MAX_CLEARABLE_BOX_ROWS))
        || (!cand.boxed && (!cand.unframed_clean_end || near_edge || any_wrapped))
        || full_canonical.len() > MAX_TERMINAL_DRAFT;

    let single_visual_row = cand.row_range.start() == cand.row_range.end();
    let proven_frame = if cand.boxed {
        cand.has_open_rule && cand.has_close_rule && !any_wrapped
    } else {
        cand.unframed_clean_end && !any_wrapped && !near_edge
    };
    let clearable = !truncated
        && !mid_frame
        && single_visual_row
        && !full_canonical.contains('\n')
        && proven_frame
        && !matcher.clear_draft_bytes().is_empty()
        && !matches!(kind, StateKind::Working | StateKind::Blocked);

    let text = truncate_utf8(&full_canonical, MAX_TERMINAL_DRAFT);
    let fingerprint = draft_fingerprint(&raw_rows, &full_canonical, truncated, clearable);

    Ok(Some(ExtractedDraft {
        draft: TerminalDraft {
            text,
            fingerprint,
            truncated,
            clearable,
        },
        row_range: cand.row_range,
    }))
}

fn is_verified_empty_prompt(
    matcher: &Matcher,
    agent: Option<permit::Agent>,
    kind: StateKind,
    screen: &mut ScreenModel,
) -> bool {
    if kind == StateKind::Blocked {
        return false;
    }
    if !matches!(
        inspect_terminal_draft(matcher, agent, kind, false, screen),
        Ok(None)
    ) {
        return false;
    }
    let lines = screen.bottom_text_without_ghosts(usize::MAX);
    matcher.idle_in(bottom_rows(&lines)) || matcher.idle_in(prompt_box(&lines))
}

impl Session {
    pub(super) fn terminal_draft(&self) -> Option<TerminalDraft> {
        if self.is_exited() || !self.has_shim() {
            return None;
        }
        let mut i = lock(&self.inner);
        let mid_frame = Self::is_mid_frame(&i, Instant::now());
        let kind = self.effective(&i).kind;
        let agent = i.meta.profile.as_deref().and_then(permit::agent_of);
        let Inner {
            matcher, screen, ..
        } = &mut *i;
        let matcher = matcher.as_ref()?;
        inspect_terminal_draft(matcher, agent, kind, mid_frame, screen)
            .ok()
            .flatten()
            .map(|e| e.draft)
    }

    pub(super) fn shim_queue_idle(&self) -> bool {
        lock(&self.shim).as_ref().is_some_and(|l| {
            let book = l.credit.as_ref().map(|c| lock(&c.0));
            match &book {
                Some(b) if !b.link_silent() => b.outstanding().1 == 0,
                _ => l.queued_frames.load(Ordering::SeqCst) == 0,
            }
        })
    }

    pub(super) fn submit_draft(
        self: &Arc<Self>,
        expected_fp: &str,
        now: Instant,
    ) -> DraftActionOutcome {
        self.submit_draft_with_delay(expected_fp, now, SUBMIT_DELAY)
    }

    fn submit_draft_with_delay(
        self: &Arc<Self>,
        expected_fp: &str,
        now: Instant,
        settle_delay: Duration,
    ) -> DraftActionOutcome {
        if !valid_draft_fingerprint(expected_fp) {
            return DraftActionOutcome {
                wrote: false,
                result: Err(api(ErrorCode::InvalidParams, "invalid draft fingerprint")),
            };
        }
        let token = {
            let mut i = lock(&self.inner);
            if i.submit_pending
                .is_some_and(|at| now.saturating_duration_since(at) < SUBMIT_PENDING_CAP)
            {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "previous input is still settling; try again in a moment",
                    )),
                };
            }
            if !self.shim_queue_idle() {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "input is still queued; try again in a moment",
                    )),
                };
            }
            if Self::is_mid_frame(&i, now) {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "terminal frame is updating; try again in a moment",
                    )),
                };
            }
            let kind = self.effective(&i).kind;
            let agent = i.meta.profile.as_deref().and_then(permit::agent_of);
            let inspected = {
                let Inner {
                    matcher, screen, ..
                } = &mut *i;
                let Some(matcher) = matcher.as_ref() else {
                    return DraftActionOutcome {
                        wrote: false,
                        result: Err(conflict("no unsent draft in terminal input")),
                    };
                };
                let mid_turn_ok = matcher.mid_turn();
                let mid_turn_submit = matcher.mid_turn_submit();
                (
                    inspect_terminal_draft(matcher, agent, kind, false, screen),
                    mid_turn_ok,
                    mid_turn_submit,
                )
            };
            let (extracted, mid_turn_ok, mid_turn_submit) = match inspected {
                (Err(_), _, _) => {
                    return DraftActionOutcome {
                        wrote: false,
                        result: Err(api(
                            ErrorCode::Busy,
                            "cannot submit draft while a permission or confirmation dialog is open",
                        )),
                    };
                }
                (Ok(None), _, _) => {
                    return DraftActionOutcome {
                        wrote: false,
                        result: Err(conflict("no unsent draft in terminal input")),
                    };
                }
                (Ok(Some(ex)), mid_turn_ok, mid_turn_submit) => (ex, mid_turn_ok, mid_turn_submit),
            };
            if extracted.draft.fingerprint != expected_fp {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(conflict("terminal draft changed; refresh and retry")),
                };
            }
            if kind == StateKind::Working && !mid_turn_ok {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "this agent cannot submit input while working",
                    )),
                };
            }
            let key = submit_key(mid_turn_submit, kind);
            if self.input_dropped.swap(false, Ordering::SeqCst) || !self.shim_input(key) {
                i.last_busy = Some("input queue full");
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "input queue full; the agent is not reading its input",
                    )),
                };
            }
            i.submit_pending = Some(now);
            Some(now)
        };
        self.change(|i, now, out| out.extend(i.det.on_input(now)));
        if settle_delay.is_zero() {
            self.clear_submit_pending(token);
        } else {
            let s = Arc::clone(self);
            thread::spawn(move || {
                thread::sleep(settle_delay);
                s.clear_submit_pending(token);
            });
        }
        DraftActionOutcome {
            wrote: true,
            result: Ok(()),
        }
    }

    pub(super) fn clear_draft(
        self: &Arc<Self>,
        expected_fp: &str,
        now: Instant,
        verify_wait: Duration,
        verify_step: Duration,
    ) -> DraftActionOutcome {
        if !valid_draft_fingerprint(expected_fp) {
            return DraftActionOutcome {
                wrote: false,
                result: Err(api(ErrorCode::InvalidParams, "invalid draft fingerprint")),
            };
        }
        let token = {
            let mut i = lock(&self.inner);
            if i.submit_pending
                .is_some_and(|at| now.saturating_duration_since(at) < SUBMIT_PENDING_CAP)
            {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "previous input is still settling; try again in a moment",
                    )),
                };
            }
            if !self.shim_queue_idle() {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "input is still queued; try again in a moment",
                    )),
                };
            }
            if Self::is_mid_frame(&i, now) {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "terminal frame is updating; try again in a moment",
                    )),
                };
            }
            let kind = self.effective(&i).kind;
            if kind == StateKind::Working {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "cannot clear draft while the agent is working",
                    )),
                };
            }
            let agent = i.meta.profile.as_deref().and_then(permit::agent_of);
            let (inspected, clear_bytes) = {
                let Inner {
                    matcher, screen, ..
                } = &mut *i;
                let Some(matcher) = matcher.as_ref() else {
                    return DraftActionOutcome {
                        wrote: false,
                        result: Err(conflict("no unsent draft in terminal input")),
                    };
                };
                (
                    inspect_terminal_draft(matcher, agent, kind, false, screen),
                    matcher.clear_draft_bytes(),
                )
            };
            let extracted = match inspected {
                Err(_) => {
                    return DraftActionOutcome {
                        wrote: false,
                        result: Err(api(
                            ErrorCode::Busy,
                            "cannot clear draft while a permission or confirmation dialog is open",
                        )),
                    };
                }
                Ok(None) => {
                    return DraftActionOutcome {
                        wrote: false,
                        result: Err(conflict("no unsent draft in terminal input")),
                    };
                }
                Ok(Some(ex)) => ex,
            };
            if extracted.draft.fingerprint != expected_fp {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(conflict("terminal draft changed; refresh and retry")),
                };
            }
            if !extracted.draft.clearable || clear_bytes.is_empty() {
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "this draft cannot be cleared automatically; copy it and clear it in the terminal",
                    )),
                };
            }
            if self.input_dropped.swap(false, Ordering::SeqCst) || !self.shim_input(&clear_bytes) {
                i.last_busy = Some("input queue full");
                return DraftActionOutcome {
                    wrote: false,
                    result: Err(api(
                        ErrorCode::Busy,
                        "input queue full; the agent is not reading its input",
                    )),
                };
            }
            i.submit_pending = Some(now);
            Some(now)
        };

        struct PendingGuard<'a> {
            session: &'a Session,
            token: Option<Instant>,
        }
        impl Drop for PendingGuard<'_> {
            fn drop(&mut self) {
                self.session.clear_submit_pending(self.token);
            }
        }
        let _guard = PendingGuard {
            session: self,
            token,
        };

        self.change(|i, now, out| out.extend(i.det.on_input(now)));

        let deadline = Instant::now() + verify_wait;
        let step = verify_step.max(Duration::from_millis(1));
        let mut consecutive_clean = 0u8;
        loop {
            let clean = if self.is_exited() {
                false
            } else {
                let mut i = lock(&self.inner);
                if Self::is_mid_frame(&i, Instant::now()) {
                    false
                } else {
                    let kind = self.effective(&i).kind;
                    let agent = i.meta.profile.as_deref().and_then(permit::agent_of);
                    let Inner {
                        matcher, screen, ..
                    } = &mut *i;
                    matcher
                        .as_ref()
                        .is_some_and(|m| is_verified_empty_prompt(m, agent, kind, screen))
                }
            };
            if clean {
                consecutive_clean += 1;
                if consecutive_clean >= 2 {
                    return DraftActionOutcome {
                        wrote: true,
                        result: Ok(()),
                    };
                }
            } else {
                consecutive_clean = 0;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return DraftActionOutcome {
                    wrote: true,
                    result: Err(api(
                        ErrorCode::Busy,
                        "terminal input did not clear; clear it manually in the terminal",
                    )),
                };
            }
            thread::sleep(step.min(remaining));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::tests::{agy_screen, lone_session_for, queued};

    fn feed_state(s: &Session, bytes: &[u8], idle: bool) {
        s.feed(bytes, true);
        if idle {
            s.change(|i, _, out| out.extend(i.det.tick(now_ms() + 5_000)));
        }
    }

    #[test]
    fn extracts_clearable_single_line_drafts_from_claude_codex_and_agy() {
        let (_t1, claude, _rx1) = lone_session_for("claude-code", 120, 40);
        feed_state(
            &claude,
            include_bytes!("../../profiles/screens/claude-draft.ansi"),
            true,
        );
        let d = claude.terminal_draft().expect("claude draft");
        assert_eq!(d.text, "Reply with the single word pong.");
        assert!(!d.truncated);
        assert!(d.clearable);
        assert!(valid_draft_fingerprint(&d.fingerprint));

        let (_t2, codex, _rx2) = lone_session_for("codex", 120, 40);
        feed_state(
            &codex,
            include_bytes!("../../profiles/screens/codex-draft.ansi"),
            true,
        );
        let d = codex.terminal_draft().expect("codex draft");
        assert_eq!(d.text, "Reply with the single word pong.");
        assert!(!d.truncated);
        assert!(d.clearable);

        let (_t3, agy, _rx3) = lone_session_for("agy", 120, 40);
        feed_state(
            &agy,
            &agy_screen(
                "  Hi!",
                "\x1b[38;2;138;180;248m>\x1b[m my partial draft",
                "? for shortcuts",
            ),
            true,
        );
        let d = agy.terminal_draft().expect("agy draft");
        assert_eq!(d.text, "my partial draft");
        assert!(!d.truncated);
        assert!(d.clearable);
    }

    #[test]
    fn working_draft_is_not_clearable_and_clear_refuses_without_writing() {
        let (_t, s, rx) = lone_session_for("claude-code", 120, 40);
        feed_state(
            &s,
            include_bytes!("../../profiles/screens/claude-working-draft.ansi"),
            false,
        );
        let d = s.terminal_draft().expect("working draft");
        assert_eq!(d.text, "draft text not sent");
        assert!(!d.clearable);

        let out = s.clear_draft(
            &d.fingerprint,
            Instant::now(),
            Duration::from_millis(50),
            Duration::from_millis(10),
        );
        assert!(!out.wrote);
        assert!(out.result.is_err());
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn submit_draft_uses_profile_key_and_blocks_toctou_and_concurrent_calls() {
        let (_t, agy, rx) = lone_session_for("agy", 120, 40);
        feed_state(
            &agy,
            &agy_screen(
                "⢿  Running command...",
                "\x1b[38;2;138;180;248m>\x1b[m steer now",
                "  Press up to edit queued messages",
            ),
            false,
        );
        let d = agy.terminal_draft().expect("agy working draft");

        let bad = agy.submit_draft_with_delay(
            "0000000000000000",
            Instant::now(),
            Duration::from_millis(50),
        );
        assert!(!bad.wrote);
        assert!(bad.result.is_err());
        assert!(queued(&rx).is_empty());

        let ok =
            agy.submit_draft_with_delay(&d.fingerprint, Instant::now(), Duration::from_millis(200));
        assert!(ok.wrote);
        assert!(ok.result.is_ok());
        assert_eq!(queued(&rx), vec![b"\x1bm".to_vec()]);

        let dup =
            agy.submit_draft_with_delay(&d.fingerprint, Instant::now(), Duration::from_millis(50));
        assert!(!dup.wrote);
        assert!(dup.result.is_err());
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn stale_idle_marker_with_password_or_permission_prompt_is_blocked() {
        let (_t, s, rx) = lone_session_for("claude-code", 120, 40);
        let rule = "─".repeat(80);
        let screen =
            format!("Enter sudo password:\r\n{rule}\r\n❯\u{a0}my draft\r\n{rule}\r\n❯\r\n");
        feed_state(&s, screen.as_bytes(), true);
        assert!(s.terminal_draft().is_none());

        let mut i = lock(&s.inner);
        let kind = s.effective(&i).kind;
        let agent = i.meta.profile.as_deref().and_then(permit::agent_of);
        let Inner {
            matcher, screen, ..
        } = &mut *i;
        let res = inspect_terminal_draft(matcher.as_ref().unwrap(), agent, kind, false, screen);
        assert_eq!(res, Err("blocked on a dialog"));
        drop(i);

        let sub = s.submit_draft_with_delay(
            "0123456789abcdef",
            Instant::now(),
            Duration::from_millis(10),
        );
        assert!(!sub.wrote);
        assert!(sub.result.is_err());
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn multiline_and_collapsed_paste_drafts_are_not_clearable() {
        let (_t, s, rx) = lone_session_for("claude-code", 120, 40);
        let rule = "─".repeat(80);
        let multiline = format!("{rule}\r\n❯\u{a0}line one\r\nline two\r\n{rule}\r\n");
        feed_state(&s, multiline.as_bytes(), true);
        let d = s.terminal_draft().expect("multiline draft");
        assert_eq!(d.text, "line one\nline two");
        assert!(!d.clearable);
        let out = s.clear_draft(
            &d.fingerprint,
            Instant::now(),
            Duration::from_millis(20),
            Duration::from_millis(5),
        );
        assert!(!out.wrote);
        assert!(out.result.is_err());
        assert!(queued(&rx).is_empty());

        let pasted =
            format!("\x1b[2J\x1b[H{rule}\r\n❯\u{a0}check [Pasted text #1 +12 lines]\r\n{rule}\r\n");
        feed_state(&s, pasted.as_bytes(), true);
        let d = s.terminal_draft().expect("pasted draft");
        assert!(d.truncated);
        assert!(!d.clearable);
    }

    #[test]
    fn clear_draft_verifies_two_consecutive_empty_prompts_and_reports_wrote_on_failure() {
        let (_t, s, rx) = lone_session_for("claude-code", 120, 40);
        let rule = "─".repeat(80);
        let with_draft = format!("{rule}\r\n❯\u{a0}clear me\r\n{rule}\r\n");
        feed_state(&s, with_draft.as_bytes(), true);
        let d = s.terminal_draft().expect("draft");
        assert!(d.clearable);

        let s_clear = Arc::clone(&s);
        let empty = format!("\x1b[2J\x1b[H{rule}\r\n❯\u{a0}\r\n{rule}\r\n");
        let feeder = thread::spawn(move || {
            thread::sleep(Duration::from_millis(15));
            feed_state(&s_clear, empty.as_bytes(), true);
        });
        let ok = s.clear_draft(
            &d.fingerprint,
            Instant::now(),
            Duration::from_millis(250),
            Duration::from_millis(10),
        );
        feeder.join().unwrap();
        assert!(ok.wrote);
        assert!(ok.result.is_ok());
        assert_eq!(queued(&rx), vec![b"\x05\x15".to_vec()]);

        let (_t2, s2, rx2) = lone_session_for("claude-code", 120, 40);
        feed_state(&s2, with_draft.as_bytes(), true);
        let d2 = s2.terminal_draft().expect("draft 2");
        let fail = s2.clear_draft(
            &d2.fingerprint,
            Instant::now(),
            Duration::from_millis(40),
            Duration::from_millis(10),
        );
        assert!(fail.wrote);
        assert!(fail.result.is_err());
        assert_eq!(queued(&rx2), vec![b"\x05\x15".to_vec()]);
    }

    #[test]
    fn mid_frame_draft_is_non_clearable_and_refuses_submit_and_clear() {
        let (_t, s, rx) = lone_session_for("claude-code", 120, 40);
        let rule = "─".repeat(80);
        let with_draft = format!("{rule}\r\n❯\u{a0}mid frame draft\r\n{rule}\r\n");
        feed_state(&s, with_draft.as_bytes(), true);
        let before = s.terminal_draft().expect("draft before mid-frame");
        assert!(before.clearable);

        lock(&s.inner).sync_since = Some(Instant::now());
        let during = s.terminal_draft().expect("draft during mid-frame");
        assert!(!during.clearable);

        let clear = s.clear_draft(
            &before.fingerprint,
            Instant::now(),
            Duration::from_millis(20),
            Duration::from_millis(5),
        );
        assert!(!clear.wrote);
        assert!(clear.result.is_err());

        let submit = s.submit_draft_with_delay(
            &before.fingerprint,
            Instant::now(),
            Duration::from_millis(10),
        );
        assert!(!submit.wrote);
        assert!(submit.result.is_err());
        assert!(queued(&rx).is_empty());
    }

    fn profileless_shell(leader_exe: &str, leader_argv: &[&str]) -> Arc<Session> {
        let (_t, s, _rx) = lone_session_for("claude-code", 160, 40);
        std::mem::forget((_t, _rx));
        {
            let mut i = lock(&s.inner);
            i.meta.profile = None;
            i.meta.argv = vec!["zsh".into()];
        }
        crate::agentid::fake_process(77, leader_exe, leader_argv);
        *lock(&s.fg) = Some((77, Instant::now()));
        s
    }

    #[test]
    fn a_profileless_shell_session_detects_the_dialog_of_the_agent_in_front() {
        let s = profileless_shell("/h/.local/share/claude/versions/2.1.336", &["claude"]);
        let prompt =
            include_str!("../../profiles/screens/claude-bash-subagent-warning-approval.txt")
                .replace('\n', "\r\n");
        s.feed(prompt.as_bytes(), true);
        assert!(s.active_dialog().is_some());
    }

    #[test]
    fn a_profileless_shell_session_with_the_shell_in_front_has_no_dialog() {
        let s = profileless_shell("/bin/zsh", &["-zsh"]);
        let prompt =
            include_str!("../../profiles/screens/claude-bash-subagent-warning-approval.txt")
                .replace('\n', "\r\n");
        s.feed(prompt.as_bytes(), true);
        assert!(s.active_dialog().is_none());
    }

    fn claude_argv_session(leader_exe: &str, leader_argv: &[&str], fresh: bool) -> Arc<Session> {
        let s = profileless_shell(leader_exe, leader_argv);
        lock(&s.inner).meta.argv = vec!["claude".into()];
        let at = if fresh {
            Instant::now()
        } else {
            Instant::now() - Duration::from_secs(30)
        };
        *lock(&s.fg) = Some((77, at));
        s
    }

    fn approval_prompt() -> String {
        include_str!("../../profiles/screens/claude-bash-subagent-warning-approval.txt")
            .replace('\n', "\r\n")
    }

    #[test]
    fn a_profileless_claude_argv_session_with_an_editor_in_front_has_no_dialog() {
        let (_t, s, rx) = lone_session_for("claude-code", 160, 40);
        std::mem::forget(_t);
        {
            let mut i = lock(&s.inner);
            i.meta.profile = None;
            i.meta.argv = vec!["claude".into()];
        }
        crate::agentid::fake_process(78, "/usr/bin/vim", &["vim"]);
        *lock(&s.fg) = Some((78, Instant::now()));
        s.feed(approval_prompt().as_bytes(), true);
        assert!(s.active_dialog().is_none());
        let err = s
            .resolve_dialog(
                "0000000000000000",
                Some(0),
                None,
                None,
                DialogSender::LocalCli,
                DesktopPolicy::Safe,
                None,
            )
            .unwrap_err();
        assert!(matches!(err, ResolveDialogErr::Stale(_)));
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn a_profileless_claude_argv_session_with_a_stale_foreground_has_no_dialog() {
        let s = claude_argv_session("/usr/bin/vim", &["vim"], false);
        s.feed(approval_prompt().as_bytes(), true);
        assert!(s.active_dialog().is_none());
    }

    #[test]
    fn a_profileless_claude_argv_session_never_sampled_falls_back_to_argv() {
        let s = claude_argv_session("/usr/bin/vim", &["vim"], false);
        *lock(&s.fg) = None;
        s.feed(approval_prompt().as_bytes(), true);
        assert!(s.active_dialog().is_some());
    }

    #[test]
    fn a_profileless_claude_argv_session_with_the_agent_in_front_has_a_dialog() {
        let s = claude_argv_session("/h/.local/share/claude/versions/2.1.336", &["claude"], true);
        s.feed(approval_prompt().as_bytes(), true);
        assert!(s.active_dialog().is_some());
    }

    #[test]
    fn a_profiled_session_with_another_process_in_front_has_no_dialog() {
        let (_t, s, rx) = lone_session_for("claude-code", 160, 40);
        s.feed(approval_prompt().as_bytes(), true);
        let child = lock(&s.inner).meta.child_pid;
        *lock(&s.fg) = Some((i32::try_from(child).unwrap(), Instant::now()));
        let d = s.active_dialog().expect("agent in front keeps the dialog");
        *lock(&s.fg) = Some((i32::try_from(child).unwrap() + 1, Instant::now()));
        assert!(s.active_dialog().is_none());
        let err = s
            .resolve_dialog(
                &d.dialog_id,
                Some(0),
                None,
                None,
                DialogSender::LocalCli,
                DesktopPolicy::Safe,
                None,
            )
            .unwrap_err();
        assert!(matches!(err, ResolveDialogErr::Stale(_)));
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn resolve_dialog_enforces_stale_expired_duplicate_and_aba_guards() {
        let (_t, s, rx) = lone_session_for("claude-code", 160, 40);
        let prompt =
            include_str!("../../profiles/screens/claude-bash-subagent-warning-approval.txt")
                .replace('\n', "\r\n");
        s.feed(prompt.as_bytes(), true);

        let d1 = s.active_dialog().expect("subagent dialog detected");
        assert!(d1.dangerous);
        assert!(d1.warning.is_some());
        assert_eq!(d1.options.len(), 2);

        // Stale dialog_id is rejected and writes zero bytes to PTY.
        let err = s
            .resolve_dialog(
                "0000000000000000",
                Some(0),
                None,
                None,
                DialogSender::LocalCli,
                DesktopPolicy::Safe,
                None,
            )
            .unwrap_err();
        assert!(matches!(err, ResolveDialogErr::Stale(_)));
        assert!(queued(&rx).is_empty());

        // Expired exp_ms is rejected before writing to PTY.
        let err = s
            .resolve_dialog(
                &d1.dialog_id,
                Some(0),
                None,
                Some(1),
                DialogSender::LocalCli,
                DesktopPolicy::Safe,
                None,
            )
            .unwrap_err();
        assert_eq!(err, ResolveDialogErr::Expired);
        assert!(queued(&rx).is_empty());

        // Valid resolution writes exact keystroke "1" and suppresses duplicates permanently.
        s.resolve_dialog(
            &d1.dialog_id,
            Some(0),
            None,
            Some(now_ms() + 10_000),
            DialogSender::LocalCli,
            DesktopPolicy::Safe,
            None,
        )
        .unwrap();
        assert_eq!(queued(&rx), vec![b"1".to_vec()]);
        assert!(s.active_dialog().is_none());

        let dup = s
            .resolve_dialog(
                &d1.dialog_id,
                Some(0),
                None,
                None,
                DialogSender::LocalCli,
                DesktopPolicy::Safe,
                None,
            )
            .unwrap_err();
        assert!(matches!(dup, ResolveDialogErr::Stale(_)));
        assert!(queued(&rx).is_empty());

        // Clear screen, then reopen identical dialog (ABA) without polling in between -> brand new dialog_id!
        s.feed(b"\x1b[2J\x1b[H\xe2\x9d\xaf ", true);
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(prompt.as_bytes(), true);
        let d2 = s.active_dialog().expect("reopened dialog");
        assert_ne!(d1.dialog_id, d2.dialog_id);

        // Unreflected local input while dialog is open blocks resolution with Busy until screen renders.
        assert!(s.input(b"\x1b[B"));
        let _ = queued(&rx);
        if let Some(l) = lock(&s.shim).as_ref() {
            l.queued_frames.store(0, Ordering::SeqCst);
        }
        let busy = s
            .resolve_dialog(
                &d2.dialog_id,
                Some(0),
                None,
                None,
                DialogSender::LocalCli,
                DesktopPolicy::Safe,
                None,
            )
            .unwrap_err();
        assert!(matches!(busy, ResolveDialogErr::Busy(_)));
        assert!(queued(&rx).is_empty());
        // Once PTY renders output, pending input fence clears.
        s.feed(b"\x1b[2J\x1b[H", true);
        s.feed(prompt.as_bytes(), true);
        let d3 = s.active_dialog().expect("dialog after redraw");

        // Delayed request with old dialog_id MUST fail!
        let old = s
            .resolve_dialog(
                &d1.dialog_id,
                Some(0),
                None,
                None,
                DialogSender::LocalCli,
                DesktopPolicy::Safe,
                None,
            )
            .unwrap_err();
        assert!(matches!(old, ResolveDialogErr::Stale(_)));
        assert!(queued(&rx).is_empty());

        // Cancel on new dialog writes Esc (\x1b).
        s.resolve_dialog(
            &d3.dialog_id,
            None,
            Some(true),
            None,
            DialogSender::LocalCli,
            DesktopPolicy::Safe,
            None,
        )
        .unwrap();
        assert_eq!(queued(&rx), vec![vec![0x1b]]);
    }

    fn open_dialog(
        fixture: &str,
        dangerous: bool,
    ) -> (
        tempfile::TempDir,
        Arc<Session>,
        mpsc::Receiver<Frame>,
        String,
    ) {
        let (t, s, rx) = lone_session_for("claude-code", 160, 40);
        s.feed(fixture.replace('\n', "\r\n").as_bytes(), true);
        let d = s.active_dialog().expect("dialog detected");
        assert_eq!(d.dangerous, dangerous);
        (t, s, rx, d.dialog_id)
    }

    const DANGEROUS: &str =
        include_str!("../../profiles/screens/claude-bash-subagent-warning-approval.txt");
    const SAFE: &str = include_str!("../../profiles/screens/claude-webfetch-approval.txt");

    fn forbidden(r: Result<(), ResolveDialogErr>) -> bool {
        matches!(r, Err(ResolveDialogErr::Forbidden(_)))
    }

    #[test]
    fn dangerous_dialog_from_desktop_needs_policy_all() {
        for sender in [DialogSender::LocalDesktop, DialogSender::RemoteDesktop] {
            for policy in [
                DesktopPolicy::None,
                DesktopPolicy::Safe,
                DesktopPolicy::Presence,
            ] {
                let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
                let r = s.resolve_dialog(&id, Some(0), None, None, sender, policy, None);
                assert!(forbidden(r), "{sender:?} {policy:?}");
                assert!(queued(&rx).is_empty());
                assert!(s.active_dialog().is_some());
            }
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            s.resolve_dialog(&id, Some(0), None, None, sender, DesktopPolicy::All, None)
                .unwrap();
            assert_eq!(queued(&rx), vec![b"1".to_vec()]);
        }
    }

    #[test]
    fn dangerous_dialog_from_mobile_needs_ack() {
        let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
        let r = s.resolve_dialog(
            &id,
            Some(0),
            None,
            None,
            DialogSender::RemoteMobile { ack: false },
            DesktopPolicy::All,
            None,
        );
        assert!(forbidden(r));
        assert!(queued(&rx).is_empty());
        s.resolve_dialog(
            &id,
            Some(0),
            None,
            None,
            DialogSender::RemoteMobile { ack: true },
            DesktopPolicy::None,
            None,
        )
        .unwrap();
        assert_eq!(queued(&rx), vec![b"1".to_vec()]);
    }

    #[test]
    fn declining_a_dangerous_dialog_needs_no_extra_confirm() {
        for sender in [
            DialogSender::LocalDesktop,
            DialogSender::RemoteDesktop,
            DialogSender::RemoteMobile { ack: false },
        ] {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            s.resolve_dialog(
                &id,
                None,
                Some(true),
                None,
                sender,
                DesktopPolicy::None,
                None,
            )
            .unwrap();
            assert!(!queued(&rx).is_empty(), "{sender:?}");
        }
    }

    #[test]
    fn dangerous_dialog_from_local_cli_is_allowed_under_any_policy() {
        let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
        s.resolve_dialog(
            &id,
            Some(0),
            None,
            None,
            DialogSender::LocalCli,
            DesktopPolicy::None,
            None,
        )
        .unwrap();
        assert_eq!(queued(&rx), vec![b"1".to_vec()]);
    }

    #[test]
    fn safe_dialog_is_allowed_for_every_sender() {
        for sender in [
            DialogSender::LocalCli,
            DialogSender::LocalDesktop,
            DialogSender::RemoteDesktop,
            DialogSender::RemoteMobile { ack: false },
        ] {
            let (_t, s, rx, id) = open_dialog(SAFE, false);
            s.resolve_dialog(&id, Some(0), None, None, sender, DesktopPolicy::None, None)
                .unwrap();
            assert_eq!(queued(&rx).len(), 1, "{sender:?}");
        }
    }

    #[test]
    fn stale_dialog_id_reports_stale_before_the_dangerous_check() {
        let (_t, s, rx, _id) = open_dialog(DANGEROUS, true);
        let err = s
            .resolve_dialog(
                "0000000000000000",
                Some(0),
                None,
                None,
                DialogSender::RemoteDesktop,
                DesktopPolicy::Safe,
                None,
            )
            .unwrap_err();
        assert!(matches!(err, ResolveDialogErr::Stale(_)));
        assert!(queued(&rx).is_empty());
    }

    #[test]
    fn remote_sender_without_a_mobile_kind_is_treated_as_desktop() {
        assert_eq!(
            DialogSender::remote(None, true),
            DialogSender::RemoteDesktop
        );
        assert_eq!(
            DialogSender::remote(Some(PermitSenderKind::Desktop), true),
            DialogSender::RemoteDesktop
        );
        assert_eq!(
            DialogSender::remote(Some(PermitSenderKind::Mobile), true),
            DialogSender::RemoteMobile { ack: true }
        );
    }

    mod presence {
        use super::*;
        use crate::permit::remote::RunnerIds;
        use p256::ecdsa::signature::Signer;
        use p256::ecdsa::{Signature, SigningKey};
        use tmgr_ipc::chat::{DialogPresence, DialogPresenceProof};
        use tmgr_spawn_auth::{
            b64_encode, dialog_presence_signed_string, DialogPresenceRecord, PinnedKey, TrustStatus,
        };

        const NOW: u64 = 1_700_000_000_000;

        fn dfp() -> String {
            "d".repeat(64)
        }

        fn sk(b: u8) -> SigningKey {
            SigningKey::from_slice(&[b; 32]).unwrap()
        }

        fn ids() -> RunnerIds {
            RunnerIds {
                user_id: "42".into(),
                runner_id: "mx_00aa".into(),
                runner_fp: "f".repeat(64),
            }
        }

        fn ctx(fps: usize) -> PresenceCtx {
            PresenceCtx {
                runner_id: ids().runner_id,
                runner_fp: ids().runner_fp,
                fps: (0..fps).map(|i| format!("{i:x}").repeat(64)).collect(),
            }
        }

        fn challenge(s: &Session, id: &str, now: u64) -> DialogPresence {
            let d = s.active_dialog_with(Some(&ctx(1)), now).expect("dialog");
            assert_eq!(d.dialog_id, id);
            d.presence.expect("challenge")
        }

        fn sign(s: &Session, id: &str, option: u8, c: &DialogPresence) -> DialogPresenceProof {
            let record = DialogPresenceRecord {
                user_id: ids().user_id,
                runner_id: c.runner_id.clone(),
                runner_fp: c.runner_fp.clone(),
                session: s.id.clone(),
                dialog_id: id.into(),
                option,
                nonce: c.nonce.clone(),
                exp_ms: c.exp_ms,
            };
            let msg = dialog_presence_signed_string(&record, &dfp()).unwrap();
            let sig: Signature = sk(3).sign(msg.as_bytes());
            DialogPresenceProof {
                device_fp: dfp(),
                sig: b64_encode(sig.to_der().as_bytes()),
            }
        }

        fn check(
            proof: DialogPresenceProof,
            approved: bool,
            sender_fp: Option<String>,
            now_ms: u64,
        ) -> PresenceCheck {
            let key = approved.then(|| PinnedKey {
                user_id: "42".into(),
                device_id: "dev-1".into(),
                device_fp: dfp(),
                spawn_pub: sk(3)
                    .verifying_key()
                    .to_encoded_point(false)
                    .as_bytes()
                    .to_vec(),
            });
            PresenceCheck {
                proof,
                key,
                trust: TrustStatus::Trusted,
                ids: ids(),
                sender_fp,
                now_ms: Some(now_ms),
            }
        }

        fn answer(
            s: &Session,
            id: &str,
            option: u8,
            sender: DialogSender,
            c: Option<&PresenceCheck>,
        ) -> Result<(), ResolveDialogErr> {
            answer_under(s, id, option, sender, DesktopPolicy::Presence, c)
        }

        fn answer_under(
            s: &Session,
            id: &str,
            option: u8,
            sender: DialogSender,
            policy: DesktopPolicy,
            c: Option<&PresenceCheck>,
        ) -> Result<(), ResolveDialogErr> {
            s.resolve_dialog(id, Some(option), None, None, sender, policy, c)
        }

        fn reopen(s: &Session) -> tmgr_ipc::chat::InteractiveDialog {
            s.feed(b"\x1b[2J\x1b[H\xe2\x9d\xaf ", true);
            s.feed(b"\x1b[2J\x1b[H", true);
            s.feed(DANGEROUS.replace('\n', "\r\n").as_bytes(), true);
            s.active_dialog().expect("reopened dialog")
        }

        #[test]
        fn a_desktop_without_a_proof_is_refused_under_presence() {
            for sender in [DialogSender::LocalDesktop, DialogSender::RemoteDesktop] {
                let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
                challenge(&s, &id, NOW);
                let err = answer(&s, &id, 0, sender, None).unwrap_err();
                let ResolveDialogErr::Forbidden(msg) = err else {
                    panic!("{err:?}")
                };
                assert!(msg.contains("Touch ID"), "{msg}");
                assert!(!msg.contains("permit.toml"), "{msg}");
                assert!(queued(&rx).is_empty());
            }
        }

        #[test]
        fn a_valid_proof_answers_a_dangerous_dialog_under_presence() {
            for (sender, sender_fp) in [
                (DialogSender::LocalDesktop, None),
                (DialogSender::RemoteDesktop, Some(dfp())),
            ] {
                let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
                let c = challenge(&s, &id, NOW);
                let chk = check(sign(&s, &id, 0, &c), true, sender_fp, NOW + 1_000);
                answer(&s, &id, 0, sender, Some(&chk)).unwrap();
                assert_eq!(queued(&rx), vec![b"1".to_vec()]);
            }
        }

        #[test]
        fn a_captured_proof_does_not_work_on_the_next_occurrence() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c = challenge(&s, &id, NOW);
            let proof = sign(&s, &id, 0, &c);
            let chk = check(proof.clone(), true, None, NOW + 1_000);
            answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&chk)).unwrap();
            assert_eq!(queued(&rx).len(), 1);
            let again = answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&chk)).unwrap_err();
            assert!(matches!(again, ResolveDialogErr::Stale(_)));

            let d2 = reopen(&s);
            let c2 = challenge(&s, &d2.dialog_id, NOW + 2_000);
            assert_ne!(c2.nonce, c.nonce);
            let replay = check(proof, true, None, NOW + 2_500);
            let err = answer(
                &s,
                &d2.dialog_id,
                0,
                DialogSender::LocalDesktop,
                Some(&replay),
            )
            .unwrap_err();
            assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
            assert!(queued(&rx).is_empty());
        }

        #[test]
        fn a_proof_without_an_approved_key_is_refused() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c = challenge(&s, &id, NOW);
            let chk = check(sign(&s, &id, 0, &c), false, None, NOW + 1_000);
            let err = answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&chk)).unwrap_err();
            assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
            assert!(queued(&rx).is_empty());
        }

        #[test]
        fn a_relay_sender_other_than_the_signer_is_refused() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c = challenge(&s, &id, NOW);
            let chk = check(
                sign(&s, &id, 0, &c),
                true,
                Some("e".repeat(64)),
                NOW + 1_000,
            );
            let err = answer(&s, &id, 0, DialogSender::RemoteDesktop, Some(&chk)).unwrap_err();
            assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
            assert!(queued(&rx).is_empty());
        }

        #[test]
        fn an_expired_nonce_is_refused() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c = challenge(&s, &id, NOW);
            let chk = check(sign(&s, &id, 0, &c), true, None, c.exp_ms + 1);
            let err = answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&chk)).unwrap_err();
            let ResolveDialogErr::Forbidden(msg) = err else {
                panic!("{err:?}")
            };
            assert!(msg.contains("expired"), "{msg}");
            assert!(queued(&rx).is_empty());
            let fresh = challenge(&s, &id, c.exp_ms + 5);
            assert_ne!(fresh.nonce, c.nonce);
        }

        #[test]
        fn a_proof_for_another_option_or_dialog_is_refused() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c = challenge(&s, &id, NOW);
            let other_option = check(sign(&s, &id, 1, &c), true, None, NOW + 1_000);
            let err =
                answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&other_option)).unwrap_err();
            assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
            let other_dialog = check(sign(&s, "fedcba9876543210", 0, &c), true, None, NOW + 1_000);
            let err =
                answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&other_dialog)).unwrap_err();
            assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
            assert!(queued(&rx).is_empty());
        }

        #[test]
        fn an_invalid_proof_does_not_rotate_the_nonce() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c = challenge(&s, &id, NOW);
            let bad = check(sign(&s, &id, 1, &c), true, None, NOW + 1_000);
            assert!(answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&bad)).is_err());
            assert_eq!(challenge(&s, &id, NOW + 2_000).nonce, c.nonce);
            let good = check(sign(&s, &id, 0, &c), true, None, NOW + 3_000);
            answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&good)).unwrap();
            assert_eq!(queued(&rx), vec![b"1".to_vec()]);
        }

        #[test]
        fn the_challenge_is_exposed_only_for_a_dangerous_dialog() {
            let (_t, s, _rx, _id) = open_dialog(DANGEROUS, true);
            let d = s.active_dialog_with(Some(&ctx(2)), NOW).unwrap();
            assert!(s.active_dialog().unwrap().presence.is_none());
            let c = d.presence.unwrap();
            assert_eq!(c.fps.len(), 2);
            assert_eq!(c.exp_ms, NOW + 120_000);
            assert_eq!(c.nonce.len(), 32);
            c.validate().unwrap();
            let (_t, s, _rx, _id) = open_dialog(SAFE, false);
            assert!(s
                .active_dialog_with(Some(&ctx(1)), NOW)
                .unwrap()
                .presence
                .is_none());
        }

        #[test]
        fn an_old_nonce_signed_for_the_current_dialog_is_refused() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c1 = challenge(&s, &id, NOW);
            let ok = check(sign(&s, &id, 0, &c1), true, None, NOW + 1_000);
            answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&ok)).unwrap();
            assert_eq!(queued(&rx).len(), 1);

            let d2 = reopen(&s);
            let c2 = challenge(&s, &d2.dialog_id, NOW + 2_000);
            assert_ne!(c2.nonce, c1.nonce);
            let replay = check(sign(&s, &d2.dialog_id, 0, &c1), true, None, NOW + 2_500);
            let err = answer(
                &s,
                &d2.dialog_id,
                0,
                DialogSender::LocalDesktop,
                Some(&replay),
            )
            .unwrap_err();
            assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
            assert!(queued(&rx).is_empty());
        }

        #[test]
        fn a_nonce_rotated_before_it_runs_low_is_refused() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c1 = challenge(&s, &id, NOW);
            assert_eq!(challenge(&s, &id, NOW + 59_000).nonce, c1.nonce);
            let c2 = challenge(&s, &id, NOW + 61_000);
            assert_ne!(c2.nonce, c1.nonce);
            assert!(c2.exp_ms >= NOW + 61_000 + 60_000);
            let old = check(sign(&s, &id, 0, &c1), true, None, NOW + 62_000);
            let err = answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&old)).unwrap_err();
            assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
            assert!(queued(&rx).is_empty());
            let new = check(sign(&s, &id, 0, &c2), true, None, NOW + 62_000);
            answer(&s, &id, 0, DialogSender::LocalDesktop, Some(&new)).unwrap();
        }

        #[test]
        fn a_proof_does_not_open_safe_or_none_but_all_needs_none() {
            for policy in [DesktopPolicy::Safe, DesktopPolicy::None] {
                let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
                let c = challenge(&s, &id, NOW);
                let chk = check(sign(&s, &id, 0, &c), true, None, NOW + 1_000);
                let err = answer_under(&s, &id, 0, DialogSender::LocalDesktop, policy, Some(&chk))
                    .unwrap_err();
                assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
                assert!(queued(&rx).is_empty());
            }
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            answer_under(
                &s,
                &id,
                0,
                DialogSender::RemoteDesktop,
                DesktopPolicy::All,
                None,
            )
            .unwrap();
            assert_eq!(queued(&rx), vec![b"1".to_vec()]);
        }

        #[test]
        fn a_mobile_sender_with_a_proof_keeps_the_mobile_rules() {
            let (_t, s, rx, id) = open_dialog(DANGEROUS, true);
            let c = challenge(&s, &id, NOW);
            let chk = check(sign(&s, &id, 0, &c), true, None, NOW + 1_000);
            let err = answer(
                &s,
                &id,
                0,
                DialogSender::RemoteMobile { ack: false },
                Some(&chk),
            )
            .unwrap_err();
            assert!(matches!(err, ResolveDialogErr::Forbidden(_)), "{err:?}");
            assert!(queued(&rx).is_empty());
            answer(
                &s,
                &id,
                0,
                DialogSender::RemoteMobile { ack: true },
                Some(&chk),
            )
            .unwrap();
            assert_eq!(queued(&rx), vec![b"1".to_vec()]);
        }
    }
}
