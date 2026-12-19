use crate::text::sanitize_line;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
pub struct ApiRoutine {
    #[serde(default)]
    pub task_id: Option<u64>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub time: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub completed: Option<bool>,
    #[serde(default)]
    pub instance_id: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiRoutinePattern {
    #[serde(default)]
    pub frequency: Option<String>,
    #[serde(default)]
    pub interval: Option<u32>,
    #[serde(default)]
    pub days_of_week: Option<Value>,
    #[serde(default)]
    pub day_of_frequency: Option<u32>,
    #[serde(default)]
    pub month: Option<u32>,
    #[serde(default, alias = "scheduled_time")]
    pub time: Option<Value>,
    #[serde(default)]
    pub duration_min: Option<u32>,
    #[serde(default)]
    pub reminder_min: Option<u32>,
    #[serde(default, alias = "start_at")]
    pub dtstart: Option<String>,
    #[serde(default, alias = "end_at")]
    pub dtend: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiRoutineTask {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<i64>,
    #[serde(default)]
    pub project_category_id: Option<u64>,
    #[serde(default)]
    pub status_id: Option<u64>,
    #[serde(default)]
    pub routine_category: Option<String>,
    #[serde(default)]
    pub priority: Option<String>,
    #[serde(default)]
    pub scheduled_date: Option<String>,
    #[serde(default)]
    pub scheduled_time: Option<String>,
    #[serde(default)]
    pub approximately_time: Option<u32>,
    #[serde(default, alias = "recurring")]
    pub is_recurring: Option<bool>,
    #[serde(default)]
    pub recurrence: Option<ApiRoutinePattern>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RoutineRecurrenceView {
    pub frequency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_of_week: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day_of_frequency: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub month: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_min: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reminder_min: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dtstart: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dtend: Option<String>,
}

impl RoutineRecurrenceView {
    pub fn from_api(p: &ApiRoutinePattern) -> Self {
        let days_of_week = match &p.days_of_week {
            Some(Value::Array(arr)) => Some(
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(sanitize_line)
                    .collect(),
            ),
            Some(Value::String(s)) => serde_json::from_str::<Vec<String>>(s)
                .ok()
                .map(|v| v.into_iter().map(|d| sanitize_line(&d)).collect()),
            _ => None,
        };
        let time = match &p.time {
            Some(Value::String(s)) => Some(sanitize_line(s)),
            Some(Value::Object(m)) => {
                let h = m.get("hours").and_then(Value::as_u64);
                let min = m.get("minutes").and_then(Value::as_u64);
                match (h, min) {
                    (Some(h), Some(min)) => Some(format!("{h:02}:{min:02}")),
                    _ => None,
                }
            }
            _ => None,
        };
        Self {
            frequency: p.frequency.as_deref().map(sanitize_line),
            interval: p.interval,
            days_of_week,
            day_of_frequency: p.day_of_frequency,
            month: p.month,
            time,
            duration_min: p.duration_min,
            reminder_min: p.reminder_min,
            dtstart: p.dtstart.as_deref().map(sanitize_line),
            dtend: p.dtend.as_deref().map(sanitize_line),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutineDetailView {
    pub id: u64,
    pub title: String,
    pub description: Option<String>,
    pub workspace_id: Option<i64>,
    pub category: Option<String>,
    pub priority: Option<String>,
    pub scheduled_date: Option<String>,
    pub scheduled_time: Option<String>,
    pub duration_min: Option<u32>,
    pub is_recurring: bool,
    pub recurrence: Option<RoutineRecurrenceView>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

impl RoutineDetailView {
    pub fn from_api(r: &ApiRoutineTask) -> Self {
        let recurrence = r.recurrence.as_ref().map(RoutineRecurrenceView::from_api);
        let is_recurring = r.is_recurring.unwrap_or(recurrence.is_some());
        Self {
            id: r.id,
            title: sanitize_line(&r.title).trim().to_string(),
            description: r
                .description
                .as_deref()
                .filter(|d| !d.is_empty())
                .map(str::to_string),
            workspace_id: r.workspace_id,
            category: r
                .routine_category
                .as_deref()
                .filter(|c| !c.is_empty())
                .map(sanitize_line),
            priority: r
                .priority
                .as_deref()
                .filter(|p| !p.is_empty())
                .map(sanitize_line),
            scheduled_date: r.scheduled_date.as_deref().map(sanitize_line),
            scheduled_time: r.scheduled_time.as_deref().map(sanitize_line),
            duration_min: r.approximately_time,
            is_recurring,
            recurrence,
            created_at: r.created_at.as_deref().map(sanitize_line),
            updated_at: r.updated_at.as_deref().map(sanitize_line),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutineView {
    pub id: u64,
    pub title: String,
    pub date: Option<String>,
    pub time: Option<String>,
    pub done: bool,
    pub status: String,
    pub instance_id: Option<u64>,
}

impl RoutineView {
    pub fn from_api(r: &ApiRoutine) -> Option<Self> {
        let status = r
            .status
            .as_deref()
            .map(|s| sanitize_line(s).to_lowercase())
            .unwrap_or_else(|| "pending".to_string());
        Some(Self {
            id: r.task_id?,
            title: sanitize_line(r.title.as_deref().unwrap_or(""))
                .trim()
                .to_string(),
            date: r.date.as_deref().map(sanitize_line),
            time: r.time.as_deref().map(sanitize_line),
            done: r.completed.unwrap_or(status == "completed"),
            status,
            instance_id: r.instance_id,
        })
    }
}

pub fn views(entries: &[ApiRoutine]) -> Vec<RoutineView> {
    let mut out: Vec<RoutineView> = entries.iter().filter_map(RoutineView::from_api).collect();
    out.sort_by(|a, b| {
        (a.time.is_none(), &a.time, &a.title, a.id).cmp(&(
            b.time.is_none(),
            &b.time,
            &b.title,
            b.id,
        ))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routines_sort_by_time_with_untimed_last_and_drop_entries_without_a_task() {
        let entries: Vec<ApiRoutine> = serde_json::from_value(serde_json::json!([
            {"task_id": 3, "title": "Weekly\u{1b}[31m review", "status": "pending"},
            {"task_id": 2, "title": "Inbox", "time": "12:30", "status": "completed", "completed": true},
            {"task_id": 1, "title": "Plan", "time": "09:00", "status": "PENDING"},
            {"title": "orphan"}
        ]))
        .unwrap();
        let v = views(&entries);
        assert_eq!(v.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert!(v[1].done && !v[0].done);
        assert_eq!(v[2].title, "Weekly [31m review");
        assert_eq!(v[0].status, "pending");
    }
}
