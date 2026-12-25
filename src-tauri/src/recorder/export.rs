use chrono::{DateTime, TimeZone};

use super::store::{Note, RecordingMeta, Segment, Speaker};

pub fn timecode(ms: u64) -> String {
  let total = ms / 1000;
  let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
  if h > 0 {
    format!("{h}:{m:02}:{s:02}")
  } else {
    format!("{m:02}:{s:02}")
  }
}

fn label(speaker: Speaker) -> &'static str {
  match speaker {
    Speaker::You => "You",
    Speaker::Others => "Others",
  }
}

fn one_line(text: &str) -> String {
  text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn escape(text: &str) -> String {
  let mut out = String::with_capacity(text.len());
  for c in one_line(text).chars() {
    if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '~') {
      out.push('\\');
    }
    out.push(c);
  }
  out
}

pub fn to_txt(segments: &[Segment]) -> String {
  segments
    .iter()
    .map(|s| {
      format!(
        "[{}] {}: {}\n",
        timecode(s.start_ms),
        label(s.speaker),
        one_line(&s.text)
      )
    })
    .collect()
}

fn note_label(note: &Note) -> String {
  match &note.tag {
    Some(tag) => format!("[{}] ({tag})", timecode(note.t_ms)),
    None => format!("[{}]", timecode(note.t_ms)),
  }
}

pub fn to_markdown(meta: &RecordingMeta, segments: &[Segment], notes: &[Note]) -> String {
  render_markdown(meta, segments, notes, &chrono::Local)
}

fn render_markdown<Tz: TimeZone>(meta: &RecordingMeta, segments: &[Segment], notes: &[Note], tz: &Tz) -> String
where
  Tz::Offset: std::fmt::Display,
{
  let mut notes: Vec<&Note> = notes.iter().collect();
  notes.sort_by_key(|n| n.t_ms);
  let mut out = format!("# {}\n\n", escape(&meta.title));
  if let Some(date) = DateTime::from_timestamp_millis(meta.started_at) {
    out.push_str(&format!(
      "- Date: {}\n",
      date.with_timezone(tz).format("%Y-%m-%d %H:%M")
    ));
  }
  out.push_str(&format!("- Duration: {}\n", timecode(meta.duration_ms)));
  if !notes.is_empty() {
    out.push_str("\n## Notes\n\n");
    for n in &notes {
      out.push_str(&format!("- {}: {}\n", note_label(n), escape(&n.text)));
    }
  }
  out.push_str("\n## Transcript\n\n");
  let mut pending = notes.iter().peekable();
  let note_line = |n: &Note| format!("> Note {}: {}\n\n", note_label(n), escape(&n.text));
  for seg in segments {
    while let Some(n) = pending.next_if(|n| n.t_ms < seg.start_ms) {
      out.push_str(&note_line(n));
    }
    out.push_str(&format!(
      "**[{}] {}:** {}\n\n",
      timecode(seg.start_ms),
      label(seg.speaker),
      escape(&seg.text)
    ));
  }
  for n in pending {
    out.push_str(&note_line(n));
  }
  out
}

pub fn file_name(title: &str, ext: &str) -> String {
  let cleaned: String = title
    .chars()
    .map(|c| {
      if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
        '_'
      } else {
        c
      }
    })
    .collect();
  let stem: String = cleaned.trim().trim_matches('.').chars().take(80).collect();
  let stem = stem.trim().trim_end_matches('.');
  format!("{}.{ext}", if stem.is_empty() { "meeting" } else { stem })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::recorder::store::Status;

  fn meta(title: &str, duration_ms: u64) -> RecordingMeta {
    RecordingMeta {
      id: "aaaaaaaa-0000-4000-8000-000000000001".into(),
      title: title.into(),
      started_at: 1_796_567_400_000,
      ended_at: None,
      duration_ms,
      status: Status::Done,
      model: None,
      language: None,
      has_audio: true,
      error: None,
      system_silent: false,
      resumable: false,
      muted_ranges: Vec::new(),
    }
  }

  fn seg(start_ms: u64, speaker: Speaker, text: &str) -> Segment {
    Segment {
      start_ms,
      end_ms: start_ms + 1000,
      speaker,
      text: text.into(),
    }
  }

  fn note(t_ms: u64, text: &str, tag: Option<&str>) -> Note {
    Note {
      t_ms,
      text: text.into(),
      tag: tag.map(str::to_owned),
    }
  }

  #[test]
  fn timecodes_switch_to_hours_after_one_hour() {
    assert_eq!(timecode(0), "00:00");
    assert_eq!(timecode(65_999), "01:05");
    assert_eq!(timecode(3_599_000), "59:59");
    assert_eq!(timecode(3_600_000), "1:00:00");
    assert_eq!(timecode(37_325_000), "10:22:05");
  }

  #[test]
  fn txt_is_one_line_per_segment_in_the_import_format() {
    let segs = [
      seg(1000, Speaker::You, " Hello\nthere "),
      seg(3_725_000, Speaker::Others, "Over an hour"),
    ];
    assert_eq!(
      to_txt(&segs),
      "[00:01] You: Hello there\n[1:02:05] Others: Over an hour\n"
    );
    assert_eq!(to_txt(&[]), "");
  }

  #[test]
  fn markdown_golden_with_notes_inline_and_hour_timecodes() {
    let segs = [
      seg(1000, Speaker::You, "Let's start"),
      seg(10_000, Speaker::Others, "Budget is *fixed*"),
      seg(3_700_000, Speaker::You, "Late point"),
    ];
    let notes = [
      note(3_650_000, "check <b>this</b>", None),
      note(9_000, "ask for [numbers]", Some("task")),
      note(4_000_000, "tail note", Some("dig")),
    ];
    let md = render_markdown(&meta("Weekly #1", 4_000_000), &segs, &notes, &chrono::Utc);
    let expected = "# Weekly \\#1

- Date: 2026-12-06 14:30
- Duration: 1:06:40

## Notes

- [00:09] (task): ask for \\[numbers\\]
- [1:00:50]: check \\<b\\>this\\</b\\>
- [1:06:40] (dig): tail note

## Transcript

**[00:01] You:** Let's start

> Note [00:09] (task): ask for \\[numbers\\]

**[00:10] Others:** Budget is \\*fixed\\*

> Note [1:00:50]: check \\<b\\>this\\</b\\>

**[1:01:40] You:** Late point

> Note [1:06:40] (dig): tail note

";
    assert_eq!(md, expected);
  }

  #[test]
  fn markdown_without_notes_has_no_notes_section() {
    let md = render_markdown(&meta("Plain", 59_000), &[seg(0, Speaker::You, "Hi")], &[], &chrono::Utc);
    assert!(!md.contains("## Notes"));
    assert!(md.contains("- Duration: 00:59\n"));
    assert!(md.ends_with("**[00:00] You:** Hi\n\n"));
  }

  #[test]
  fn default_file_names_are_sanitised() {
    assert_eq!(file_name("Weekly: Q4/Plan?", "md"), "Weekly_ Q4_Plan_.md");
    assert_eq!(file_name("  ..  ", "txt"), "meeting.txt");
    assert_eq!(file_name("../../etc/passwd", "md"), "_.._etc_passwd.md");
    assert!(file_name(&"x".repeat(300), "md").len() <= 83);
    assert_eq!(file_name("Встреча", "txt"), "Встреча.txt");
  }
}
