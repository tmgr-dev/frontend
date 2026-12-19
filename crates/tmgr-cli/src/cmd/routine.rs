use crate::cli::{
    AddArgs, RoutineAddArgs, RoutineCommand, RoutineRepeat, RoutineUpdateArgs, RoutineUpdateRepeat,
};
use crate::cmd::add::{clean_title, read_desc_file, read_title_and_desc};
use crate::cmd::shared::{parse_date, today_local};
use crate::ctx::Ctx;
use crate::out::Output;
use chrono::{NaiveDate, Utc};
use serde_json::{json, Map, Value};
use std::path::Path;
use tmgr_core::error::{Error, Result};
use tmgr_core::refs::is_category_code;
use tmgr_core::routines::{views, RoutineDetailView, RoutineRecurrenceView, RoutineView};
use tmgr_core::text::{sanitize, sanitize_line};

const MAX_REMIND_MIN: u32 = 30 * 24 * 60;

pub fn run(ctx: &Ctx, cmd: &RoutineCommand) -> Result<Output> {
    match cmd {
        RoutineCommand::List { date } => list(ctx, date.as_deref()),
        RoutineCommand::Add(args) => add(ctx, args),
        RoutineCommand::Show { id } => show(ctx, id),
        RoutineCommand::Update(args) => update(ctx, args),
        RoutineCommand::Rm { id } => rm(ctx, id),
        RoutineCommand::Done { id, date } => done(ctx, id, date.as_deref()),
    }
}

struct CreateSpec<'a> {
    title: &'a str,
    desc: Option<&'a str>,
    desc_file: Option<&'a Path>,
    repeat: Option<RoutineRepeat>,
    interval: Option<u32>,
    day: Option<&'a str>,
    month: Option<u32>,
    time: Option<&'a str>,
    remind: Option<&'a str>,
    date: Option<&'a str>,
    start: Option<&'a str>,
    end: Option<&'a str>,
    duration: Option<u32>,
    priority: Option<&'a str>,
    project: Option<&'a str>,
    status: Option<&'a str>,
}

pub(crate) fn create_from_add(ctx: &Ctx, args: &AddArgs) -> Result<Output> {
    create_routine(
        ctx,
        &CreateSpec {
            title: &args.title,
            desc: args.desc.as_deref(),
            desc_file: args.desc_file.as_deref(),
            repeat: args.repeat,
            interval: args.interval,
            day: args.day.as_deref(),
            month: args.month,
            time: args.time.as_deref(),
            remind: args.remind.as_deref(),
            date: args.date.as_deref(),
            start: args.start.as_deref(),
            end: args.end.as_deref(),
            duration: args.duration,
            priority: args.priority.as_deref(),
            project: args.project.as_deref(),
            status: args.status.as_deref(),
        },
    )
}

fn add(ctx: &Ctx, args: &RoutineAddArgs) -> Result<Output> {
    create_routine(
        ctx,
        &CreateSpec {
            title: &args.title,
            desc: args.desc.as_deref(),
            desc_file: args.desc_file.as_deref(),
            repeat: args.repeat,
            interval: args.interval,
            day: args.day.as_deref(),
            month: args.month,
            time: args.time.as_deref(),
            remind: args.remind.as_deref(),
            date: args.date.as_deref(),
            start: args.start.as_deref(),
            end: args.end.as_deref(),
            duration: args.duration,
            priority: args.priority.as_deref(),
            project: None,
            status: None,
        },
    )
}

fn create_routine(ctx: &Ctx, spec: &CreateSpec<'_>) -> Result<Output> {
    let (title, description) = read_title_and_desc(spec.title, spec.desc, spec.desc_file)?;
    let (mut body, sent_recurrence, recurring_endpoint) =
        build_create_payload(&title, description.as_deref(), spec)?;

    let project = spec.project.map(str::to_ascii_uppercase);
    if let Some(p) = &project {
        if !is_category_code(p) {
            return Err(Error::usage("invalid project code"));
        }
    }

    let client = ctx.client()?;
    let ws = ctx.workspace(client)?;
    body.insert("workspace_id".into(), json!(ws.id));

    if let Some(code) = &project {
        let category_id = client
            .categories(ws.id)?
            .into_iter()
            .find(|c| {
                c.code
                    .as_deref()
                    .is_some_and(|x| x.eq_ignore_ascii_case(code))
            })
            .map(|c| c.id)
            .ok_or_else(|| Error::not_found(format!("project {code} not found")))?;
        body.insert("project_category_id".into(), json!(category_id));
    }

    if let Some(name) = spec.status {
        let statuses = client.statuses(ws.id)?;
        let status_id = statuses
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name.trim()))
            .map(|s| s.id)
            .ok_or_else(|| {
                Error::not_found(format!("status {} not found", sanitize_line(name)))
                    .hint("names come from the workspace's statuses")
            })?;
        body.insert("status_id".into(), json!(status_id));
    }

    let created = client.create_routine(&Value::Object(body), recurring_endpoint)?;
    let mut view = RoutineDetailView::from_api(&created);
    if view.recurrence.is_none() {
        if let Some(rec) = sent_recurrence {
            view.is_recurring = true;
            view.recurrence = Some(rec);
        }
    }

    let human = if ctx.quiet {
        view.id.to_string()
    } else {
        let summary = schedule_summary(&view);
        if summary.is_empty() {
            format!(
                "{} created routine {} {}",
                ctx.style.good("\u{2713}"),
                ctx.style.accent(&format!("id {}", view.id)),
                view.title
            )
        } else {
            format!(
                "{} created routine {} {}\n{}",
                ctx.style.good("\u{2713}"),
                ctx.style.accent(&format!("id {}", view.id)),
                view.title,
                ctx.style.muted(&summary)
            )
        }
    };

    Ok(Output::new(json!({"routine": view}), human))
}

fn show(ctx: &Ctx, raw_id: &str) -> Result<Output> {
    let id = parse_id(raw_id)?;
    let client = ctx.client()?;
    let routine = client.get_routine(id)?;
    let view = RoutineDetailView::from_api(&routine);

    let human = if ctx.quiet {
        view.title.clone()
    } else {
        render_detail(ctx, &view)
    };
    Ok(Output::new(json!({"routine": view}), human))
}

fn update(ctx: &Ctx, args: &RoutineUpdateArgs) -> Result<Output> {
    let id = parse_id(&args.id)?;
    let (body, sent_recurrence, cleared_recurrence) = build_update_payload(args)?;
    let client = ctx.client()?;
    let updated = client.update_routine(id, &Value::Object(body))?;
    let mut view = RoutineDetailView::from_api(&updated);
    if cleared_recurrence {
        view.is_recurring = false;
        view.recurrence = None;
    } else if view.recurrence.is_none() && updated.is_recurring != Some(false) {
        if let Some(rec) = sent_recurrence {
            view.is_recurring = true;
            view.recurrence = Some(rec);
        }
    }

    let human = if ctx.quiet {
        view.id.to_string()
    } else {
        let summary = schedule_summary(&view);
        if summary.is_empty() {
            format!(
                "{} updated routine {} {}",
                ctx.style.good("\u{2713}"),
                ctx.style.accent(&format!("id {}", view.id)),
                view.title
            )
        } else {
            format!(
                "{} updated routine {} {}\n{}",
                ctx.style.good("\u{2713}"),
                ctx.style.accent(&format!("id {}", view.id)),
                view.title,
                ctx.style.muted(&summary)
            )
        }
    };

    Ok(Output::new(json!({"routine": view}), human))
}

fn rm(ctx: &Ctx, raw_id: &str) -> Result<Output> {
    let id = parse_id(raw_id)?;
    let client = ctx.client()?;
    client.delete_routine(id)?;
    let human = if ctx.quiet {
        id.to_string()
    } else {
        format!(
            "{} deleted routine {}",
            ctx.style.good("\u{2713}"),
            ctx.style.accent(&format!("id {id}"))
        )
    };
    Ok(Output::new(json!({"id": id, "deleted": true}), human))
}

fn build_create_payload(
    title: &str,
    description: Option<&str>,
    spec: &CreateSpec<'_>,
) -> Result<(Map<String, Value>, Option<RoutineRecurrenceView>, bool)> {
    let priority = spec.priority.map(parse_priority).transpose()?;
    let duration = spec.duration.map(parse_duration).transpose()?;
    let time = spec.time.map(parse_time).transpose()?;
    let date = spec
        .date
        .map(parse_date)
        .transpose()?
        .map(|d| d.format("%Y-%m-%d").to_string());

    let mut body = Map::new();
    body.insert("title".into(), json!(title));
    if let Some(d) = description {
        body.insert("description".into(), json!(d));
    }
    if let Some(p) = priority {
        body.insert("priority".into(), json!(p));
    }
    if let Some(dur) = duration {
        body.insert("approximately_time".into(), json!(dur));
    }
    if let Some(d) = &date {
        body.insert("scheduled_date".into(), json!(d));
    }
    if let Some(t) = &time {
        if date.is_some() {
            body.insert("scheduled_time".into(), json!(t));
        }
    }

    let sent_recurrence = match spec.repeat {
        Some(repeat) => {
            let (rec_obj, rec_view) = build_recurrence_for_repeat(
                repeat,
                spec.interval,
                spec.day,
                spec.month,
                time.as_deref(),
                spec.remind,
                duration,
                spec.start,
                spec.end,
            )?;
            body.insert("recurrence".into(), Value::Object(rec_obj));
            Some(rec_view)
        }
        None => {
            if spec.interval.is_some()
                || spec.day.is_some()
                || spec.month.is_some()
                || spec.remind.is_some()
                || spec.start.is_some()
                || spec.end.is_some()
            {
                return Err(Error::usage(
                    "--interval, --day, --month, --remind, --start and --end require --repeat",
                )
                .hint("add --repeat daily|weekly|monthly|yearly"));
            }
            if time.is_some() && date.is_none() {
                return Err(Error::usage("--time requires --repeat or --date").hint(
                    "pass --repeat for a recurring time, or --date YYYY-MM-DD for a one-off day",
                ));
            }
            None
        }
    };

    // Backend only creates an initial scheduled_date instance on /tasks/recurring.
    let recurring_endpoint = sent_recurrence.is_some() || date.is_some();
    Ok((body, sent_recurrence, recurring_endpoint))
}

fn build_update_payload(
    args: &RoutineUpdateArgs,
) -> Result<(Map<String, Value>, Option<RoutineRecurrenceView>, bool)> {
    let mut body = Map::new();

    if let Some(raw_title) = &args.title {
        body.insert("title".into(), json!(clean_title(raw_title)?));
    }
    if let Some(d) = &args.desc {
        body.insert("description".into(), json!(d));
    } else if let Some(path) = &args.desc_file {
        let text = read_desc_file(path)?;
        body.insert("description".into(), json!(text));
    }
    if let Some(cat) = &args.category {
        body.insert("routine_category".into(), json!(parse_category(cat)?));
    }
    if let Some(prio) = &args.priority {
        body.insert("priority".into(), json!(parse_priority(prio)?));
    }
    let duration = args.duration.map(parse_duration).transpose()?;
    if let Some(dur) = duration {
        body.insert("approximately_time".into(), json!(dur));
    }
    let date = args
        .date
        .as_deref()
        .map(parse_date)
        .transpose()?
        .map(|d| d.format("%Y-%m-%d").to_string());
    let time = args.time.as_deref().map(parse_time).transpose()?;

    if let Some(d) = &date {
        body.insert("scheduled_date".into(), json!(d));
    }

    let has_pattern_mods = args.interval.is_some()
        || args.day.is_some()
        || args.month.is_some()
        || args.remind.is_some()
        || args.start.is_some()
        || args.end.is_some();

    let mut sent_recurrence = None;
    let mut cleared_recurrence = false;

    match args.repeat {
        Some(RoutineUpdateRepeat::None) => {
            if has_pattern_mods {
                return Err(Error::usage(
                    "--repeat none cannot be combined with --interval, --day, --month, --remind, --start or --end",
                ));
            }
            if time.is_some() && date.is_none() {
                return Err(Error::usage("--time without a recurrence requires --date")
                    .hint("pass --date YYYY-MM-DD to schedule a specific day"));
            }
            body.insert("is_recurring".into(), json!(false));
            cleared_recurrence = true;
            if let Some(t) = &time {
                body.insert("scheduled_time".into(), json!(t));
            }
        }
        Some(other) => {
            let repeat = match other {
                RoutineUpdateRepeat::Daily => RoutineRepeat::Daily,
                RoutineUpdateRepeat::Weekly => RoutineRepeat::Weekly,
                RoutineUpdateRepeat::Monthly => RoutineRepeat::Monthly,
                RoutineUpdateRepeat::Yearly => RoutineRepeat::Yearly,
                RoutineUpdateRepeat::None => unreachable!(),
            };
            let (rec_obj, rec_view) = build_recurrence_for_repeat(
                repeat,
                args.interval,
                args.day.as_deref(),
                args.month,
                time.as_deref(),
                args.remind.as_deref(),
                duration,
                args.start.as_deref(),
                args.end.as_deref(),
            )?;
            body.insert("is_recurring".into(), json!(true));
            body.insert("recurrence".into(), Value::Object(rec_obj));
            if date.is_some() {
                if let Some(t) = &time {
                    body.insert("scheduled_time".into(), json!(t));
                }
            }
            sent_recurrence = Some(rec_view);
        }
        None => {
            if has_pattern_mods {
                return Err(Error::usage(
                    "--interval, --day, --month, --remind, --start and --end require --repeat",
                )
                .hint("pass --repeat daily|weekly|monthly|yearly along with pattern fields"));
            }
            if let Some(t) = &time {
                if date.is_none() {
                    return Err(Error::usage("--time requires --repeat or --date").hint(
                        "pass --repeat to change the recurring time, or --date YYYY-MM-DD to reschedule a day",
                    ));
                }
                body.insert("scheduled_time".into(), json!(t));
            }
        }
    }

    if body.is_empty() {
        return Err(Error::usage("nothing to update")
            .hint("pass at least one flag, e.g. --title, --time, --repeat or --remind"));
    }

    Ok((body, sent_recurrence, cleared_recurrence))
}

#[allow(clippy::too_many_arguments)]
fn build_recurrence_for_repeat(
    repeat: RoutineRepeat,
    interval: Option<u32>,
    day: Option<&str>,
    month: Option<u32>,
    time: Option<&str>,
    remind: Option<&str>,
    duration: Option<u32>,
    start: Option<&str>,
    end: Option<&str>,
) -> Result<(Map<String, Value>, RoutineRecurrenceView)> {
    let freq = match repeat {
        RoutineRepeat::Daily => "DAILY",
        RoutineRepeat::Weekly => "WEEKLY",
        RoutineRepeat::Monthly => "MONTHLY",
        RoutineRepeat::Yearly => "YEARLY",
    };
    let interval = parse_interval(interval.unwrap_or(1))?;
    let reminder_min = remind.map(parse_remind).transpose()?;
    let (dtstart, dtend) = parse_start_end(start, end)?;

    let mut days_of_week = None;
    let mut day_of_frequency = None;
    let mut month_zero_based = None;

    match repeat {
        RoutineRepeat::Daily => {
            if day.is_some() {
                return Err(Error::usage("--day cannot be used with --repeat daily"));
            }
            if month.is_some() {
                return Err(Error::usage("--month cannot be used with --repeat daily"));
            }
        }
        RoutineRepeat::Weekly => {
            if month.is_some() {
                return Err(Error::usage("--month cannot be used with --repeat weekly"));
            }
            let raw_day = day.ok_or_else(|| {
                Error::usage("--repeat weekly requires --day")
                    .hint("example: --repeat weekly --day mon,wed,fri")
            })?;
            days_of_week = Some(parse_weekdays(raw_day)?);
        }
        RoutineRepeat::Monthly => {
            if month.is_some() {
                return Err(Error::usage("--month cannot be used with --repeat monthly"));
            }
            let raw_day = day.ok_or_else(|| {
                Error::usage("--repeat monthly requires --day")
                    .hint("example: --repeat monthly --day 15")
            })?;
            day_of_frequency = Some(parse_day_of_month(raw_day)?);
        }
        RoutineRepeat::Yearly => {
            let raw_day = day.ok_or_else(|| {
                Error::usage("--repeat yearly requires --day and --month")
                    .hint("example: --repeat yearly --month 1 --day 15")
            })?;
            let raw_month = month.ok_or_else(|| {
                Error::usage("--repeat yearly requires --month")
                    .hint("example: --repeat yearly --month 1 --day 15")
            })?;
            day_of_frequency = Some(parse_day_of_month(raw_day)?);
            month_zero_based = Some(parse_month(raw_month)?);
        }
    }

    let mut rec = Map::new();
    rec.insert("frequency".into(), json!(freq));
    rec.insert("interval".into(), json!(interval));
    if let Some(days) = &days_of_week {
        rec.insert("days_of_week".into(), json!(days));
    }
    if let Some(dof) = day_of_frequency {
        rec.insert("day_of_frequency".into(), json!(dof));
    }
    if let Some(m) = month_zero_based {
        rec.insert("month".into(), json!(m));
    }
    if let Some(t) = time {
        rec.insert("time".into(), json!(t));
    }
    if let Some(rem) = reminder_min {
        rec.insert("reminder_min".into(), json!(rem));
    }
    if let Some(dur) = duration {
        rec.insert("duration_min".into(), json!(dur));
    }
    if let Some(s) = &dtstart {
        rec.insert("dtstart".into(), json!(s));
    }
    if let Some(e) = &dtend {
        rec.insert("dtend".into(), json!(e));
    }

    let view = RoutineRecurrenceView {
        frequency: Some(freq.to_string()),
        interval: Some(interval),
        days_of_week,
        day_of_frequency,
        month: month_zero_based,
        time: time.map(str::to_string),
        duration_min: duration,
        reminder_min,
        dtstart,
        dtend,
    };

    Ok((rec, view))
}

fn parse_start_end(
    start: Option<&str>,
    end: Option<&str>,
) -> Result<(Option<String>, Option<String>)> {
    let s = start.map(parse_date).transpose()?;
    let e = end.map(parse_date).transpose()?;
    if let (Some(sd), Some(ed)) = (s, e) {
        if sd > ed {
            return Err(Error::usage("--start must be on or before --end"));
        }
    }
    Ok((
        s.map(|d| d.format("%Y-%m-%d").to_string()),
        e.map(|d| d.format("%Y-%m-%d").to_string()),
    ))
}

fn parse_id(id: &str) -> Result<u64> {
    (1..=12)
        .contains(&id.len())
        .then(|| id.parse::<u64>().ok())
        .flatten()
        .filter(|v| *v > 0)
        .ok_or_else(|| {
            Error::usage("invalid routine id").hint("ids are shown by `tmgr routine list`")
        })
}

pub(crate) fn parse_time(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let Some((h_str, m_str)) = trimmed.split_once(':') else {
        return Err(Error::usage("invalid time").hint("use HH:MM, e.g. 09:00"));
    };
    if m_str.len() != 2
        || !(1..=2).contains(&h_str.len())
        || !h_str.bytes().all(|b| b.is_ascii_digit())
        || !m_str.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(Error::usage("invalid time").hint("use HH:MM, e.g. 09:00"));
    }
    let h: u8 = h_str
        .parse()
        .map_err(|_| Error::usage("invalid time").hint("use HH:MM, e.g. 09:00"))?;
    let m: u8 = m_str
        .parse()
        .map_err(|_| Error::usage("invalid time").hint("use HH:MM, e.g. 09:00"))?;
    if h > 23 || m > 59 {
        return Err(Error::usage("invalid time").hint("hours must be 00-23 and minutes 00-59"));
    }
    Ok(format!("{h:02}:{m:02}"))
}

pub(crate) fn parse_remind(raw: &str) -> Result<u32> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err(Error::usage("invalid --remind value").hint("use minutes like 15, 15m or 1h"));
    }
    let (num_str, mult) = if let Some(n) = s.strip_suffix("min") {
        (n, 1u32)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 1u32)
    } else if let Some(n) = s.strip_suffix('h') {
        (n, 60u32)
    } else if let Some(n) = s.strip_suffix('d') {
        (n, 24 * 60u32)
    } else {
        (s.as_str(), 1u32)
    };
    if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::usage("invalid --remind value").hint("use minutes like 15, 15m or 1h"));
    }
    let val: u32 = num_str
        .parse()
        .map_err(|_| Error::usage("invalid --remind value"))?;
    let mins = val
        .checked_mul(mult)
        .filter(|&v| v <= MAX_REMIND_MIN)
        .ok_or_else(|| Error::usage("--remind is too large (max 30d)"))?;
    Ok(mins)
}

pub(crate) fn parse_weekdays(raw: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let key = match part.trim().to_ascii_lowercase().as_str() {
            "mo" | "mon" | "monday" => "MON",
            "tu" | "tue" | "tuesday" => "TUE",
            "we" | "wed" | "wednesday" => "WED",
            "th" | "thu" | "thursday" => "THU",
            "fr" | "fri" | "friday" => "FRI",
            "sa" | "sat" | "saturday" => "SAT",
            "su" | "sun" | "sunday" => "SUN",
            _ => {
                return Err(
                    Error::usage(format!("invalid weekday {}", sanitize_line(part.trim())))
                        .hint("use comma-separated weekdays: mon,tue,wed,thu,fri,sat,sun"),
                )
            }
        };
        if !out.iter().any(|existing| existing == key) {
            out.push(key.to_string());
        }
    }
    if out.is_empty() {
        return Err(Error::usage("--day cannot be empty")
            .hint("use comma-separated weekdays: mon,tue,wed,thu,fri,sat,sun"));
    }
    Ok(out)
}

pub(crate) fn parse_day_of_month(raw: &str) -> Result<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::usage("invalid day of month").hint("use a day between 1 and 31"));
    }
    let d: u32 = trimmed
        .parse()
        .map_err(|_| Error::usage("invalid day of month").hint("use a day between 1 and 31"))?;
    if !(1..=31).contains(&d) {
        return Err(Error::usage("invalid day of month").hint("use a day between 1 and 31"));
    }
    Ok(d)
}

pub(crate) fn parse_month(raw: u32) -> Result<u32> {
    if !(1..=12).contains(&raw) {
        return Err(Error::usage("invalid --month").hint("use a month between 1 and 12"));
    }
    Ok(raw - 1)
}

pub(crate) fn parse_interval(raw: u32) -> Result<u32> {
    if raw == 0 {
        return Err(Error::usage("--interval must be at least 1"));
    }
    Ok(raw)
}

pub(crate) fn parse_duration(raw: u32) -> Result<u32> {
    if raw == 0 {
        return Err(Error::usage("--duration must be at least 1 minute"));
    }
    Ok(raw)
}

pub(crate) fn parse_priority(raw: &str) -> Result<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" => Ok("high".to_string()),
        "medium" => Ok("medium".to_string()),
        "low" => Ok("low".to_string()),
        _ => Err(Error::usage("invalid --priority").hint("use high, medium or low")),
    }
}

pub(crate) fn parse_category(raw: &str) -> Result<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "work" => Ok("work".to_string()),
        "health" => Ok("health".to_string()),
        "learn" => Ok("learn".to_string()),
        "home" => Ok("home".to_string()),
        "social" => Ok("social".to_string()),
        "none" => Ok("none".to_string()),
        _ => Err(Error::usage("invalid --category")
            .hint("use work, health, learn, home, social or none")),
    }
}

fn schedule_summary(view: &RoutineDetailView) -> String {
    let mut parts = Vec::new();
    if let Some(rec) = &view.recurrence {
        if let Some(freq) = &rec.frequency {
            let mut label = freq.to_ascii_lowercase();
            if let Some(iv) = rec.interval {
                if iv > 1 {
                    label = format!("every {iv} {label}");
                }
            }
            parts.push(label);
        }
        if let Some(days) = &rec.days_of_week {
            if !days.is_empty() {
                parts.push(days.join(","));
            }
        }
        if let Some(m) = rec.month {
            parts.push(format!("month {}", m + 1));
        }
        if let Some(dof) = rec.day_of_frequency {
            parts.push(format!("day {dof}"));
        }
        if let Some(t) = &rec.time {
            parts.push(format!("at {t}"));
        }
        if let Some(rem) = rec.reminder_min {
            parts.push(format!("remind {rem}m before"));
        }
    } else if view.is_recurring {
        parts.push("recurring".to_string());
    }
    if let Some(d) = &view.scheduled_date {
        parts.push(format!("date {d}"));
    }
    if let Some(t) = &view.scheduled_time {
        if view
            .recurrence
            .as_ref()
            .and_then(|r| r.time.as_deref())
            .is_none()
        {
            parts.push(format!("at {t}"));
        }
    }
    if let Some(p) = &view.priority {
        parts.push(format!("priority {p}"));
    }
    parts.join(" \u{b7} ")
}

fn render_detail(ctx: &Ctx, view: &RoutineDetailView) -> String {
    let s = &ctx.style;
    let mut lines = vec![format!(
        "{}  {}",
        s.accent(&format!("id {}", view.id)),
        s.bold(&view.title)
    )];
    let mut meta = Vec::new();
    meta.push(if view.is_recurring {
        "recurring".to_string()
    } else {
        "one-off".to_string()
    });
    if let Some(cat) = &view.category {
        meta.push(format!("category {cat}"));
    }
    if let Some(prio) = &view.priority {
        meta.push(format!("priority {prio}"));
    }
    if let Some(dur) = view.duration_min {
        meta.push(format!("{dur}m"));
    }
    lines.push(s.muted(&meta.join(" \u{b7} ")));

    let sched = schedule_summary(view);
    if !sched.is_empty() {
        lines.push(format!("Schedule: {sched}"));
    }
    if let Some(desc) = &view.description {
        let clean = sanitize(desc);
        if !clean.trim().is_empty() {
            lines.push(String::new());
            lines.push(clean);
        }
    }
    lines.join("\n")
}

fn day(date: Option<&str>) -> Result<NaiveDate> {
    date.map(parse_date).unwrap_or_else(|| Ok(today_local()))
}

fn mark(ctx: &Ctx, r: &RoutineView) -> String {
    let s = &ctx.style;
    let when = match r.time.as_deref() {
        Some(t) => format!("{t} id {}", r.id),
        None => format!("id {}", r.id),
    };
    let glyph = if r.done {
        s.good("\u{2713}")
    } else {
        "\u{25cb}".to_string()
    };
    format!("  {glyph} {} {}", r.title, s.muted(&when))
        .trim_end()
        .to_string()
}

pub fn render_list(ctx: &Ctx, routines: &[RoutineView]) -> String {
    routines
        .iter()
        .map(|r| mark(ctx, r))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn fetch(ctx: &Ctx, date: NaiveDate) -> Result<Vec<RoutineView>> {
    let client = ctx.client()?;
    let d = date.format("%Y-%m-%d").to_string();
    Ok(views(&client.routines_expand(&d, &d)?))
}

fn list(ctx: &Ctx, date: Option<&str>) -> Result<Output> {
    let date = day(date)?;
    let routines = fetch(ctx, date)?;
    let human = if routines.is_empty() {
        ctx.style.muted("No routines due.")
    } else {
        format!(
            "{}\n{}",
            ctx.style.bold("Routines"),
            render_list(ctx, &routines)
        )
    };
    Ok(Output::new(
        json!({"date": date.format("%Y-%m-%d").to_string(), "routines": routines}),
        human,
    ))
}

fn done(ctx: &Ctx, id: &str, date: Option<&str>) -> Result<Output> {
    let id = parse_id(id)?;
    let date = day(date)?;
    let client = ctx.client()?;
    let routines = fetch(ctx, date)?;
    let mut matching = routines
        .into_iter()
        .filter(|r| r.id == id)
        .collect::<Vec<_>>();
    matching.sort_by_key(|r| r.done);
    let Some(mut routine) = matching.into_iter().next() else {
        return Err(Error::not_found(format!(
            "routine {id} is not due on {}",
            date.format("%Y-%m-%d")
        ))
        .hint("tmgr routine list"));
    };
    let already = routine.done;
    if !already {
        match routine.instance_id {
            Some(instance) => client.complete_routine_instance(id, instance)?,
            None if date == today_local() => {
                if today_local() != Utc::now().date_naive() {
                    ctx.warn(
                        "routine_date_utc",
                        "the server completes routines for its own current date (UTC)",
                    );
                }
                client.complete_routine_today(id)?;
            }
            None => {
                return Err(Error::usage(
                    "this routine has no instance on that day yet; only today's routine can be completed",
                )
                .hint("tmgr routine done <id>"))
            }
        }
        routine.done = true;
        routine.status = "completed".to_string();
    }
    let human = if already {
        format!("{} (already done)", mark(ctx, &routine).trim_start())
    } else {
        format!("{} done", mark(ctx, &routine).trim_start())
    };
    Ok(Output::new(
        json!({"routine": routine, "already_done": already}),
        human,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_times_and_rejects_bad_ones() {
        assert_eq!(parse_time("9:05").unwrap(), "09:05");
        assert_eq!(parse_time("00:00").unwrap(), "00:00");
        assert_eq!(parse_time("23:59").unwrap(), "23:59");
        for bad in ["24:00", "12:60", "9:5", "abc", "09:00:00", ""] {
            assert!(parse_time(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_remind_durations() {
        assert_eq!(parse_remind("0").unwrap(), 0);
        assert_eq!(parse_remind("15").unwrap(), 15);
        assert_eq!(parse_remind("15m").unwrap(), 15);
        assert_eq!(parse_remind("30min").unwrap(), 30);
        assert_eq!(parse_remind("2h").unwrap(), 120);
        assert_eq!(parse_remind("1d").unwrap(), 1440);
        for bad in ["", "-5", "10s", "99999d", "abc"] {
            assert!(parse_remind(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_weekdays_and_deduplicates() {
        assert_eq!(
            parse_weekdays("mon,wed,fri,MO").unwrap(),
            vec!["MON", "WED", "FRI"]
        );
        assert_eq!(
            parse_weekdays("Tuesday, th, sunday").unwrap(),
            vec!["TUE", "THU", "SUN"]
        );
        for bad in ["", "mon,,wed", "funday", "15"] {
            assert!(parse_weekdays(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parses_day_of_month_and_month() {
        assert_eq!(parse_day_of_month("1").unwrap(), 1);
        assert_eq!(parse_day_of_month("31").unwrap(), 31);
        assert!(parse_day_of_month("0").is_err());
        assert!(parse_day_of_month("32").is_err());
        assert!(parse_day_of_month("mon").is_err());

        assert_eq!(parse_month(1).unwrap(), 0);
        assert_eq!(parse_month(12).unwrap(), 11);
        assert!(parse_month(0).is_err());
        assert!(parse_month(13).is_err());
    }

    #[test]
    fn validates_recurrence_combinations() {
        let (obj, view) = build_recurrence_for_repeat(
            RoutineRepeat::Monthly,
            Some(2),
            Some("15"),
            None,
            Some("10:30"),
            Some("30m"),
            Some(45),
            Some("2026-01-01"),
            Some("2026-12-31"),
        )
        .unwrap();
        assert_eq!(obj["frequency"], "MONTHLY");
        assert_eq!(obj["interval"], 2);
        assert_eq!(obj["day_of_frequency"], 15);
        assert_eq!(obj["time"], "10:30");
        assert_eq!(obj["reminder_min"], 30);
        assert_eq!(obj["duration_min"], 45);
        assert_eq!(obj["dtstart"], "2026-01-01");
        assert_eq!(obj["dtend"], "2026-12-31");
        assert_eq!(view.day_of_frequency, Some(15));

        assert!(build_recurrence_for_repeat(
            RoutineRepeat::Weekly,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .is_err());

        assert!(build_recurrence_for_repeat(
            RoutineRepeat::Daily,
            None,
            Some("mon"),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .is_err());

        assert!(build_recurrence_for_repeat(
            RoutineRepeat::Daily,
            None,
            None,
            None,
            None,
            None,
            None,
            Some("2026-12-31"),
            Some("2026-01-01"),
        )
        .is_err());
    }
}
