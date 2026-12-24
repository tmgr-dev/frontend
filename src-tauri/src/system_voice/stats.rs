#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

const DB_FILE_NAME: &str = "system-voice-stats.db";
const DAY_MS: i64 = 86_400_000;
pub const MAX_HISTORY_ROWS: usize = 2_000;
pub const MAX_PREVIEW_CHARS: usize = 2_000;
pub const BASELINE_WPM: f64 = 40.0;
const RECENT_LIMIT: usize = 20;
const TOP_APPS_LIMIT: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct DictationEventInput {
  pub ts: i64,
  pub word_count: u32,
  pub duration_ms: u64,
  pub infer_ms: u64,
  pub target_app: Option<String>,
  pub model: Option<String>,
  pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppBreakdown {
  pub app: String,
  pub words: u64,
  pub sessions: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelBreakdown {
  pub model: String,
  pub words: u64,
  pub sessions: u64,
  pub avg_infer_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentDictation {
  pub id: i64,
  pub ts: i64,
  pub target_app: Option<String>,
  pub model: Option<String>,
  pub word_count: u32,
  pub duration_ms: u64,
  pub text_preview: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationStats {
  pub period: String,
  pub total_words: u64,
  pub total_sessions: u64,
  pub total_duration_ms: u64,
  pub avg_wpm: u32,
  pub time_saved_ms: u64,
  pub streak_days: u32,
  pub top_apps: Vec<AppBreakdown>,
  pub by_model: Vec<ModelBreakdown>,
  pub recent: Vec<RecentDictation>,
}

pub fn count_words(text: &str) -> u32 {
  text.split_whitespace().count() as u32
}

pub fn now_epoch_ms() -> i64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_millis() as i64)
    .unwrap_or(0)
}

pub fn stats_db_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
  app
    .path()
    .app_data_dir()
    .map(|d| d.join(DB_FILE_NAME))
    .map_err(|e| e.to_string())
}

fn truncate_preview(text: &str) -> String {
  text.chars().take(MAX_PREVIEW_CHARS).collect()
}

fn clean_opt(value: Option<&str>) -> Option<&str> {
  value.map(str::trim).filter(|s| !s.is_empty())
}

fn period_since_ms(period: &str, now_ms: i64) -> Result<Option<i64>, String> {
  match period {
    "today" => Ok(Some(now_ms - now_ms.rem_euclid(DAY_MS))),
    "7d" => Ok(Some(now_ms - 7 * DAY_MS)),
    "30d" => Ok(Some(now_ms - 30 * DAY_MS)),
    "all" => Ok(None),
    _ => Err(format!("unsupported stats period: {period}")),
  }
}

pub fn compute_avg_wpm(total_words: u64, total_duration_ms: u64) -> u32 {
  if total_words == 0 || total_duration_ms == 0 {
    return 0;
  }
  ((total_words as f64) / (total_duration_ms as f64 / 60_000.0)).round() as u32
}

pub fn compute_time_saved_ms(total_words: u64, total_duration_ms: u64) -> u64 {
  if total_words == 0 {
    return 0;
  }
  let typing_ms = (total_words as f64 / BASELINE_WPM) * 60_000.0;
  (typing_ms - total_duration_ms as f64).max(0.0).round() as u64
}

fn compute_streak_days(days: &HashSet<i64>, now_ms: i64) -> u32 {
  let today = now_ms.div_euclid(DAY_MS);
  let mut cursor = if days.contains(&today) {
    today
  } else if days.contains(&(today - 1)) {
    today - 1
  } else {
    return 0;
  };
  let mut streak = 0u32;
  while days.contains(&cursor) {
    streak += 1;
    cursor -= 1;
  }
  streak
}

pub struct StatsStore {
  conn: Connection,
}

impl StatsStore {
  pub fn open(path: &Path) -> Result<Self, String> {
    if let Some(parent) = path.parent() {
      std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    conn
      .execute_batch("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 3000;")
      .map_err(|e| e.to_string())?;
    Self::init(conn)
  }

  #[cfg(test)]
  pub fn open_in_memory() -> Result<Self, String> {
    let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
    Self::init(conn)
  }

  fn init(conn: Connection) -> Result<Self, String> {
    conn
      .execute_batch(
        "CREATE TABLE IF NOT EXISTS dictation_events (
          id INTEGER PRIMARY KEY AUTOINCREMENT,
          ts INTEGER NOT NULL,
          word_count INTEGER NOT NULL,
          duration_ms INTEGER NOT NULL,
          infer_ms INTEGER NOT NULL,
          target_app TEXT,
          model TEXT,
          text_preview TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_dictation_events_ts ON dictation_events(ts DESC);",
      )
      .map_err(|e| e.to_string())?;
    Ok(Self { conn })
  }

  pub fn record(&self, event: &DictationEventInput) -> Result<(), String> {
    self.record_with_cap(event, MAX_HISTORY_ROWS)
  }

  fn record_with_cap(&self, event: &DictationEventInput, max_rows: usize) -> Result<(), String> {
    let preview = truncate_preview(&event.text);
    let target_app = clean_opt(event.target_app.as_deref());
    let model = clean_opt(event.model.as_deref());
    self
      .conn
      .execute(
        "INSERT INTO dictation_events (ts, word_count, duration_ms, infer_ms, target_app, model, text_preview)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
          event.ts,
          event.word_count as i64,
          event.duration_ms as i64,
          event.infer_ms as i64,
          target_app,
          model,
          preview,
        ],
      )
      .map_err(|e| e.to_string())?;
    self
      .conn
      .execute(
        "DELETE FROM dictation_events
         WHERE id NOT IN (
           SELECT id FROM dictation_events ORDER BY ts DESC, id DESC LIMIT ?1
         )",
        params![max_rows as i64],
      )
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn clear(&self) -> Result<(), String> {
    self
      .conn
      .execute("DELETE FROM dictation_events", [])
      .map_err(|e| e.to_string())?;
    Ok(())
  }

  pub fn query_stats(&self, period: &str, now_ms: i64) -> Result<DictationStats, String> {
    let since_ms = period_since_ms(period, now_ms)?;
    let (total_words, total_sessions, total_duration_ms): (u64, u64, u64) = match since_ms {
      Some(since) => self
        .conn
        .query_row(
          "SELECT COALESCE(SUM(word_count), 0), COUNT(*), COALESCE(SUM(duration_ms), 0)
           FROM dictation_events WHERE ts >= ?1",
          params![since],
          |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64, row.get::<_, i64>(2)? as u64)),
        )
        .map_err(|e| e.to_string())?,
      None => self
        .conn
        .query_row(
          "SELECT COALESCE(SUM(word_count), 0), COUNT(*), COALESCE(SUM(duration_ms), 0)
           FROM dictation_events",
          [],
          |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64, row.get::<_, i64>(2)? as u64)),
        )
        .map_err(|e| e.to_string())?,
    };

    let mut day_stmt = self
      .conn
      .prepare("SELECT ts FROM dictation_events")
      .map_err(|e| e.to_string())?;
    let days: HashSet<i64> = day_stmt
      .query_map([], |row| row.get::<_, i64>(0))
      .map_err(|e| e.to_string())?
      .filter_map(Result::ok)
      .map(|ts| ts.div_euclid(DAY_MS))
      .collect();
    let streak_days = compute_streak_days(&days, now_ms);

    let top_apps = self.query_top_apps(since_ms)?;
    let by_model = self.query_by_model(since_ms)?;
    let recent = self.query_recent(since_ms)?;

    Ok(DictationStats {
      period: period.to_owned(),
      total_words,
      total_sessions,
      total_duration_ms,
      avg_wpm: compute_avg_wpm(total_words, total_duration_ms),
      time_saved_ms: compute_time_saved_ms(total_words, total_duration_ms),
      streak_days,
      top_apps,
      by_model,
      recent,
    })
  }

  fn query_top_apps(&self, since_ms: Option<i64>) -> Result<Vec<AppBreakdown>, String> {
    let sql = if since_ms.is_some() {
      "SELECT COALESCE(NULLIF(TRIM(target_app), ''), 'Unknown') AS app,
              COALESCE(SUM(word_count), 0) AS words,
              COUNT(*) AS sessions
       FROM dictation_events
       WHERE ts >= ?1
       GROUP BY app
       ORDER BY words DESC, sessions DESC, app ASC
       LIMIT ?2"
    } else {
      "SELECT COALESCE(NULLIF(TRIM(target_app), ''), 'Unknown') AS app,
              COALESCE(SUM(word_count), 0) AS words,
              COUNT(*) AS sessions
       FROM dictation_events
       GROUP BY app
       ORDER BY words DESC, sessions DESC, app ASC
       LIMIT ?1"
    };
    let mut stmt = self.conn.prepare(sql).map_err(|e| e.to_string())?;
    let map_row = |row: &rusqlite::Row<'_>| {
      Ok(AppBreakdown {
        app: row.get(0)?,
        words: row.get::<_, i64>(1)? as u64,
        sessions: row.get::<_, i64>(2)? as u64,
      })
    };
    let rows = if let Some(since) = since_ms {
      stmt
        .query_map(params![since, TOP_APPS_LIMIT as i64], map_row)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
    } else {
      stmt
        .query_map(params![TOP_APPS_LIMIT as i64], map_row)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
    };
    rows.map_err(|e| e.to_string())
  }

  fn query_by_model(&self, since_ms: Option<i64>) -> Result<Vec<ModelBreakdown>, String> {
    let sql = if since_ms.is_some() {
      "SELECT COALESCE(NULLIF(TRIM(model), ''), 'unknown') AS model,
              COALESCE(SUM(word_count), 0) AS words,
              COUNT(*) AS sessions,
              CAST(ROUND(AVG(infer_ms)) AS INTEGER) AS avg_infer_ms
       FROM dictation_events
       WHERE ts >= ?1
       GROUP BY model
       ORDER BY words DESC, sessions DESC, model ASC"
    } else {
      "SELECT COALESCE(NULLIF(TRIM(model), ''), 'unknown') AS model,
              COALESCE(SUM(word_count), 0) AS words,
              COUNT(*) AS sessions,
              CAST(ROUND(AVG(infer_ms)) AS INTEGER) AS avg_infer_ms
       FROM dictation_events
       GROUP BY model
       ORDER BY words DESC, sessions DESC, model ASC"
    };
    let mut stmt = self.conn.prepare(sql).map_err(|e| e.to_string())?;
    let map_row = |row: &rusqlite::Row<'_>| {
      Ok(ModelBreakdown {
        model: row.get(0)?,
        words: row.get::<_, i64>(1)? as u64,
        sessions: row.get::<_, i64>(2)? as u64,
        avg_infer_ms: row.get::<_, i64>(3)?.max(0) as u64,
      })
    };
    let rows = if let Some(since) = since_ms {
      stmt
        .query_map(params![since], map_row)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
    } else {
      stmt
        .query_map([], map_row)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
    };
    rows.map_err(|e| e.to_string())
  }

  fn query_recent(&self, since_ms: Option<i64>) -> Result<Vec<RecentDictation>, String> {
    let sql = if since_ms.is_some() {
      "SELECT id, ts, target_app, model, word_count, duration_ms, COALESCE(text_preview, '')
       FROM dictation_events
       WHERE ts >= ?1
       ORDER BY ts DESC, id DESC
       LIMIT ?2"
    } else {
      "SELECT id, ts, target_app, model, word_count, duration_ms, COALESCE(text_preview, '')
       FROM dictation_events
       ORDER BY ts DESC, id DESC
       LIMIT ?1"
    };
    let mut stmt = self.conn.prepare(sql).map_err(|e| e.to_string())?;
    let map_row = |row: &rusqlite::Row<'_>| {
      Ok(RecentDictation {
        id: row.get(0)?,
        ts: row.get(1)?,
        target_app: row.get(2)?,
        model: row.get(3)?,
        word_count: row.get::<_, i64>(4)?.max(0) as u32,
        duration_ms: row.get::<_, i64>(5)?.max(0) as u64,
        text_preview: row.get(6)?,
      })
    };
    let rows = if let Some(since) = since_ms {
      stmt
        .query_map(params![since, RECENT_LIMIT as i64], map_row)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
    } else {
      stmt
        .query_map(params![RECENT_LIMIT as i64], map_row)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
    };
    rows.map_err(|e| e.to_string())
  }
}

pub fn query_for_app<R: Runtime>(app: &AppHandle<R>, period: &str) -> Result<DictationStats, String> {
  let path = stats_db_path(app)?;
  let store = StatsStore::open(&path)?;
  store.query_stats(period, now_epoch_ms())
}

pub fn clear_for_app<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
  let path = stats_db_path(app)?;
  let store = StatsStore::open(&path)?;
  store.clear()
}

#[cfg(test)]
mod tests {
  use super::*;

  const BASE_DAY_MS: i64 = 20_000 * DAY_MS + 12 * 3_600_000;

  fn ev(ts: i64, words: u32, duration_ms: u64, infer_ms: u64, app: Option<&str>, model: Option<&str>, text: &str) -> DictationEventInput {
    DictationEventInput {
      ts,
      word_count: words,
      duration_ms,
      infer_ms,
      target_app: app.map(str::to_owned),
      model: model.map(str::to_owned),
      text: text.to_owned(),
    }
  }

  #[test]
  fn time_saved_and_wpm_calculations() {
    assert_eq!(compute_avg_wpm(0, 10_000), 0);
    assert_eq!(compute_avg_wpm(10, 0), 0);
    assert_eq!(compute_avg_wpm(80, 30_000), 160);
    // 80 words at 40 WPM takes 120_000 ms; speaking took 30_000 ms => saved 90_000 ms
    assert_eq!(compute_time_saved_ms(80, 30_000), 90_000);
    // slower than 40 WPM clamps to 0
    assert_eq!(compute_time_saved_ms(10, 60_000), 0);
    assert_eq!(compute_time_saved_ms(0, 5_000), 0);
    assert_eq!(count_words("  hello   world\nfrom rust "), 4);
  }

  #[test]
  fn period_filtering_works_for_today_7d_30d_all_and_rejects_invalid() {
    let store = StatsStore::open_in_memory().unwrap();
    store
      .record(&ev(BASE_DAY_MS - 1_000, 40, 15_000, 300, Some("Cursor"), Some("whisper-base"), "today"))
      .unwrap();
    store
      .record(&ev(BASE_DAY_MS - 3 * DAY_MS, 60, 20_000, 400, Some("Slack"), Some("whisper-base"), "three days ago"))
      .unwrap();
    store
      .record(&ev(BASE_DAY_MS - 15 * DAY_MS, 80, 30_000, 500, Some("Mail"), Some("gigaam-v3"), "fifteen days ago"))
      .unwrap();
    store
      .record(&ev(BASE_DAY_MS - 45 * DAY_MS, 100, 40_000, 600, Some("Notes"), Some("gigaam-v3"), "old"))
      .unwrap();

    let today = store.query_stats("today", BASE_DAY_MS).unwrap();
    assert_eq!(today.total_words, 40);
    assert_eq!(today.total_sessions, 1);

    let week = store.query_stats("7d", BASE_DAY_MS).unwrap();
    assert_eq!(week.total_words, 100);
    assert_eq!(week.total_sessions, 2);

    let month = store.query_stats("30d", BASE_DAY_MS).unwrap();
    assert_eq!(month.total_words, 180);
    assert_eq!(month.total_sessions, 3);

    let all = store.query_stats("all", BASE_DAY_MS).unwrap();
    assert_eq!(all.total_words, 280);
    assert_eq!(all.total_sessions, 4);

    assert!(store.query_stats("90d", BASE_DAY_MS).is_err());
  }

  #[test]
  fn streak_counts_consecutive_days_up_to_today_or_yesterday() {
    let store = StatsStore::open_in_memory().unwrap();
    assert_eq!(store.query_stats("all", BASE_DAY_MS).unwrap().streak_days, 0);

    // Yesterday and day before => streak of 2 even before dictating today
    store
      .record(&ev(BASE_DAY_MS - DAY_MS, 10, 5_000, 200, Some("Slack"), Some("m1"), "y"))
      .unwrap();
    store
      .record(&ev(BASE_DAY_MS - 2 * DAY_MS, 10, 5_000, 200, Some("Slack"), Some("m1"), "y2"))
      .unwrap();
    // Gap at -3d, activity at -4d should not be included
    store
      .record(&ev(BASE_DAY_MS - 4 * DAY_MS, 10, 5_000, 200, Some("Slack"), Some("m1"), "old"))
      .unwrap();
    assert_eq!(store.query_stats("today", BASE_DAY_MS).unwrap().streak_days, 2);

    // Adding today extends streak to 3
    store
      .record(&ev(BASE_DAY_MS - 1_000, 10, 5_000, 200, Some("Slack"), Some("m1"), "today"))
      .unwrap();
    assert_eq!(store.query_stats("today", BASE_DAY_MS).unwrap().streak_days, 3);
  }

  #[test]
  fn top_apps_and_by_model_breakdowns() {
    let store = StatsStore::open_in_memory().unwrap();
    for (idx, (app, words)) in [
      ("Cursor", 120),
      ("Slack", 90),
      ("Telegram", 80),
      ("Mail", 70),
      ("Notes", 60),
      ("Safari", 50),
      ("Terminal", 40),
    ]
    .iter()
    .enumerate()
    {
      let model = if idx % 2 == 0 { "gigaam-v3" } else { "whisper-base" };
      let infer = if idx % 2 == 0 { 200 } else { 500 };
      store
        .record(&ev(BASE_DAY_MS - (idx as i64 * 1_000), *words, 10_000, infer, Some(app), Some(model), "hi"))
        .unwrap();
    }

    let stats = store.query_stats("all", BASE_DAY_MS).unwrap();
    assert_eq!(stats.top_apps.len(), TOP_APPS_LIMIT);
    assert_eq!(stats.top_apps[0], AppBreakdown { app: "Cursor".into(), words: 120, sessions: 1 });
    assert_eq!(stats.top_apps[5], AppBreakdown { app: "Safari".into(), words: 50, sessions: 1 });

    assert_eq!(stats.by_model.len(), 2);
    assert_eq!(
      stats.by_model[0],
      ModelBreakdown { model: "gigaam-v3".into(), words: 300, sessions: 4, avg_infer_ms: 200 }
    );
    assert_eq!(
      stats.by_model[1],
      ModelBreakdown { model: "whisper-base".into(), words: 210, sessions: 3, avg_infer_ms: 500 }
    );
  }

  #[test]
  fn recent_is_limited_to_twenty_and_preview_is_capped() {
    let store = StatsStore::open_in_memory().unwrap();
    let long_text = "я".repeat(MAX_PREVIEW_CHARS + 500);
    for i in 0..25 {
      let txt = if i == 24 { long_text.as_str() } else { "short" };
      store
        .record(&ev(BASE_DAY_MS + i * 1_000, 5, 2_000, 100, Some("Cursor"), Some("m1"), txt))
        .unwrap();
    }

    let stats = store.query_stats("all", BASE_DAY_MS + 30_000).unwrap();
    assert_eq!(stats.recent.len(), RECENT_LIMIT);
    assert_eq!(stats.recent[0].ts, BASE_DAY_MS + 24_000);
    assert_eq!(stats.recent[0].text_preview.chars().count(), MAX_PREVIEW_CHARS);
    assert_eq!(stats.recent[19].ts, BASE_DAY_MS + 5_000);
  }

  #[test]
  fn history_cap_trims_oldest_rows_and_clear_empties_db() {
    let store = StatsStore::open_in_memory().unwrap();
    for i in 0..8 {
      store
        .record_with_cap(
          &ev(BASE_DAY_MS + i * 1_000, 10, 3_000, 150, Some("Notes"), Some("m1"), &format!("msg-{i}")),
          5,
        )
        .unwrap();
    }
    let stats = store.query_stats("all", BASE_DAY_MS + 20_000).unwrap();
    assert_eq!(stats.total_sessions, 5);
    assert_eq!(stats.recent.first().unwrap().text_preview, "msg-7");
    assert_eq!(stats.recent.last().unwrap().text_preview, "msg-3");

    store.clear().unwrap();
    let cleared = store.query_stats("all", BASE_DAY_MS + 20_000).unwrap();
    assert_eq!(cleared.total_sessions, 0);
    assert_eq!(cleared.total_words, 0);
    assert!(cleared.recent.is_empty());
  }

  #[test]
  fn disk_store_persists_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("nested").join(DB_FILE_NAME);
    {
      let store = StatsStore::open(&db).unwrap();
      store
        .record(&ev(BASE_DAY_MS, 25, 10_000, 250, Some("Telegram"), Some("gigaam-v3"), "hello world"))
        .unwrap();
    }
    let reopened = StatsStore::open(&db).unwrap();
    let stats = reopened.query_stats("all", BASE_DAY_MS + 5_000).unwrap();
    assert_eq!(stats.total_words, 25);
    assert_eq!(stats.total_sessions, 1);
    assert_eq!(stats.recent[0].text_preview, "hello world");
  }
}
