use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use tmgr_ipc::decisions::{
  ActorNoiseStat, BucketLatencyStat, CardIn, DecisionStats, ReopenRateStat, Source, PRIORITIES,
};

use super::{now_ms, sql_err, Store};

const DAY_MS: i64 = 24 * 3600 * 1000;
const IGNORED_GRACE_MS: i64 = 24 * 3600 * 1000;
const NOISY_ACTOR_LIMIT: i64 = 20;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS decision_events(
  id INTEGER PRIMARY KEY,
  ts INTEGER NOT NULL,
  card_id TEXT NOT NULL,
  entity_key TEXT,
  event TEXT NOT NULL CHECK(event IN('created','deduplicated','bucket_changed','owner_replied','answered','dismissed','deferred','auto_closed','auto_expired','reopened','cancelled')),
  actor TEXT NOT NULL CHECK(length(actor)<=80),
  reason TEXT CHECK(reason IS NULL OR (length(reason)<=40 AND reason NOT GLOB '*[^a-z0-9_]*')),
  text_len INTEGER,
  latency_ms INTEGER,
  from_bucket INTEGER,
  to_bucket INTEGER,
  dedupe_key TEXT UNIQUE
);
CREATE INDEX IF NOT EXISTS de_card ON decision_events(card_id, event);
CREATE INDEX IF NOT EXISTS de_ts ON decision_events(ts);
CREATE TRIGGER IF NOT EXISTS decision_events_no_update
BEFORE UPDATE ON decision_events
BEGIN
  SELECT RAISE(ABORT, 'decision_events is append-only');
END;
CREATE TRIGGER IF NOT EXISTS decision_events_no_delete
BEFORE DELETE ON decision_events
BEGIN
  SELECT RAISE(ABORT, 'decision_events is append-only');
END;
";

pub(super) struct DecisionEventIn<'a> {
  pub ts: i64,
  pub card_id: &'a str,
  pub entity_key: Option<&'a str>,
  pub event: &'a str,
  pub actor: &'a str,
  pub reason: Option<&'a str>,
  pub text_len: Option<i64>,
  pub latency_ms: Option<i64>,
  pub from_bucket: Option<i64>,
  pub to_bucket: Option<i64>,
  pub dedupe_key: Option<&'a str>,
}

pub(super) fn sanitize_actor(raw: &str) -> String {
  let trimmed = raw.trim();
  let s = if trimmed.is_empty() { "unknown" } else { trimmed };
  s.chars().take(80).collect()
}

pub(super) fn sanitize_reason(raw: Option<&str>) -> Option<String> {
  let raw = raw?.trim();
  if raw.is_empty() {
    return None;
  }
  if raw.len() <= 40 && raw.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
    Some(raw.to_owned())
  } else {
    Some("other".to_owned())
  }
}

pub(super) fn priority_bucket(priority: &Option<String>) -> i64 {
  priority
    .as_deref()
    .and_then(|p| PRIORITIES.iter().position(|known| *known == p))
    .unwrap_or(2) as i64
}

fn bucket_label(bucket: i64) -> String {
  usize::try_from(bucket)
    .ok()
    .and_then(|idx| PRIORITIES.get(idx))
    .copied()
    .unwrap_or("medium")
    .to_owned()
}

pub(super) fn agent_actor_of(source: &Source) -> String {
  let name = source.agent.trim();
  let name = if name.is_empty() { "unknown" } else { name };
  let raw = match source.session.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
    Some(sess) => format!("agent:{name}:{sess}"),
    None => format!("agent:{name}"),
  };
  sanitize_actor(&raw)
}

pub(super) fn entity_key_of(card: &CardIn) -> Option<String> {
  card
    .key
    .as_deref()
    .or(card.links.task.as_deref())
    .or(card.links.pr.as_deref())
    .map(str::trim)
    .filter(|s| !s.is_empty())
    .map(str::to_owned)
}

pub(super) fn card_text_len(card: &CardIn) -> i64 {
  let len = card.title.chars().count()
    + card.question.as_deref().map_or(0, |s| s.chars().count())
    + card.context.as_deref().map_or(0, |s| s.chars().count());
  len as i64
}

pub(super) fn card_created_ms(conn: &Connection, card_id: &str) -> Option<i64> {
  conn.query_row("SELECT created_ms FROM cards WHERE id=?1", [card_id], |r| r.get(0)).optional().ok().flatten()
}

pub(super) fn record_decision_event(conn: &Connection, ev: &DecisionEventIn<'_>) {
  let actor = sanitize_actor(ev.actor);
  let reason = sanitize_reason(ev.reason);
  if let Err(e) = conn.execute(
    "INSERT OR IGNORE INTO decision_events(
       ts, card_id, entity_key, event, actor, reason, text_len, latency_ms, from_bucket, to_bucket, dedupe_key
     ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    params![
      ev.ts,
      ev.card_id,
      ev.entity_key,
      ev.event,
      actor,
      reason,
      ev.text_len,
      ev.latency_ms,
      ev.from_bucket,
      ev.to_bucket,
      ev.dedupe_key,
    ],
  ) {
    eprintln!("decision_events log skipped for {} ({}): {e}", ev.card_id, ev.event);
  }
}

fn median(values: &mut [i64]) -> Option<i64> {
  if values.is_empty() {
    return None;
  }
  values.sort_unstable();
  let mid = values.len() / 2;
  if values.len() % 2 == 1 {
    Some(values[mid])
  } else {
    Some((values[mid - 1] + values[mid]) / 2)
  }
}

impl Store {
  pub fn stats(&self, days: u32) -> Result<DecisionStats, String> {
    self.stats_at(days, now_ms())
  }

  pub fn stats_at(&self, days: u32, now: i64) -> Result<DecisionStats, String> {
    let days = days.clamp(1, 365);
    let since_ms = now.saturating_sub(i64::from(days) * DAY_MS);
    let ignored_cutoff_ms = now.saturating_sub(IGNORED_GRACE_MS);

    // 1. Top noisy actors
    let mut noisy_stmt = self
      .conn
      .prepare(
        "WITH card_creators AS (
           SELECT card_id, actor AS creator_actor
           FROM decision_events
           WHERE event = 'created'
         ),
         actor_stats AS (
           SELECT actor, 1 AS cards, 0 AS deduplicated, 0 AS owner_decide_yourself, 0 AS auto_expired
           FROM decision_events
           WHERE event = 'created' AND ts >= ?1
           UNION ALL
           SELECT actor, 0, 1, 0, 0
           FROM decision_events
           WHERE event = 'deduplicated' AND ts >= ?1
           UNION ALL
           SELECT COALESCE(cc.creator_actor, 'legacy:unknown'), 0, 0, 1, 0
           FROM decision_events de
           LEFT JOIN card_creators cc ON cc.card_id = de.card_id
           WHERE de.ts >= ?1 AND de.reason IN ('owner_decide_yourself', 'decide_yourself')
           UNION ALL
           SELECT COALESCE(cc.creator_actor, 'legacy:unknown'), 0, 0, 0, 1
           FROM decision_events de
           LEFT JOIN card_creators cc ON cc.card_id = de.card_id
           WHERE de.ts >= ?1 AND de.event = 'auto_expired'
         )
         SELECT actor,
                SUM(cards) AS cards,
                SUM(deduplicated) AS deduplicated,
                SUM(owner_decide_yourself) AS owner_decide_yourself,
                SUM(auto_expired) AS auto_expired
         FROM actor_stats
         GROUP BY actor
         ORDER BY (SUM(deduplicated) + SUM(owner_decide_yourself) + SUM(auto_expired)) DESC,
                  SUM(cards) DESC,
                  actor ASC
         LIMIT ?2",
      )
      .map_err(sql_err)?;
    let noisy_actors = noisy_stmt
      .query_map(params![since_ms, NOISY_ACTOR_LIMIT], |r| {
        Ok(ActorNoiseStat {
          actor: r.get(0)?,
          cards: r.get::<_, i64>(1)?.max(0) as u64,
          deduplicated: r.get::<_, i64>(2)?.max(0) as u64,
          owner_decide_yourself: r.get::<_, i64>(3)?.max(0) as u64,
          auto_expired: r.get::<_, i64>(4)?.max(0) as u64,
        })
      })
      .map_err(sql_err)?
      .collect::<Result<Vec<_>, _>>()
      .map_err(sql_err)?;

    // 2. Reopen rate after auto_expired
    let (auto_expired_cards, reopened_after_expired): (i64, i64) = self
      .conn
      .query_row(
        "SELECT
           COUNT(DISTINCT e.card_id),
           COUNT(DISTINCT CASE WHEN EXISTS(
             SELECT 1 FROM decision_events r
             WHERE r.card_id = e.card_id AND r.event = 'reopened' AND r.id > e.id
           ) THEN e.card_id END)
         FROM decision_events e
         WHERE e.event = 'auto_expired' AND e.ts >= ?1",
        [since_ms],
        |r| Ok((r.get(0)?, r.get(1)?)),
      )
      .map_err(sql_err)?;
    let auto_expired_u64 = auto_expired_cards.max(0) as u64;
    let reopened_u64 = reopened_after_expired.max(0) as u64;
    let reopen_after_expired = ReopenRateStat {
      auto_expired_cards: auto_expired_u64,
      reopened_after_expired: reopened_u64,
      reopen_rate: if auto_expired_u64 == 0 { 0.0 } else { reopened_u64 as f64 / auto_expired_u64 as f64 },
    };

    // 3a. Median first owner reaction latency by bucket (excludes agent:relay)
    let mut lat_stmt = self
      .conn
      .prepare(
        "SELECT
           COALESCE(c.to_bucket, 2) AS bucket,
           (
             SELECT COALESCE(r.latency_ms, r.ts - c.ts)
             FROM decision_events r
             WHERE r.card_id = c.card_id
               AND r.event IN ('owner_replied', 'answered', 'dismissed', 'deferred')
               AND r.actor = 'owner'
               AND r.ts >= c.ts
             ORDER BY r.ts ASC, r.id ASC
             LIMIT 1
           ) AS first_latency_ms
         FROM decision_events c
         WHERE c.event = 'created' AND c.ts >= ?1",
      )
      .map_err(sql_err)?;
    let mut by_bucket: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    let mut rows = lat_stmt.query([since_ms]).map_err(sql_err)?;
    while let Some(r) = rows.next().map_err(sql_err)? {
      let bucket: i64 = r.get(0).map_err(sql_err)?;
      let latency: Option<i64> = r.get(1).map_err(sql_err)?;
      if let Some(ms) = latency {
        by_bucket.entry(bucket).or_default().push(ms.max(0));
      }
    }
    let latency_by_bucket = by_bucket
      .into_iter()
      .map(|(bucket, mut vals)| BucketLatencyStat {
        bucket,
        label: bucket_label(bucket),
        reacted_cards: vals.len() as u64,
        median_latency_ms: median(&mut vals),
      })
      .collect();

    // 3b. Truly ignored cards vs auto_closed vs fresh open (< 24h)
    let (truly_ignored, auto_closed, fresh_open): (i64, i64, i64) = self
      .conn
      .query_row(
        "WITH created_cards AS (
           SELECT
             de.card_id,
             MIN(de.ts) AS created_ts,
             MAX(
               MIN(de.ts),
               COALESCE(
                 (SELECT MAX(r.ts) FROM decision_events r WHERE r.card_id = de.card_id AND r.event = 'reopened'),
                 MIN(de.ts)
               )
             ) AS active_since_ts
           FROM decision_events de
           WHERE de.event = 'created' AND de.ts >= ?1
           GROUP BY de.card_id
         ),
         classified AS (
           SELECT
             c.card_id,
             c.active_since_ts,
             cs.state AS card_state,
             EXISTS(
               SELECT 1 FROM decision_events r
               WHERE r.card_id = c.card_id
                 AND r.event IN ('owner_replied', 'answered', 'dismissed', 'deferred')
                 AND r.actor = 'owner'
                 AND r.ts >= c.active_since_ts
             ) AS has_owner_reaction,
             EXISTS(
               SELECT 1 FROM decision_events r
               WHERE r.card_id = c.card_id AND r.event = 'auto_closed' AND r.ts >= c.active_since_ts
             ) AS is_auto_closed,
             EXISTS(
               SELECT 1 FROM decision_events r
               WHERE r.card_id = c.card_id AND r.event = 'cancelled' AND r.ts >= c.active_since_ts
             ) AS is_cancelled
           FROM created_cards c
           JOIN cards cs ON cs.id = c.card_id
         )
         SELECT
           COALESCE(SUM(CASE WHEN card_state IN ('open', 'deferred') AND NOT has_owner_reaction AND NOT is_auto_closed AND NOT is_cancelled AND active_since_ts <= ?2 THEN 1 ELSE 0 END), 0),
           COALESCE(SUM(CASE WHEN NOT has_owner_reaction AND is_auto_closed THEN 1 ELSE 0 END), 0),
           COALESCE(SUM(CASE WHEN card_state IN ('open', 'deferred') AND NOT has_owner_reaction AND NOT is_auto_closed AND NOT is_cancelled AND active_since_ts > ?2 THEN 1 ELSE 0 END), 0)
         FROM classified",
        params![since_ms, ignored_cutoff_ms],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
      )
      .map_err(sql_err)?;

    Ok(DecisionStats {
      days,
      noisy_actors,
      reopen_after_expired,
      latency_by_bucket,
      truly_ignored_cards: truly_ignored.max(0) as u64,
      auto_closed_cards: auto_closed.max(0) as u64,
      fresh_open_cards: fresh_open.max(0) as u64,
    })
  }
}
