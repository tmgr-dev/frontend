use tmgr_ipc::api::{Attr, Color, Line, Modes, MouseEncoding, MouseLevel, Snapshot, Span};
use unicode_width::UnicodeWidthChar;

pub use tmgr_ipc::api::ScreenPush;

pub const MAX_ROWS: usize = 200;
pub const MAX_COLS: usize = 500;
pub const MAX_SPANS: usize = 500;
pub const MAX_LINE_CHARS: usize = 500;

pub fn empty_line() -> Line {
  Line { spans: Vec::new() }
}

fn allowed(c: char) -> bool {
  !c.is_control() && !matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

pub fn cap_line(l: &Line) -> Line {
  let mut left = MAX_LINE_CHARS;
  let mut spans = Vec::new();
  for span in l.spans.iter().take(MAX_SPANS) {
    if left == 0 {
      break;
    }
    let t: String = span.t.chars().take(left).collect();
    left -= t.chars().count();
    spans.push(Span { a: span.a, t });
  }
  Line { spans }
}

pub fn cap_snapshot(s: &Snapshot) -> Snapshot {
  let rows = (s.rows as usize).min(MAX_ROWS);
  Snapshot {
    rows: s.rows.min(MAX_ROWS as u16),
    cols: s.cols,
    lines: s.lines.iter().take(rows).map(cap_line).collect(),
    cursor: s.cursor,
    modes: s.modes,
    scroll_offset: s.scroll_offset,
    scroll_max: s.scroll_max,
  }
}

fn color(out: &mut String, c: &Color, base: u8) {
  match c {
    Color::Idx(n) => out.push_str(&format!(";{};5;{n}", base + 8)),
    Color::Rgb(r, g, b) => out.push_str(&format!(";{};2;{r};{g};{b}", base + 8)),
    Color::Default => {}
  }
}

fn sgr(a: &Attr) -> String {
  let mut s = String::from("\x1b[0");
  for (bit, code) in [(1u8, 1u8), (2, 2), (4, 3), (8, 4), (16, 7)] {
    if a.flags & bit != 0 {
      s.push_str(&format!(";{code}"));
    }
  }
  color(&mut s, &a.fg, 30);
  color(&mut s, &a.bg, 40);
  s.push('m');
  s
}

fn is_blank_attr(a: &Attr) -> bool {
  a.bg == Color::Default && (a.flags & (8 | 16)) == 0
}

fn line(out: &mut String, l: &Line, cols: usize) {
  let mut left = cols;
  let mut segs: Vec<(&Attr, String)> = Vec::new();
  for span in &l.spans {
    if left == 0 {
      break;
    }
    let mut text = String::new();
    let mut used = 0;
    let mut clipped = false;
    for c in span.t.chars().filter(|c| allowed(*c)) {
      let w = c.width().unwrap_or(0);
      if used + w > left {
        clipped = true;
        break;
      }
      used += w;
      text.push(c);
    }
    if text.is_empty() {
      if clipped {
        break;
      }
      continue;
    }
    left -= used;
    if clipped {
      left = 0;
    }
    segs.push((&span.a, text));
  }
  while let Some((a, text)) = segs.last_mut() {
    if !is_blank_attr(a) {
      break;
    }
    let trimmed = text.trim_end_matches(' ');
    text.truncate(trimmed.len());
    if text.is_empty() {
      segs.pop();
    } else {
      break;
    }
  }
  for (a, text) in segs {
    out.push_str(&sgr(a));
    out.push_str(&text);
  }
  out.push_str("\x1b[0m");
}

fn mouse(out: &mut String, m: Modes) {
  let level = match m.mouse.level {
    MouseLevel::Press => 1000,
    MouseLevel::Drag => 1002,
    MouseLevel::Any => 1003,
    MouseLevel::Off | MouseLevel::Unknown => 0,
  };
  let encoding = match m.mouse.encoding {
    MouseEncoding::Utf8 => 1005,
    MouseEncoding::Sgr => 1006,
    MouseEncoding::Default | MouseEncoding::Unknown => 0,
  };
  out.push_str("\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l");
  if level != 0 {
    out.push_str(&format!("\x1b[?{level}h"));
    if encoding != 0 {
      out.push_str(&format!("\x1b[?{encoding}h"));
    }
  }
}

fn tail(out: &mut String, cursor: Option<(u16, u16)>, modes: Option<Modes>, rows: usize, cols: usize) {
  if let Some(m) = modes {
    for (on, code) in [(m.app_cursor, 1), (m.bracketed_paste, 2004)] {
      out.push_str(&format!("\x1b[?{code}{}", if on { 'h' } else { 'l' }));
    }
    mouse(out, m);
  }
  let visible = cursor.is_some() && modes.is_none_or(|m| !m.hide_cursor);
  if let Some((r, c)) = cursor {
    let r = (r as usize).min(rows.saturating_sub(1)) + 1;
    let c = (c as usize).min(cols.saturating_sub(1)) + 1;
    out.push_str(&format!("\x1b[{r};{c}H"));
  }
  out.push_str(if visible { "\x1b[?25h" } else { "\x1b[?25l" });
}

#[cfg(test)]
pub fn render_full(s: &Snapshot) -> String {
  render_full_window(s, 0, s.rows as usize, s.cols as usize)
}

pub fn render_full_window(s: &Snapshot, top: usize, rows: usize, cols: usize) -> String {
  let rows = rows.min(MAX_ROWS);
  let cols = cols.min(MAX_COLS);
  let mut out = String::from("\x1b[?2026h\x1b[?25l\x1b[?7l\x1b[0m\x1b[H\x1b[2J");
  for (i, l) in s.lines.iter().skip(top).take(rows).enumerate() {
    out.push_str(&format!("\x1b[{};1H", i + 1));
    line(&mut out, l, cols);
  }
  let cursor = s.cursor.and_then(|(r, c)| {
    let rel = (r as usize).checked_sub(top)?;
    (top == 0 || rel < rows).then_some((rel as u16, c))
  });
  tail(&mut out, cursor, Some(s.modes), rows, cols);
  out.push_str("\x1b[?2026l");
  out
}

pub fn render_diff(lines: &[(usize, Line)], cursor: Option<(u16, u16)>, modes: Option<Modes>, rows: usize, cols: usize) -> String {
  let rows = rows.min(MAX_ROWS);
  let cols = cols.min(MAX_COLS);
  let mut body = String::new();
  for (i, l) in lines {
    if *i >= rows {
      continue;
    }
    body.push_str(&format!("\x1b[0m\x1b[{};1H\x1b[2K", i + 1));
    line(&mut body, l, cols);
  }
  if body.is_empty() {
    let mut out = String::new();
    tail(&mut out, cursor, modes, rows, cols);
    return out;
  }
  let mut out = String::with_capacity(body.len() + 64);
  out.push_str("\x1b[?2026h\x1b[?25l\x1b[?7l");
  out.push_str(&body);
  tail(&mut out, cursor, modes, rows, cols);
  out.push_str("\x1b[?2026l");
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn attr() -> Attr {
    Attr { fg: Color::Default, bg: Color::Default, flags: 0 }
  }

  fn no_modes() -> Modes {
    Modes { app_cursor: false, bracketed_paste: false, alt_screen: false, hide_cursor: false, mouse: Default::default() }
  }

  fn span(t: &str) -> Span {
    Span { a: attr(), t: t.into() }
  }

  fn snap(lines: Vec<Vec<Span>>) -> Snapshot {
    Snapshot {
      rows: lines.len() as u16,
      cols: 80,
      lines: lines.into_iter().map(|spans| Line { spans }).collect(),
      cursor: Some((0, 2)),
      modes: no_modes(),
      scroll_offset: 0,
      scroll_max: 0,
    }
  }

  fn escapes(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
      if c == '\x1b' {
        let mut e = String::from("\x1b");
        while let Some(&n) = it.peek() {
          e.push(n);
          it.next();
          if n.is_ascii_alphabetic() {
            break;
          }
        }
        out.push(e);
      }
    }
    out
  }

  fn only_allowed_sequences(s: &str) {
    for e in escapes(s) {
      let ok = e.starts_with("\x1b[")
        && e[2..].chars().all(|c| c.is_ascii_digit() || matches!(c, ';' | '?' | 'H' | 'J' | 'K' | 'm' | 'h' | 'l'));
      assert!(ok, "unexpected sequence {e:?} in {s:?}");
    }
    assert!(!s.chars().any(|c| c.is_control() && c != '\x1b'), "control char in {s:?}");
  }

  #[test]
  fn hostile_span_text_never_survives() {
    let hostile = [
      "a\x1b]52;c;ZWNobw==\x07b",
      "\u{9b}31mred",
      "lone\x1bESC",
      "nul\0bel\x07del\x7f",
      "c1\u{80}\u{85}\u{9f}x",
      "\x1b[2J",
      "\x1bP1$r\x1b\\",
    ];
    for h in hostile {
      let out = render_full(&snap(vec![vec![span(h)]]));
      only_allowed_sequences(&out);
      assert!(!out.contains("\x1b]"), "{out:?}");
    }
    let out = render_full(&snap(vec![vec![span("\x1b]52;c;ZWNobw==\x07")]]));
    assert!(out.contains("]52;c;ZWNobw=="));
    assert!(!out.contains('\x07'));
  }

  #[test]
  fn fragmented_escape_across_spans_is_harmless() {
    let out = render_full(&snap(vec![vec![span("x\x1b"), span("[2J"), span("\x1b"), span("]0;t\x07")]]));
    only_allowed_sequences(&out);
    let body = out.split("\x1b[1;1H").nth(1).unwrap();
    assert_eq!(escapes(body).iter().filter(|e| e.ends_with('J')).count(), 0, "{body:?}");
  }

  #[test]
  fn full_render_clears_then_draws_every_line_and_cursor() {
    let mut s = snap(vec![vec![span("one")], vec![Span { a: Attr { fg: Color::Idx(1), bg: Color::Rgb(1, 2, 3), flags: 1 | 16 }, t: "two".into() }]]);
    s.modes = Modes { app_cursor: true, ..no_modes() };
    s.cursor = Some((1, 4));
    let out = render_full(&s);
    assert!(out.starts_with("\x1b[?2026h\x1b[?25l\x1b[?7l\x1b[0m\x1b[H\x1b[2J"));
    assert!(out.contains("\x1b[1;1H\x1b[0mone\x1b[0m"));
    assert!(out.contains("\x1b[2;1H\x1b[0;1;7;38;5;1;48;2;1;2;3mtwo"));
    assert!(out.contains("\x1b[?1h") && out.contains("\x1b[?2004l"));
    assert!(out.ends_with("\x1b[2;5H\x1b[?25h\x1b[?2026l"));
  }

  #[test]
  fn mouse_reporting_is_mirrored_to_the_terminal() {
    let on = |level, encoding| {
      let mut s = snap(vec![vec![span("x")]]);
      s.modes = Modes { mouse: tmgr_ipc::api::MouseMode { level, encoding }, ..no_modes() };
      let out = render_full(&s);
      only_allowed_sequences(&out);
      out
    };
    let out = on(MouseLevel::Any, MouseEncoding::Sgr);
    assert!(out.contains("\x1b[?1006l\x1b[?1003h\x1b[?1006h"), "{out:?}");
    let out = on(MouseLevel::Press, MouseEncoding::Default);
    assert!(out.contains("\x1b[?1006l\x1b[?1000h") && !out.contains("?1006h"), "{out:?}");
    let out = on(MouseLevel::Off, MouseEncoding::Sgr);
    assert!(out.contains("\x1b[?1006l") && !out.contains("?1000h") && !out.contains("?1006h"), "{out:?}");
    let diff = render_diff(&[], Some((0, 0)), Some(Modes { mouse: tmgr_ipc::api::MouseMode { level: MouseLevel::Drag, encoding: MouseEncoding::Sgr }, ..no_modes() }), 24, 80);
    assert!(diff.contains("\x1b[?1002h") && diff.contains("\x1b[?1006h"), "{diff:?}");
  }

  #[test]
  fn diff_render_touches_only_given_rows() {
    let lines = vec![(3usize, Line { spans: vec![span("new")] })];
    let out = render_diff(&lines, Some((3, 0)), Some(Modes { hide_cursor: true, ..no_modes() }), 24, 80);
    assert!(!out.contains("\x1b[2J"));
    assert!(out.starts_with("\x1b[?2026h\x1b[?25l\x1b[?7l\x1b[0m\x1b[4;1H\x1b[2K"));
    assert!(out.contains("new"));
    assert!(out.ends_with("\x1b[?25l\x1b[?2026l"));
    only_allowed_sequences(&out);
  }

  #[test]
  fn limits_are_clamped() {
    let long = "x".repeat(2000);
    let mut s = snap((0..300).map(|_| vec![span(&long)]).collect());
    s.rows = 300;
    s.cols = 9999;
    s.cursor = Some((999, 9999));
    let out = render_full(&s);
    assert!(!out.contains("\x1b[201;1H"));
    assert!(out.contains("\x1b[200;1H"));
    assert!(!out.contains(&"x".repeat(501)));
    assert!(out.ends_with("\x1b[200;500H\x1b[?25h\x1b[?2026l"));
    let diff = render_diff(&[(500, empty_line())], None, None, 24, 80);
    assert_eq!(diff, "\x1b[?25l");
  }

  #[test]
  fn wide_chars_are_clipped_by_cell_width() {
    let mut s = snap(vec![vec![span(&"界".repeat(10))]]);
    s.cols = 10;
    assert_eq!(render_full(&s).matches('界').count(), 5);
    s.cols = 9;
    assert_eq!(render_full(&s).matches('界').count(), 4);
    s.cols = 1;
    assert_eq!(render_full(&s).matches('界').count(), 0);
    s.cols = 3;
    let mixed = snap(vec![vec![span("a界"), span("b"), span("c")]]);
    let out = render_diff(&[(0, mixed.lines[0].clone())], None, None, 1, 3);
    assert!(out.contains("a界") && !out.contains('b'), "{out:?}");
    let zero = render_diff(&[(0, Line { spans: vec![span("a\u{200b}\u{301}b")] })], None, None, 1, 2);
    assert!(zero.contains("a\u{200b}\u{301}b"), "{zero:?}");
  }

  #[test]
  fn bidi_controls_are_stripped() {
    let out = render_full(&snap(vec![vec![span("a\u{202e}b\u{200f}c\u{2066}d\u{2069}e\u{200e}f\u{202a}g\u{061c}h")]]));
    assert!(out.contains("abcdefgh"), "{out:?}");
  }

  #[test]
  fn lines_are_capped_before_retention() {
    let long = "x".repeat(900 * 1024);
    let capped = cap_line(&Line { spans: vec![span(&long), span(&long)] });
    assert_eq!(capped.spans.iter().map(|s| s.t.chars().count()).sum::<usize>(), MAX_LINE_CHARS);
    let many = cap_line(&Line { spans: (0..2000).map(|_| span("a")).collect() });
    assert_eq!(many.spans.len(), MAX_SPANS);
  }

  #[test]
  fn color_json_forms_parse() {
    let l: Line = serde_json::from_str(
      r#"[{"a":{"f":null,"b":3,"x":0},"t":"a"},{"a":{"f":[1,2,3],"b":null,"x":5},"t":"b"}]"#,
    )
    .unwrap();
    assert_eq!(l.spans[0].a.fg, Color::Default);
    assert_eq!(l.spans[0].a.bg, Color::Idx(3));
    assert_eq!(l.spans[1].a.fg, Color::Rgb(1, 2, 3));
    assert_eq!(l.spans[1].a.flags, 5);
  }

  #[test]
  fn diff_and_full_hide_cursor_sync_wrap_and_trim_default_trailing_spaces() {
    let padded = Line { spans: vec![span("> hi"), span(&" ".repeat(76))] };
    let diff = render_diff(&[(2, padded.clone())], Some((2, 4)), Some(no_modes()), 24, 80);
    assert!(diff.starts_with("\x1b[?2026h\x1b[?25l\x1b[?7l"), "{diff:?}");
    assert!(diff.ends_with("\x1b[3;5H\x1b[?25h\x1b[?2026l"), "{diff:?}");
    assert!(!diff.contains(&" ".repeat(10)), "trailing default spaces must be trimmed: {diff:?}");
    only_allowed_sequences(&diff);

    // Cursor-only diff (no rows drawn) stays unwrapped and does not emit ?25l before ?25h.
    let cursor_only = render_diff(&[], Some((2, 5)), Some(no_modes()), 24, 80);
    assert!(!cursor_only.contains("\x1b[?2026h"), "{cursor_only:?}");
    assert!(!cursor_only.contains("\x1b[?25l"), "{cursor_only:?}");
    assert!(cursor_only.ends_with("\x1b[3;6H\x1b[?25h"), "{cursor_only:?}");

    // Styled trailing spaces (non-default bg, inverse, underline) are preserved.
    let bg_span = Span { a: Attr { fg: Color::Default, bg: Color::Idx(4), flags: 0 }, t: "   ".into() };
    let inv_span = Span { a: Attr { fg: Color::Default, bg: Color::Default, flags: 16 }, t: " ".into() };
    let ul_span = Span { a: Attr { fg: Color::Default, bg: Color::Default, flags: 8 }, t: " ".into() };
    let styled = Line { spans: vec![span("hi"), bg_span, span("   ")] };
    let styled_out = render_diff(&[(0, styled)], Some((0, 2)), Some(no_modes()), 24, 80);
    assert!(styled_out.contains("48;5;4m   \x1b[0m"), "{styled_out:?}");
    let inv_out = render_diff(&[(0, Line { spans: vec![span("hi"), inv_span, span("  ")] })], Some((0, 2)), Some(no_modes()), 24, 80);
    assert!(inv_out.contains(";7m \x1b[0m"), "{inv_out:?}");
    let ul_out = render_diff(&[(0, Line { spans: vec![span("hi"), ul_span, span("  ")] })], Some((0, 2)), Some(no_modes()), 24, 80);
    assert!(ul_out.contains(";4m \x1b[0m"), "{ul_out:?}");

    // Full render also wraps in sync update + cursor hide + DECAWM off and trims trailing default spaces.
    let full = render_full(&snap(vec![padded.spans]));
    assert!(full.starts_with("\x1b[?2026h\x1b[?25l\x1b[?7l\x1b[0m\x1b[H\x1b[2J"), "{full:?}");
    assert!(full.ends_with("\x1b[1;3H\x1b[?25h\x1b[?2026l"), "{full:?}");
    assert!(!full.contains(&" ".repeat(10)), "{full:?}");
    only_allowed_sequences(&full);
  }

  #[test]
  fn bottom_row_full_width_and_zero_width_overflow_fixture_disable_decawm() {
    // Overflow-direction width fixture: a full-width bottom row ending with a char Rust
    // unicode-width counts as 0 (U+FE0F variation selector) that an older provider may treat
    // as width 1. Disabling DECAWM (?7l) ensures writing the bottom row never wraps/scrolls.
    let footer = Line { spans: vec![span(&format!("{}⚠\u{fe0f}", "─".repeat(9)))] };
    let diff = render_diff(&[(23, footer.clone())], Some((20, 4)), Some(no_modes()), 24, 10);
    assert!(diff.starts_with("\x1b[?2026h\x1b[?25l\x1b[?7l\x1b[0m\x1b[24;1H\x1b[2K"), "{diff:?}");
    assert!(diff.contains("⚠\u{fe0f}"), "{diff:?}");
    assert!(diff.ends_with("\x1b[21;5H\x1b[?25h\x1b[?2026l"), "{diff:?}");
    only_allowed_sequences(&diff);

    let mut s = snap((0..24).map(|_| vec![span("line")]).collect());
    s.cols = 10;
    s.lines[23] = footer;
    s.cursor = Some((20, 4));
    let full = render_full(&s);
    assert!(full.starts_with("\x1b[?2026h\x1b[?25l\x1b[?7l\x1b[0m\x1b[H\x1b[2J"), "{full:?}");
    assert!(full.contains("\x1b[24;1H"), "{full:?}");
    assert!(full.ends_with("\x1b[21;5H\x1b[?25h\x1b[?2026l"), "{full:?}");
    only_allowed_sequences(&full);
  }
}
