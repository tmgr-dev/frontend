use crate::audit::{sha256_hex, Audit};
use crate::clones::plan_clones;
use crate::cloud::{CloudApi, CloudClaim, CloudSource, Gated};
use crate::paths::Paths;
use crate::rules::{self, hours_contains, ProfilePin, ProfileResolver, Rule, GLOBAL_MAX};
use crate::runs::{mode_name, Lookup, RunState, RunsClient, StartRequest, PERMISSION_MODE};
use crate::source::{Candidate, TaskSource};
use crate::state::{self, Pickup, PickupClone, State, Status};
use crate::taken::FreshTask;
use crate::workdir::{branch_name, clone_dir, WorkDirs};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tmgr_core::error::{Error, Kind, Result};
use tmgr_ipc::api::{
    BundleLaunch, BundlePersona, BundleTeam, CloneSpec, RunBundle, TeamLink, TeamRole,
};

mod solo;
mod team;
pub use crate::state::team_models;
pub use team::request_team;

const APPROVAL_TTL_HOURS: i64 = 24;
pub const MAX_BUNDLE: usize = 64 * 1024;
const MAX_CLOUD_BUNDLE: usize = 512 * 1024;

pub trait Publisher {
    fn publish(&self, pickup: &Pickup) -> Result<String>;

    fn publish_draft(&self, _pickup: &Pickup) -> Result<String> {
        Err(Error::internal(
            "this publisher cannot open draft pull requests",
        ))
    }

    fn take_held(&self) -> Option<state::Held> {
        None
    }

    /// Full names of the repositories the last publish pushed; `None` when the publisher cannot tell.
    fn take_pushed(&self) -> Option<Vec<String>> {
        None
    }
}

pub struct Deps<'a> {
    pub source: &'a dyn TaskSource,
    pub cloud: &'a dyn CloudApi,
    pub publisher: &'a dyn Publisher,
    pub runs: &'a dyn RunsClient,
    pub profiles: &'a dyn ProfileResolver,
    pub workdirs: &'a dyn WorkDirs,
    pub fresh: &'a dyn FreshTask,
    pub now: DateTime<Utc>,
    pub local_minutes: u32,
    pub policy: StartPolicy,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskPlan {
    pub order: Vec<i64>,
    pub groups: BTreeMap<i64, String>,
    pub teams: BTreeMap<i64, BundleTeam>,
    pub profile: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StartPolicy {
    pub starts_allowed: bool,
    pub max_live: Option<usize>,
    pub max_new_starts: Option<usize>,
    pub only: Option<BTreeSet<i64>>,
    pub plan: Option<Arc<TaskPlan>>,
    pub persona_optional_rule: Option<String>,
}

impl Default for StartPolicy {
    fn default() -> Self {
        StartPolicy {
            starts_allowed: true,
            max_live: None,
            max_new_starts: None,
            only: None,
            plan: None,
            persona_optional_rule: None,
        }
    }
}

fn plan_rule(rule: &Rule, policy: &StartPolicy) -> Rule {
    let mut r = rule.clone();
    if let Some(profile) = policy.plan.as_ref().and_then(|p| p.profile.as_ref()) {
        r.profile = profile.clone();
    }
    r
}

pub fn effective_rule(rule: &Rule, policy: &StartPolicy, _task_id: i64) -> Rule {
    plan_rule(rule, policy)
}

impl StartPolicy {
    pub fn persona_optional(&self, rule: &str, task_id: i64) -> bool {
        self.persona_optional_rule.as_deref() == Some(rule)
            && self.only.as_ref().is_some_and(|o| o.contains(&task_id))
    }

    fn is_autopilot(&self) -> bool {
        self.only.is_some() || self.plan.is_some()
    }

    fn selects(&self, task_id: i64) -> bool {
        self.only.as_ref().is_none_or(|o| o.contains(&task_id))
    }

    fn start_order(&self, state: &State) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..state.pickups.len()).collect();
        if let Some(plan) = &self.plan {
            let pos = |i: usize| {
                let id = state.pickups[i].task.task_id;
                (
                    plan.order
                        .iter()
                        .position(|t| *t == id)
                        .unwrap_or(usize::MAX),
                    id,
                )
            };
            idx.sort_by_key(|&i| pos(i));
        }
        idx
    }

    fn group_busy(&self, state: &State, task_id: i64) -> bool {
        let Some(plan) = &self.plan else {
            return false;
        };
        let Some(group) = plan.groups.get(&task_id) else {
            return false;
        };
        state.pickups.iter().any(|q| {
            q.task.task_id != task_id
                && plan.groups.get(&q.task.task_id) == Some(group)
                && (q.occupies() || q.awaits_publish())
        })
    }

    fn blocks_start(&self, live: usize, begun: usize, task_id: i64) -> bool {
        !self.starts_allowed
            || !self.selects(task_id)
            || live >= self.max_live.map_or(GLOBAL_MAX, |m| m.min(GLOBAL_MAX))
            || self.max_new_starts.is_some_and(|m| begun >= m)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PickupOutcome {
    pub pickup: String,
    pub task_id: i64,
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct PassReport {
    pub enabled: bool,
    pub paused: bool,
    pub events: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub started: Vec<PickupOutcome>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<PickupOutcome>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub published: Vec<PickupOutcome>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<PickupOutcome>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub publish_failed: Vec<PickupOutcome>,
}

fn ts(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn bundle_of(rule: &Rule, c: &Candidate, cwd: &str, policy: &StartPolicy) -> RunBundle {
    let rule = &effective_rule(rule, policy, c.task.task_id);
    let (persona, context) = match &c.cloud {
        Some(cloud) => (cloud.persona.clone(), cloud.context.clone()),
        None => (
            Some(BundlePersona {
                name: rule.persona.clone(),
                instructions_sha256: sha256_hex(c.persona_text.as_bytes()),
                id: None,
                instructions: None,
            }),
            Vec::new(),
        ),
    };
    RunBundle {
        assignment: None,
        v: 1,
        task: c.task,
        title: c.title.clone(),
        body: c.body.clone(),
        author: tmgr_ipc::api::BundleAuthor {
            kind: c.author.bundle_kind(),
            id: None,
        },
        comments: c.comments.clone(),
        pages: c.pages.clone(),
        persona,
        context,
        team: policy
            .plan
            .as_ref()
            .and_then(|p| p.teams.get(&c.task.task_id).copied()),
        launch: BundleLaunch {
            profile: rule.profile.clone(),
            model: rule.model.clone(),
            cwd: cwd.to_string(),
            permission_mode: c
                .cloud
                .is_some()
                .then(|| mode_name(rule.mode.as_deref()).to_string()),
        },
    }
}

fn pin_of(rule: &Rule, cloud: bool, deps: &Deps) -> std::result::Result<ProfilePin, String> {
    let rule = &plan_rule(rule, &deps.policy);
    if tmgr_runner::manager::is_automation_blocked_profile(&rule.profile) {
        return Err(tmgr_runner::manager::automation_blocked_error(
            &rule.profile,
        ));
    }
    let pin = if cloud {
        deps.profiles.pin_for(
            &rule.profile,
            rule.model.as_deref(),
            mode_name(rule.mode.as_deref()),
        )
    } else {
        deps.profiles.pin(&rule.profile, rule.model.as_deref())
    }?;
    if let Some(blocked) = tmgr_runner::manager::argv_automation_blocked(&pin.argv) {
        return Err(tmgr_runner::manager::automation_blocked_error(blocked));
    }
    Ok(pin)
}

fn run_dir(rule: &Rule, cloud: Option<&CloudClaim>, pickup_id: &str) -> Option<std::path::PathBuf> {
    match cloud.filter(|c| !c.repos.is_empty()) {
        Some(c) => {
            let primary = c
                .repos
                .iter()
                .min_by(|a, b| a.full_name.cmp(&b.full_name))?;
            clone_dir(&primary.path, pickup_id)
        }
        None => clone_dir(rule.repos.first()?, pickup_id),
    }
}

fn check_rule(rule: &Rule, deps: &Deps) -> Result<()> {
    let rule = &plan_rule(rule, &deps.policy);
    rules::validate_rule_with(rule, deps.profiles, Some(deps.cloud), deps.now)?;
    for repo in &rule.repos {
        match std::fs::canonicalize(repo) {
            Ok(p) if p.to_string_lossy() == *repo => {}
            _ => {
                return Err(Error::new(
                    Kind::Forbidden,
                    "repo is not a canonical directory path",
                ))
            }
        }
    }
    Ok(())
}

struct Pass<'a> {
    paths: &'a Paths,
    audit: Audit<'a>,
    state: State,
    report: PassReport,
    touched: BTreeSet<String>,
    now: DateTime<Utc>,
}

impl Pass<'_> {
    fn event(&mut self, p: &Pickup, outcome: &str) {
        self.report
            .events
            .push(json!({"pickup": p.id, "rule": p.rule, "task": p.key, "outcome": outcome}));
        let reason = match outcome {
            "failed" => p.reason.clone(),
            "publish_failed" => p.publish_error.clone(),
            _ => None,
        };
        let row = PickupOutcome {
            pickup: p.id.clone(),
            task_id: p.task.task_id,
            key: p.key.clone(),
            pr_url: p.pr_url.clone(),
            reason,
        };
        let list = match outcome {
            "started" => &mut self.report.started,
            "failed" => &mut self.report.failed,
            "published" => &mut self.report.published,
            "held" => &mut self.report.held,
            "publish_failed" => &mut self.report.publish_failed,
            _ => return,
        };
        list.push(row);
    }

    fn skip_once(
        &mut self,
        key: String,
        fingerprint: String,
        rule: &str,
        task: &str,
        reason: &str,
        extra: Value,
    ) -> Result<bool> {
        self.touched.insert(key.clone());
        if self.state.skips.get(&key) != Some(&fingerprint) {
            let mut fields = json!({"rule": rule, "task": task, "reason": reason});
            if let (Some(f), Some(e)) = (fields.as_object_mut(), extra.as_object()) {
                f.extend(e.clone());
            }
            self.audit.append("skipped", fields)?;
            self.report
                .events
                .push(json!({"rule": rule, "task": task, "outcome": "skipped", "reason": reason}));
            self.state.skips.insert(key, fingerprint);
            return Ok(true);
        }
        Ok(false)
    }

    fn set(&mut self, i: usize, status: Status, reason: Option<String>) {
        let p = &mut self.state.pickups[i];
        p.status = status;
        p.updated_at = ts(self.now);
        p.reason = reason;
    }
}

fn new_id(state: &State, rule: &str, task_id: i64, now: DateTime<Utc>) -> String {
    let mut n = 0u32;
    loop {
        let seed = format!(
            "{rule}/{task_id}/{}/{n}",
            now.timestamp_nanos_opt().unwrap_or(0)
        );
        let id = format!("q_{}", &sha256_hex(seed.as_bytes())[..10]);
        if !state.pickups.iter().any(|p| p.id == id) {
            return id;
        }
        n += 1;
    }
}

fn recover(pass: &mut Pass, deps: &Deps) -> Result<()> {
    let limit = pass.now - Duration::hours(APPROVAL_TTL_HOURS);
    for i in 0..pass.state.pickups.len() {
        let p = &pass.state.pickups[i];
        if p.status == Status::Starting && p.run_id.is_none() {
            let (id, rule, task) = (p.id.clone(), p.rule.clone(), p.key.clone());
            pass.set(
                i,
                Status::UnknownStart,
                Some("the start was interrupted; the slot is kept until the run is found or released".into()),
            );
            pass.audit.append(
                "start_interrupted",
                json!({"pickup": id, "rule": rule, "task": task}),
            )?;
        }
        let p = &pass.state.pickups[i];
        if p.status != Status::UnknownStart {
            continue;
        }
        let (id, key) = (p.id.clone(), p.start_key());
        let old = DateTime::parse_from_rfc3339(&p.updated_at)
            .is_ok_and(|t| t.with_timezone(&Utc) < limit);
        match deps.runs.lookup(&key) {
            Lookup::Found(run) => {
                pass.state.pickups[i].run_id = Some(run.clone());
                pass.set(i, Status::Started, None);
                pass.audit
                    .append("start_reconciled", json!({"pickup": id, "run": run}))?;
            }
            Lookup::NotFound => {
                pass.set(i, Status::Failed, Some("the run was never created".into()));
                pass.audit
                    .append("start_not_found", json!({"pickup": id}))?;
            }
            Lookup::Unsupported if old => {
                pass.set(
                    i,
                    Status::Failed,
                    Some("unreconciled after 24 hours".into()),
                );
                pass.audit.append("start_expired", json!({"pickup": id}))?;
            }
            Lookup::Unsupported => {}
        }
    }
    Ok(())
}

pub fn release(paths: &Paths, id: &str, now: DateTime<Utc>) -> Result<()> {
    let _lock = paths.lock()?;
    let mut st = state::load(paths)?;
    let p = st
        .pickups
        .iter_mut()
        .find(|p| p.id == id && p.status == Status::UnknownStart)
        .ok_or_else(|| Error::not_found(format!("no pickup {id} with an unknown start")))?;
    if p.team.as_ref().is_some_and(|t| !t.all_exited()) {
        return Err(Error::conflict("the team still has running workers"));
    }
    p.status = Status::Failed;
    p.reason = Some("released by the user".into());
    p.updated_at = ts(now);
    Audit::new(paths).append("start_released", json!({"pickup": id}))?;
    state::save(paths, &mut st)
}

fn refresh_runs(pass: &mut Pass, deps: &Deps) -> Result<()> {
    for i in 0..pass.state.pickups.len() {
        let p = &pass.state.pickups[i];
        if p.status != Status::Started || p.run_exited {
            continue;
        }
        let Some(run) = p.run_id.clone() else {
            continue;
        };
        let state = deps.runs.status(&run);
        if matches!(state, RunState::Exited | RunState::Succeeded) {
            let id = p.id.clone();
            pass.state.pickups[i].run_exited = true;
            pass.state.pickups[i].run_clean = state == RunState::Succeeded;
            pass.audit
                .append("run_exited", json!({"pickup": id, "run": run}))?;
        }
    }
    Ok(())
}

fn publish_phase(pass: &mut Pass, deps: &Deps) -> Result<()> {
    for i in 0..pass.state.pickups.len() {
        if !pass.state.pickups[i].awaits_publish() {
            continue;
        }
        pass.state.pickups[i].publish_attempts += 1;
        state::save(pass.paths, &mut pass.state)?;
        let p = pass.state.pickups[i].clone();
        match deps.publisher.publish(&p) {
            Ok(url) => {
                pass.state.pickups[i].pr_url = Some(url.clone());
                pass.state.pickups[i].publish_error = None;
                pass.audit.append(
                    "published",
                    json!({"pickup": p.id, "rule": p.rule, "task": p.key, "pr_url": url}),
                )?;
                let p = pass.state.pickups[i].clone();
                pass.event(&p, "published");
            }
            Err(e) if state::is_held(&e) => {
                let mut held = deps.publisher.take_held().unwrap_or_default();
                held.at = ts(deps.now);
                pass.state.pickups[i].publish_attempts = state::MAX_PUBLISH_ATTEMPTS;
                pass.state.pickups[i].publish_error = None;
                pass.audit.append(
                    "publish_held",
                    json!({"pickup": p.id, "rule": p.rule, "task": p.key, "categories": held.categories, "findings": held.findings}),
                )?;
                pass.state.pickups[i].held = Some(held);
                let p = pass.state.pickups[i].clone();
                pass.event(&p, "held");
            }
            Err(e) => {
                pass.state.pickups[i].publish_error = Some(e.message.clone());
                let attempts = pass.state.pickups[i].publish_attempts;
                pass.audit.append(
                    "publish_failed",
                    json!({"pickup": p.id, "rule": p.rule, "task": p.key, "error": e.message, "attempt": attempts, "final": attempts >= state::MAX_PUBLISH_ATTEMPTS}),
                )?;
                let p = pass.state.pickups[i].clone();
                pass.event(&p, "publish_failed");
            }
        }
        state::save(pass.paths, &mut pass.state)?;
    }
    Ok(())
}

const FIXED_REFUSALS: [&str; 2] = [
    "a cloud task run carries only the title and description",
    "bundle permission_mode differs from the effective mode",
];

fn is_fixed_refusal(reason: &str) -> bool {
    FIXED_REFUSALS.iter().any(|r| reason.contains(r))
}

fn note_key(rule: &Rule, task: tmgr_ipc::api::TaskRef) -> String {
    format!("{}/{}", rule.name, task.task_id)
}

fn taken(
    pass: &mut Pass,
    deps: &Deps,
    rule: &Rule,
    task: tmgr_ipc::api::TaskRef,
    key: &str,
    f: &crate::taken::Fresh,
) -> Result<()> {
    let holders: Vec<String> = f
        .holders
        .iter()
        .map(|h| format!("{} ({})", h.name, h.kind))
        .collect();
    let fingerprint = f.fingerprint();
    pass.skip_once(
        format!("taken:{}", note_key(rule, task)),
        fingerprint.clone(),
        &rule.name,
        key,
        f.reason(),
        json!({"holders": holders}),
    )?;
    let nkey = note_key(rule, task);
    if !f.holders.is_empty() && pass.state.taken_notes.get(&nkey) != Some(&fingerprint) {
        pass.state.taken_notes.insert(nkey, fingerprint);
        if let Err(e) = deps.fresh.comment(rule, task, &f.comment()) {
            pass.audit.append(
                "taken_comment_failed",
                json!({"rule": rule.name, "task": key, "error": e.message}),
            )?;
        }
    }
    Ok(())
}

enum Continuation {
    Refused(String),
    Allowed { full_name: Option<String> },
}

fn continuation_refusal(
    deps: &Deps,
    rule: &Rule,
    p: &Pickup,
    now: DateTime<Utc>,
) -> Result<Continuation> {
    use Continuation::{Allowed, Refused};
    let Some(stored) = p.cloud.as_ref() else {
        return Ok(Refused("only a cloud run can be continued".into()));
    };
    if stored.claim.signed_at < (now - Duration::hours(APPROVAL_TTL_HOURS)).timestamp() {
        return Ok(Refused(format!(
            "the approval was signed more than {APPROVAL_TTL_HOURS} hours ago; confirm the task again"
        )));
    }
    let ws = match deps.cloud.allow(&rule.workspace, now) {
        Ok(ws) => ws,
        Err(m) => return Ok(Refused(m)),
    };
    match deps.cloud.gate(rule, &ws, p.task.task_id)? {
        Gated::Ready(t) if t.claim == stored.claim => Ok(Allowed {
            full_name: t.full_name,
        }),
        Gated::Ready(_) => Ok(Refused(
            "the approval of the task changed since the run paused".into(),
        )),
        Gated::Refused { reason, .. } => Ok(Refused(reason)),
    }
}

fn look_failed(
    pass: &mut Pass,
    rule: &Rule,
    task: tmgr_ipc::api::TaskRef,
    key: &str,
    e: &Error,
) -> Result<()> {
    pass.skip_once(
        format!("taken:{}", note_key(rule, task)),
        format!("look:{}", e.message),
        &rule.name,
        key,
        "taken_check_failed",
        json!({"detail": e.message}),
    )?;
    Ok(())
}

fn scan_rule(pass: &mut Pass, rule: &Rule, deps: &Deps) -> Result<Vec<Candidate>> {
    let found = if rules::is_cloud(rule) {
        CloudSource {
            api: deps.cloud,
            now: deps.now,
        }
        .candidates(rule)
    } else {
        deps.source.candidates(rule)
    };
    let scan = match found {
        Ok(c) => c,
        Err(e) => {
            pass.audit.append(
                "source_error",
                json!({"rule": rule.name, "error": e.message}),
            )?;
            pass.report
                .events
                .push(json!({"rule": rule.name, "outcome": "source_error", "reason": e.message}));
            return Ok(Vec::new());
        }
    };
    let candidates = scan.candidates;
    for r in scan.refusals {
        if !deps.policy.selects(r.task_id) {
            continue;
        }
        pass.skip_once(
            format!("{}/{}", rule.name, r.task_id),
            format!("gate:{}", r.reason),
            &rule.name,
            &r.key,
            "cloud_gate_refused",
            json!({"detail": r.reason}),
        )?;
    }
    if scan.complete {
        let present: BTreeSet<i64> = candidates.iter().map(|c| c.task.task_id).collect();
        let prefix = format!("{}/", rule.name);
        pass.state.taken_notes.retain(|k, _| {
            k.strip_prefix(&prefix)
                .and_then(|id| id.parse::<i64>().ok())
                .is_none_or(|id| present.contains(&id))
        });
        for i in 0..pass.state.pickups.len() {
            let p = &pass.state.pickups[i];
            if p.rule == rule.name
                && !p.released
                && !present.contains(&p.task.task_id)
                && p.status != Status::Starting
                && !(p.continues.is_some()
                    && matches!(p.status, Status::PendingApproval | Status::Approved))
            {
                let (id, status) = (p.id.clone(), p.status);
                if matches!(status, Status::PendingApproval | Status::Approved) {
                    pass.set(
                        i,
                        Status::Expired,
                        Some("the task no longer matches the rule".into()),
                    );
                }
                pass.state.pickups[i].released = true;
                pass.audit.append(
                    "released",
                    json!({"pickup": id, "rule": rule.name, "was": status.name()}),
                )?;
            }
        }
    } else {
        pass.skip_once(
            format!("{}/scan", rule.name),
            "incomplete".into(),
            &rule.name,
            "",
            "scan_incomplete",
            json!({}),
        )?;
    }
    for c in &candidates {
        if !deps.policy.selects(c.task.task_id) {
            continue;
        }
        let skey = format!("{}/{}", rule.name, c.task.task_id);
        let trusted = rule.trusted_authors.iter().any(|a| a == c.author.name());
        if !trusted {
            pass.skip_once(
                skey,
                format!("author:{}", c.author.name()),
                &rule.name,
                &c.key,
                "author_not_trusted",
                json!({"author": c.author.name()}),
            )?;
            continue;
        }
        let stale = pass.state.pickups.iter().position(|p| {
            p.rule == rule.name
                && p.task.task_id == c.task.task_id
                && !p.released
                && p.cloud.is_some()
                && p.status == Status::Failed
                && p.run_id.is_none()
                && p.reason.as_deref().is_some_and(is_fixed_refusal)
                && p.bundle_sha256
                    != bundle_of(rule, c, &p.bundle.launch.cwd, &deps.policy).sha256()
        });
        if let Some(i) = stale {
            let (old, cwd) = (
                pass.state.pickups[i].id.clone(),
                pass.state.pickups[i].bundle.launch.cwd.clone(),
            );
            deps.workdirs.discard(&old, &cwd);
            pass.state.pickups[i].released = true;
            pass.state.pickups[i].clones.clear();
            pass.audit.append(
                "retried",
                json!({"pickup": old, "rule": rule.name, "task": c.key}),
            )?;
        }
        let existing = pass.state.pickups.iter().position(|p| {
            p.rule == rule.name && p.task.task_id == c.task.task_id && (!p.released || p.occupies())
        });
        if let Some(i) = existing.filter(|&i| {
            !pass.state.pickups[i].released
                && matches!(
                    pass.state.pickups[i].status,
                    Status::PendingApproval | Status::Approved
                )
        }) {
            if deps.fresh.look(rule, c.task).is_ok_and(|f| {
                !f.has_persona && !deps.policy.persona_optional(&rule.name, c.task.task_id)
            }) {
                let id = pass.state.pickups[i].id.clone();
                pass.set(
                    i,
                    Status::Expired,
                    Some("skipped_taken: persona_missing".into()),
                );
                pass.state.pickups[i].released = true;
                pass.audit.append(
                    "skipped_taken",
                    json!({"pickup": id, "rule": rule.name, "task": c.key, "reason": "persona_missing"}),
                )?;
                let p = pass.state.pickups[i].clone();
                pass.event(&p, "skipped_taken");
                continue;
            }
        }
        if existing.is_none() {
            match deps.fresh.look(rule, c.task) {
                Ok(f) if f.free_with(deps.policy.persona_optional(&rule.name, c.task.task_id)) => {
                    pass.state.taken_notes.remove(&note_key(rule, c.task));
                }
                Ok(f) => {
                    taken(pass, deps, rule, c.task, &c.key, &f)?;
                    continue;
                }
                Err(e) => {
                    look_failed(pass, rule, c.task, &c.key, &e)?;
                    continue;
                }
            }
        }
        let (id, cwd) = match existing {
            Some(i) => (
                pass.state.pickups[i].id.clone(),
                pass.state.pickups[i].bundle.launch.cwd.clone(),
            ),
            None => {
                let id = new_id(&pass.state, &rule.name, c.task.task_id, pass.now);
                let Some(dir) = run_dir(rule, c.cloud.as_ref(), &id) else {
                    continue;
                };
                (id, dir.to_string_lossy().into_owned())
            }
        };
        let bundle = bundle_of(rule, c, &cwd, &deps.policy);
        if let Err(m) = bundle.validate() {
            pass.skip_once(
                skey,
                format!("invalid:{m}"),
                &rule.name,
                &c.key,
                "bundle_invalid",
                json!({"detail": m}),
            )?;
            continue;
        }
        let limit = if c.cloud.is_some() {
            MAX_CLOUD_BUNDLE
        } else {
            MAX_BUNDLE
        };
        if bundle.canonical().len() > limit || c.persona_text.len() > MAX_BUNDLE {
            pass.skip_once(
                skey,
                "too_large".into(),
                &rule.name,
                &c.key,
                "bundle_too_large",
                json!({"limit": MAX_BUNDLE}),
            )?;
            continue;
        }
        let sha = bundle.sha256();
        match existing {
            Some(i) => {
                let p = &pass.state.pickups[i];
                if p.bundle_sha256 != sha
                    && matches!(p.status, Status::PendingApproval | Status::Approved)
                {
                    let voided = p.status == Status::Approved;
                    let old = p.bundle_sha256.clone();
                    let p = &mut pass.state.pickups[i];
                    p.bundle = bundle;
                    p.bundle_sha256 = sha.clone();
                    p.context_tainted = c.context_tainted;
                    p.persona_text = c.persona_text.clone();
                    p.cloud = c.cloud.clone();
                    p.approved_by = None;
                    p.profile_pin = None;
                    pass.set(i, Status::PendingApproval, None);
                    pass.audit.append(
                        if voided { "approval_voided" } else { "bundle_changed" },
                        json!({"pickup": id, "rule": rule.name, "task": c.key, "old_sha256": old, "new_sha256": sha}),
                    )?;
                    let p = pass.state.pickups[i].clone();
                    pass.event(
                        &p,
                        if voided {
                            "approval_voided"
                        } else {
                            "bundle_changed"
                        },
                    );
                    if c.cloud.is_some() && rule.auto {
                        if let Ok(pin) = pin_of(rule, true, deps) {
                            pass.state.pickups[i].approved_by = Some("rule-auto".into());
                            pass.state.pickups[i].profile_pin = Some(pin);
                            pass.set(i, Status::Approved, None);
                            pass.audit.append(
                                "auto_approved",
                                json!({"pickup": id, "rule": rule.name, "task": c.key, "bundle_sha256": sha}),
                            )?;
                        }
                    }
                } else if matches!(p.status, Status::PendingApproval | Status::Approved) {
                    pass.state.pickups[i].cloud = c.cloud.clone();
                }
            }
            None => {
                let pin = if rule.auto && !c.context_tainted {
                    pin_of(rule, c.cloud.is_some(), deps).ok()
                } else {
                    None
                };
                let auto = pin.is_some();
                let now = ts(pass.now);
                pass.state.pickups.push(Pickup {
                    id: id.clone(),
                    rule: rule.name.clone(),
                    task: c.task,
                    key: c.key.clone(),
                    status: if auto {
                        Status::Approved
                    } else {
                        Status::PendingApproval
                    },
                    bundle,
                    bundle_sha256: sha.clone(),
                    context_tainted: c.context_tainted,
                    created_at: now.clone(),
                    updated_at: now,
                    approved_by: auto.then(|| "rule-auto".to_string()),
                    run_id: None,
                    reason: None,
                    released: false,
                    persona_text: c.persona_text.clone(),
                    profile_pin: pin,
                    run_exited: false,
                    run_clean: false,
                    attempt: 1,
                    cloud: c.cloud.clone(),
                    pr_url: None,
                    publish_attempts: 0,
                    publish_error: None,
                    clones: Vec::new(),
                    held: None,
                    paused_draft: false,
                    wip_heads: BTreeMap::new(),
                    continues: None,
                    continued_by: None,
                    team: None,
                    finish_marker: false,
                    exit_attempts: 0,
                    exit_sent_at: None,
                    exit_noted: false,
                });
                pass.audit.append(
                    "candidate",
                    json!({"pickup": id, "rule": rule.name, "task": c.key, "bundle_sha256": sha, "author": c.author.name(), "tainted": c.context_tainted, "decision": if auto { "auto_approved" } else { "pending_approval" }}),
                )?;
                let p = pass.state.pickups.last().cloned().expect("just pushed");
                pass.event(
                    &p,
                    if auto {
                        "auto_approved"
                    } else {
                        "pending_approval"
                    },
                );
            }
        }
    }
    Ok(candidates)
}

fn expire_stale(pass: &mut Pass) -> Result<()> {
    let limit = pass.now - Duration::hours(APPROVAL_TTL_HOURS);
    for i in 0..pass.state.pickups.len() {
        let p = &pass.state.pickups[i];
        if matches!(p.status, Status::PendingApproval | Status::Approved) && !p.released {
            let stale = DateTime::parse_from_rfc3339(&p.updated_at)
                .is_ok_and(|t| t.with_timezone(&Utc) < limit);
            if stale {
                let id = p.id.clone();
                pass.set(
                    i,
                    Status::Expired,
                    Some("not started within 24 hours".into()),
                );
                pass.audit.append("expired", json!({"pickup": id}))?;
            }
        }
    }
    Ok(())
}

fn back_to_pending(pass: &mut Pass, i: usize, event: &str, fields: Value) -> Result<()> {
    pass.audit.append(event, fields)?;
    pass.state.pickups[i].approved_by = None;
    pass.state.pickups[i].profile_pin = None;
    pass.set(i, Status::PendingApproval, None);
    Ok(())
}

fn start_phase(
    pass: &mut Pass,
    rules: &[Rule],
    fresh: &[(String, Vec<Candidate>)],
    deps: &Deps,
) -> Result<()> {
    let mut begun = 0usize;
    for i in deps.policy.start_order(&pass.state) {
        let p = &pass.state.pickups[i];
        if p.status != Status::Approved || p.released {
            continue;
        }
        let (id, rule_name, key) = (p.id.clone(), p.rule.clone(), p.key.clone());
        let Some(rule) = rules.iter().find(|r| r.name == rule_name) else {
            pass.set(
                i,
                Status::Expired,
                Some("the rule was removed or is refused".into()),
            );
            pass.audit.append(
                "expired",
                json!({"pickup": id, "reason": "rule_unavailable"}),
            )?;
            continue;
        };
        let task_id = pass.state.pickups[i].task.task_id;
        let rule = &effective_rule(rule, &deps.policy, task_id);
        if let Err(e) = check_rule(rule, deps) {
            pass.set(
                i,
                Status::Expired,
                Some(format!("rule refused: {}", e.message)),
            );
            pass.audit.append(
                "start_refused",
                json!({"pickup": id, "rule": rule_name, "reason": e.message}),
            )?;
            continue;
        }
        if rule
            .hours
            .as_deref()
            .is_some_and(|h| !hours_contains(h, deps.local_minutes))
        {
            continue;
        }
        if pass.state.live_count(Some(&rule_name)) >= rule.max_concurrent as usize
            || deps.policy.blocks_start(
                pass.state.live_count(None),
                begun,
                pass.state.pickups[i].task.task_id,
            )
        {
            continue;
        }
        if deps.policy.group_busy(&pass.state, task_id) {
            continue;
        }
        let request = team::request_of(&pass.state, pass.state.pickups[i].task);
        if request.is_some() && deps.policy.is_autopilot() {
            continue;
        }
        let mut cwd = pass.state.pickups[i].bundle.launch.cwd.clone();
        if run_dir(rule, pass.state.pickups[i].cloud.as_ref(), &id)
            .is_none_or(|d| d.to_string_lossy() != cwd)
        {
            pass.set(
                i,
                Status::Failed,
                Some("run directory does not match the pickup".into()),
            );
            pass.audit.append(
                "start_refused",
                json!({"pickup": id, "reason": "cwd_mismatch"}),
            )?;
            continue;
        }
        let continuing = pass.state.pickups[i].continues.is_some();
        let current = fresh
            .iter()
            .find(|(n, _)| *n == rule_name)
            .and_then(|(_, cs)| {
                cs.iter()
                    .find(|c| c.task.task_id == pass.state.pickups[i].task.task_id)
            })
            .map(|c| bundle_of(rule, c, &cwd, &deps.policy).sha256());
        if !continuing && current.as_deref() != Some(pass.state.pickups[i].bundle_sha256.as_str()) {
            back_to_pending(
                pass,
                i,
                "start_refused",
                json!({"pickup": id, "rule": rule_name, "reason": "content_changed_before_start"}),
            )?;
            continue;
        }
        let is_cloud = pass.state.pickups[i].cloud.is_some();
        let pin_now = pin_of(rule, is_cloud, deps);
        let pin = match (pin_now, pass.state.pickups[i].profile_pin.clone()) {
            (Ok(now), Some(approved)) if now == approved => approved,
            _ => {
                back_to_pending(
                    pass,
                    i,
                    "start_refused",
                    json!({"pickup": id, "rule": rule_name, "reason": "profile_changed_since_approval"}),
                )?;
                continue;
            }
        };
        let task = pass.state.pickups[i].task;
        let looked = if continuing {
            deps.fresh.look_resumable(rule, task)
        } else {
            deps.fresh.look(rule, task)
        };
        match looked {
            Ok(f) if f.free_with(deps.policy.persona_optional(&rule.name, task.task_id)) => {
                pass.state.taken_notes.remove(&note_key(rule, task));
            }
            Ok(f) => {
                taken(pass, deps, rule, task, &key, &f)?;
                pass.set(
                    i,
                    Status::Expired,
                    Some(if f.holders.is_empty() {
                        format!("skipped_taken: {}", f.reason())
                    } else {
                        format!(
                            "skipped_taken: the task was taken before the run started ({})",
                            f.holders
                                .iter()
                                .map(|h| format!("{} ({})", h.name, h.kind))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    }),
                );
                pass.state.pickups[i].released = true;
                pass.audit.append(
                    "skipped_taken",
                    json!({"pickup": id, "rule": rule_name, "task": key, "reason": f.reason()}),
                )?;
                let p = pass.state.pickups[i].clone();
                pass.event(&p, "skipped_taken");
                continue;
            }
            Err(e) => {
                look_failed(pass, rule, task, &key, &e)?;
                continue;
            }
        }
        let mut single_name = None;
        if continuing {
            match continuation_refusal(deps, rule, &pass.state.pickups[i], pass.now) {
                Ok(Continuation::Allowed { full_name }) => single_name = full_name,
                Ok(Continuation::Refused(reason)) => {
                    pass.set(
                        i,
                        Status::Expired,
                        Some(format!("continuation refused: {reason}")),
                    );
                    pass.state.pickups[i].released = true;
                    pass.audit.append(
                        "start_refused",
                        json!({"pickup": id, "rule": rule_name, "reason": reason}),
                    )?;
                    let p = pass.state.pickups[i].clone();
                    pass.event(&p, "expired");
                    continue;
                }
                Err(e) => {
                    look_failed(pass, rule, task, &key, &e)?;
                    continue;
                }
            }
        }
        let request = request.filter(|_| !continuing);
        let (pin, lead_model) = match &request {
            None => (pin, None),
            Some(req) => {
                if let Some(reason) = team::refusal_for(rule, &pass.state.pickups[i]) {
                    team::refuse_start(pass, i, reason)?;
                    continue;
                }
                let (lead_model, _) = state::team_models(req.mode);
                match team::member_pin(rule, is_cloud, deps, lead_model, &pin) {
                    Ok(team_pin) => (team_pin, Some(team::commit_team(pass, i, req))),
                    Err(e) => {
                        team::refuse_start(pass, i, &e)?;
                        continue;
                    }
                }
            }
        };
        if lead_model.is_some() {
            cwd.clone_from(&pass.state.pickups[i].bundle.launch.cwd);
        }
        let p = pass.state.pickups[i].clone();
        pass.set(i, Status::Starting, None);
        state::save(pass.paths, &mut pass.state)?;
        pass.audit.append(
            "starting",
            json!({"pickup": id, "rule": rule_name, "task": key, "bundle_sha256": p.bundle_sha256, "approved_by": p.approved_by, "cwd": cwd}),
        )?;
        let plans = p
            .cloud
            .as_ref()
            .filter(|c| !c.repos.is_empty())
            .map(|c| plan_clones(&c.repos).map_err(|e| e.message));
        let prepared = match (&p.cloud, &plans) {
            (_, Some(Err(m))) => Err(Error::new(Kind::Forbidden, m.clone())),
            (Some(c), None) if lead_model.is_some() => {
                deps.workdirs
                    .prepare_member(&rule.repos[0], &id, &cwd, &c.branch)
            }
            (None, _) if lead_model.is_some() => {
                deps.workdirs
                    .prepare_member(&rule.repos[0], &id, &cwd, &branch_name(&id))
            }
            (Some(c), Some(Ok(plans))) if lead_model.is_some() => {
                deps.workdirs.prepare_member_multi(
                    &plans[0].path,
                    &id,
                    &cwd,
                    &plans
                        .iter()
                        .map(|c| (c.name.clone(), c.path.clone()))
                        .collect::<Vec<_>>(),
                    &c.branch,
                )
            }
            (Some(c), Some(Ok(plans))) if continuing => deps.workdirs.prepare_continue(
                &plans[0].path,
                &id,
                &cwd,
                &plans
                    .iter()
                    .map(|c| (c.name.clone(), c.path.clone()))
                    .collect::<Vec<_>>(),
                &c.branch,
                &p.wip_heads,
                &plans
                    .iter()
                    .map(|c| (c.name.clone(), c.full_name.clone()))
                    .collect(),
            ),
            (Some(c), None) if continuing => deps.workdirs.prepare_continue(
                &rule.repos[0],
                &id,
                &cwd,
                &[],
                &c.branch,
                &p.wip_heads,
                &single_name
                    .map(|n| (String::new(), n))
                    .into_iter()
                    .collect(),
            ),
            (None, _) if continuing => Err(Error::internal("only a cloud run can be continued")),
            (Some(c), Some(Ok(plans))) => deps.workdirs.prepare_multi(
                &plans[0].path,
                &id,
                &cwd,
                &plans
                    .iter()
                    .map(|c| (c.name.clone(), c.path.clone()))
                    .collect::<Vec<_>>(),
                &c.branch,
            ),
            (Some(c), None) => deps
                .workdirs
                .prepare_branch(&rule.repos[0], &id, &cwd, &c.branch),
            (None, _) => deps.workdirs.prepare(&rule.repos[0], &id, &cwd),
        };
        if let Err(e) = prepared {
            pass.set(i, Status::Failed, Some(e.message.clone()));
            state::save(pass.paths, &mut pass.state)?;
            pass.audit.append(
                "start_failed",
                json!({"pickup": id, "rule": rule_name, "error": e.message, "stage": "clone"}),
            )?;
            let p = pass.state.pickups[i].clone();
            pass.event(&p, "failed");
            continue;
        }
        if lead_model.is_some() {
            let branch = p
                .cloud
                .as_ref()
                .map_or_else(|| branch_name(&id), |c| c.branch.clone());
            let dir = std::path::Path::new(&cwd);
            let bases: std::collections::BTreeMap<String, String> = match &plans {
                Some(Ok(plans)) => plans
                    .iter()
                    .filter_map(|c| {
                        crate::workdir::clone_tip(&dir.join(&c.name), &branch)
                            .map(|sha| (c.name.clone(), sha))
                    })
                    .collect(),
                _ => crate::workdir::clone_tip(dir, &branch)
                    .map(|sha| (String::new(), sha))
                    .into_iter()
                    .collect(),
            };
            if let Some(t) = pass.state.pickups[i].team.as_mut() {
                t.lead_bases = bases;
            }
        }
        let pin_now = match lead_model {
            Some(model) => team::member_pin(rule, p.cloud.is_some(), deps, model, &pin).ok(),
            None => pin_of(rule, p.cloud.is_some(), deps).ok(),
        };
        if pin_now != Some(pin.clone()) {
            deps.workdirs.discard(&id, &cwd);
            pass.set(
                i,
                Status::Failed,
                Some("the agent profile changed while the run was prepared".into()),
            );
            state::save(pass.paths, &mut pass.state)?;
            pass.audit.append(
                "start_refused",
                json!({"pickup": id, "rule": rule_name, "reason": "profile_changed_during_start"}),
            )?;
            let p = pass.state.pickups[i].clone();
            pass.event(&p, "failed");
            continue;
        }
        let mut clone_specs = Vec::new();
        if let Some(Ok(plans)) = &plans {
            let mut ids = Vec::new();
            for plan in plans {
                let dir = std::path::Path::new(&cwd).join(&plan.name);
                match deps.workdirs.identity(&dir) {
                    Some((dev, ino)) => ids.push(PickupClone {
                        name: plan.name.clone(),
                        dev,
                        ino,
                    }),
                    None => break,
                }
                clone_specs.push(CloneSpec {
                    name: plan.name.clone(),
                    clone_of: plan.path.clone(),
                });
            }
            if ids.len() != plans.len() {
                deps.workdirs.discard(&id, &cwd);
                pass.set(
                    i,
                    Status::Failed,
                    Some("a clone of the run is missing after it was prepared".into()),
                );
                state::save(pass.paths, &mut pass.state)?;
                pass.audit.append(
                    "start_failed",
                    json!({"pickup": id, "rule": rule_name, "error": "clone_missing", "stage": "clone"}),
                )?;
                let p = pass.state.pickups[i].clone();
                pass.event(&p, "failed");
                continue;
            }
            pass.state.pickups[i].clones = ids;
            state::save(pass.paths, &mut pass.state)?;
        }
        let finish_marker = lead_model.is_none() && rule.profile == team::TEAM_PROFILE;
        if finish_marker && !team::clear_marker(std::path::Path::new(&cwd)) {
            deps.workdirs.discard(&id, &cwd);
            pass.state.pickups[i].clones.clear();
            let error = "a stale finish marker could not be removed";
            pass.set(i, Status::Failed, Some(error.into()));
            state::save(pass.paths, &mut pass.state)?;
            pass.audit.append(
                "start_failed",
                json!({"pickup": id, "rule": rule_name, "error": error}),
            )?;
            let p = pass.state.pickups[i].clone();
            pass.event(&p, "failed");
            continue;
        }
        pass.state.pickups[i].finish_marker = finish_marker;
        let p = pass.state.pickups[i].clone();
        let req = StartRequest {
            permission_mode: if p.cloud.is_some() {
                mode_name(rule.mode.as_deref())
            } else {
                PERMISSION_MODE
            },
            start_key: p.start_key(),
            rule: rule_name.clone(),
            trigger: format!("rule:{rule_name}"),
            profile: rule.profile.clone(),
            model: lead_model
                .map(str::to_string)
                .or_else(|| rule.model.clone()),
            cwd,
            clone_of: match &plans {
                Some(Ok(plans)) => plans[0].path.clone(),
                _ => rule.repos[0].clone(),
            },
            clones: clone_specs,
            exe_path: pin.exe_path.clone(),
            exe_sha256: pin.exe_sha256.clone(),
            argv_sha256: pin.argv_sha256(),
            name: format!("{key} rule:{rule_name}").chars().take(64).collect(),
            task: p.task,
            bundle: p.bundle.clone(),
            bundle_sha256: p.bundle_sha256.clone(),
            cloud: p.cloud.as_ref().map(|c| c.claim.clone()),
            unattended: p.cloud.is_some(),
            team: lead_model.map(|_| TeamLink {
                role: TeamRole::Lead,
                of: id.clone(),
            }),
            finish_marker,
        };
        match deps.runs.create(&req) {
            Ok(run_id) => {
                begun += 1;
                pass.state.pickups[i].run_id = Some(run_id.clone());
                pass.set(i, Status::Started, None);
                state::save(pass.paths, &mut pass.state)?;
                pass.audit.append(
                    "started",
                    json!({"pickup": id, "rule": rule_name, "task": key, "run": run_id}),
                )?;
                let p = pass.state.pickups[i].clone();
                pass.event(&p, "started");
            }
            Err(e) if e.kind == Kind::Offline => {
                begun += 1;
                pass.set(
                    i,
                    Status::UnknownStart,
                    Some("the runner did not confirm the start; the slot is kept until the run is found or released".into()),
                );
                state::save(pass.paths, &mut pass.state)?;
                pass.audit.append(
                    "start_unconfirmed",
                    json!({"pickup": id, "rule": rule_name, "error": e.message}),
                )?;
            }
            Err(e) => {
                deps.workdirs.discard(&id, &p.bundle.launch.cwd);
                pass.state.pickups[i].clones.clear();
                pass.set(i, Status::Failed, Some(e.message.clone()));
                state::save(pass.paths, &mut pass.state)?;
                pass.audit.append(
                    "start_failed",
                    json!({"pickup": id, "rule": rule_name, "error": e.message}),
                )?;
                let p = pass.state.pickups[i].clone();
                pass.event(&p, "failed");
            }
        }
    }
    Ok(())
}

/// Whether the next pass may talk to the runner: a pickup is approved, starting or running, or an
/// enabled rule may approve and start one by itself.
pub fn needs_runner(paths: &Paths) -> Result<bool> {
    let loaded = rules::load(paths)?;
    let st = state::load(paths)?;
    if !loaded.file.enabled {
        return Ok(st.pickups.iter().any(|p| p.has_live_team()));
    }
    let open = st.pickups.iter().any(|p| {
        matches!(
            p.status,
            Status::Approved | Status::Starting | Status::UnknownStart
        ) || (p.status == Status::Started && !p.run_exited)
            || p.has_live_team()
    });
    Ok(open || (!st.paused && loaded.file.rules.iter().any(|r| r.auto)))
}

fn stop_teams(paths: &Paths, audit: Audit, deps: &Deps) -> Result<()> {
    let mut pass = Pass {
        paths,
        audit,
        state: state::load(paths)?,
        report: PassReport::default(),
        touched: BTreeSet::new(),
        now: deps.now,
    };
    refresh_runs(&mut pass, deps)?;
    team::team_stop_phase(&mut pass, deps)?;
    state::save(paths, &mut pass.state)
}

pub fn run_once(paths: &Paths, deps: &Deps) -> Result<PassReport> {
    let _lock = paths.lock()?;
    let audit = Audit::new(paths);
    let loaded = rules::load(paths)?;
    let report = PassReport {
        enabled: loaded.file.enabled,
        ..PassReport::default()
    };
    if !loaded.file.enabled {
        stop_teams(paths, audit, deps)?;
        return Ok(report);
    }
    if rules::is_tampered(paths, &loaded)? {
        let _ = audit.append("config_tampered", json!({"config_sha256": loaded.sha256}));
        let _ = stop_teams(paths, Audit::new(paths), deps);
        return Err(Error::new(
            Kind::Forbidden,
            "queue.toml or the audit log changed outside `tmgr queue`",
        )
        .hint("review the files, then confirm with `tmgr queue enable`"));
    }
    rules::check_version(&loaded.file)?;
    let mut pass = Pass {
        paths,
        audit,
        state: state::load(paths)?,
        report,
        touched: BTreeSet::new(),
        now: deps.now,
    };
    recover(&mut pass, deps)?;
    refresh_runs(&mut pass, deps)?;
    let starts = !pass.state.paused && deps.policy.starts_allowed;
    team::team_phase(&mut pass, &loaded.file.rules, deps, starts)?;
    solo::solo_exit_phase(&mut pass, deps)?;
    if pass.state.paused {
        pass.report.paused = true;
        state::save(paths, &mut pass.state)?;
        return Ok(pass.report);
    }
    publish_phase(&mut pass, deps)?;
    let mut valid: Vec<Rule> = Vec::new();
    let mut fresh: Vec<(String, Vec<Candidate>)> = Vec::new();
    for rule in &loaded.file.rules {
        if let Err(e) = check_rule(rule, deps) {
            let key = format!("rule:{}", rule.name);
            pass.skip_once(
                key,
                e.message.clone(),
                &rule.name,
                "",
                "rule_refused",
                json!({"detail": e.message}),
            )?;
            continue;
        }
        let cs = scan_rule(&mut pass, rule, deps)?;
        valid.push(rule.clone());
        fresh.push((rule.name.clone(), cs));
    }
    let touched = std::mem::take(&mut pass.touched);
    pass.state.skips.retain(|k, _| touched.contains(k));
    expire_stale(&mut pass)?;
    state::save(paths, &mut pass.state)?;
    start_phase(&mut pass, &valid, &fresh, deps)?;
    state::save(paths, &mut pass.state)?;
    Ok(pass.report)
}

#[derive(Debug, Clone, Serialize)]
pub struct PausedDraft {
    pub pr_url: Option<String>,
    pub held: bool,
    pub commits: Vec<(String, String)>,
}

fn clone_dirs(p: &Pickup) -> Vec<(String, std::path::PathBuf)> {
    let cwd = std::path::PathBuf::from(&p.bundle.launch.cwd);
    if p.clones.is_empty() {
        vec![(String::new(), cwd)]
    } else {
        p.clones
            .iter()
            .map(|c| (c.name.clone(), cwd.join(&c.name)))
            .collect()
    }
}

/// After the run has exited: saves the tracked changes of its clone(s) as a WIP commit on the task branch and
/// publishes through the same publisher as a normal run, as a draft. The pickup is marked first, so the
/// normal publish phase never retries it.
pub fn pause_to_draft(
    paths: &Paths,
    deps: &Deps,
    pickup_id: &str,
    note: &str,
) -> Result<PausedDraft> {
    let _lock = paths.lock()?;
    let audit = Audit::new(paths);
    let loaded = rules::load(paths)?;
    if !loaded.file.enabled {
        return Err(Error::conflict("the queue is off"));
    }
    if rules::is_tampered(paths, &loaded)? {
        let _ = audit.append("config_tampered", json!({"config_sha256": loaded.sha256}));
        return Err(Error::new(
            Kind::Forbidden,
            "queue.toml or the audit log changed outside `tmgr queue`",
        ));
    }
    let mut st = state::load(paths)?;
    let i = st
        .pickups
        .iter()
        .position(|p| p.id == pickup_id)
        .ok_or_else(|| Error::not_found(format!("no pickup {pickup_id}")))?;
    let p = st.pickups[i].clone();
    let claim = p
        .cloud
        .as_ref()
        .ok_or_else(|| Error::conflict("only cloud pickups are published"))?;
    if p.status != Status::Started || !p.run_exited {
        return Err(Error::conflict("the run has not exited"));
    }
    if p.team.as_ref().is_some_and(|t| !t.all_exited()) {
        return Err(Error::conflict("the team still has running workers"));
    }
    if p.pr_url.is_some() || p.held.is_some() || p.paused_draft {
        return Err(Error::conflict(
            "this pickup was already published, held or paused",
        ));
    }
    if p.publish_attempts >= state::MAX_PUBLISH_ATTEMPTS {
        return Err(Error::conflict("publish attempts are used up"));
    }
    let branch = claim.branch.clone();
    st.pickups[i].paused_draft = true;
    st.pickups[i].publish_attempts += 1;
    state::save(paths, &mut st)?;
    let source_repos: Vec<String> = loaded
        .file
        .rules
        .iter()
        .find(|r| r.name == p.rule)
        .map(|r| r.repos.clone())
        .unwrap_or_default();
    let mut commits = Vec::new();
    for (name, dir) in clone_dirs(&p) {
        if !name.is_empty() {
            let expected = p
                .clones
                .iter()
                .find(|c| c.name == name)
                .map(|c| (c.dev, c.ino));
            if crate::workdir::clone_identity(&dir) != expected {
                return fail_draft(
                    &audit,
                    paths,
                    &mut st,
                    i,
                    "a clone is not the folder this run started with",
                );
            }
        }
        match crate::wip::wip_commit(&dir, &branch, note, &source_repos) {
            Ok(Some(sha)) => commits.push((name, sha)),
            Ok(None) => {}
            Err(e) => return fail_draft(&audit, paths, &mut st, i, &e.message),
        }
    }
    audit.append(
        "wip_committed",
        json!({"pickup": p.id, "rule": p.rule, "task": p.key, "commits": commits.len(), "note": note}),
    )?;
    let published = deps.publisher.publish_draft(&st.pickups[i].clone());
    let out = match published {
        Ok(url) => {
            st.pickups[i].pr_url = Some(url.clone());
            st.pickups[i].publish_error = None;
            let pushed_names: Option<BTreeSet<String>> = deps.publisher.take_pushed().map(|full| {
                plan_clones(&claim.repos)
                    .map(|plans| {
                        plans
                            .into_iter()
                            .filter(|c| full.contains(&c.full_name))
                            .map(|c| c.name)
                            .collect()
                    })
                    .unwrap_or_default()
            });
            st.pickups[i].wip_heads = clone_dirs(&p)
                .into_iter()
                .filter(|(name, _)| {
                    name.is_empty() || pushed_names.as_ref().is_none_or(|n| n.contains(name))
                })
                .filter_map(|(name, dir)| {
                    crate::workdir::clone_tip(&dir, &branch).map(|sha| (name, sha))
                })
                .collect();
            audit.append(
                "published_draft",
                json!({"pickup": p.id, "rule": p.rule, "task": p.key, "pr_url": url}),
            )?;
            Ok(PausedDraft {
                pr_url: Some(url),
                held: false,
                commits,
            })
        }
        Err(e) if state::is_held(&e) => {
            let mut held = deps.publisher.take_held().unwrap_or_default();
            held.at = ts(deps.now);
            audit.append(
                "publish_held",
                json!({"pickup": p.id, "rule": p.rule, "task": p.key, "categories": held.categories, "findings": held.findings}),
            )?;
            st.pickups[i].held = Some(held);
            Ok(PausedDraft {
                pr_url: None,
                held: true,
                commits,
            })
        }
        Err(e) => {
            st.pickups[i].publish_error = Some(e.message.clone());
            audit.append(
                "publish_failed",
                json!({"pickup": p.id, "rule": p.rule, "task": p.key, "error": e.message, "draft": true}),
            )?;
            Err(e)
        }
    };
    state::save(paths, &mut st)?;
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct Requeued {
    pub pickup: String,
    pub continues: String,
    pub task_id: i64,
    pub key: String,
}

/// Queues the continuation of a run that paused to a draft: a new approved pickup of the same rule, task, bundle
/// and cloud approval whose clone starts at the commit the draft pushed. It does not depend on the scan, because
/// the task sits in review. The paused pickup is released and cannot be requeued twice.
pub fn requeue_paused(
    paths: &Paths,
    deps: &Deps,
    pickup_id: &str,
    now: DateTime<Utc>,
) -> Result<Requeued> {
    let _lock = paths.lock()?;
    let audit = Audit::new(paths);
    let loaded = rules::load(paths)?;
    if !loaded.file.enabled {
        return Err(Error::conflict("the queue is off"));
    }
    if rules::is_tampered(paths, &loaded)? {
        let _ = audit.append("config_tampered", json!({"config_sha256": loaded.sha256}));
        return Err(Error::new(
            Kind::Forbidden,
            "queue.toml or the audit log changed outside `tmgr queue`",
        ));
    }
    let mut st = state::load(paths)?;
    let i = st
        .pickups
        .iter()
        .position(|p| p.id == pickup_id)
        .ok_or_else(|| Error::not_found(format!("no pickup {pickup_id}")))?;
    let p = st.pickups[i].clone();
    if p.team.is_some() {
        return Err(Error::conflict("a team run cannot be continued"));
    }
    if let Some(next) = &p.continued_by {
        return Err(Error::conflict(format!("already continued as {next}")));
    }
    if !p.paused_draft || p.held.is_some() || p.pr_url.is_none() || p.wip_heads.is_empty() {
        return Err(Error::conflict(
            "only a run paused to a published draft with a saved commit can be continued",
        ));
    }
    if !deps.policy.selects(p.task.task_id) {
        return Err(Error::conflict(
            "the task is not selected by this autopilot run",
        ));
    }
    if st.pickups.iter().any(|q| {
        q.id != p.id
            && q.task.task_id == p.task.task_id
            && (q.occupies()
                || (!q.released && matches!(q.status, Status::PendingApproval | Status::Approved)))
    }) {
        return Err(Error::conflict("the task already has an open pickup"));
    }
    let rule = loaded
        .file
        .rules
        .iter()
        .find(|r| r.name == p.rule)
        .ok_or_else(|| Error::conflict("the rule was removed"))?;
    if !rule.auto {
        return Err(Error::conflict("resume needs an auto rule"));
    }
    let id = new_id(&st, &p.rule, p.task.task_id, now);
    let cwd = run_dir(rule, p.cloud.as_ref(), &id)
        .ok_or_else(|| Error::internal("no run directory for the continuation"))?
        .to_string_lossy()
        .into_owned();
    let mut bundle = p.bundle.clone();
    bundle.launch.cwd = cwd;
    let stamp = ts(now);
    let sha = bundle.sha256();
    st.pickups.push(Pickup {
        id: id.clone(),
        rule: p.rule.clone(),
        task: p.task,
        key: p.key.clone(),
        status: Status::Approved,
        bundle,
        bundle_sha256: sha,
        context_tainted: p.context_tainted,
        created_at: stamp.clone(),
        updated_at: stamp,
        approved_by: Some("resume-after-reset".into()),
        run_id: None,
        reason: None,
        released: false,
        persona_text: p.persona_text.clone(),
        profile_pin: p.profile_pin.clone(),
        run_exited: false,
        run_clean: false,
        attempt: 1,
        cloud: p.cloud.clone(),
        pr_url: None,
        publish_attempts: 0,
        publish_error: None,
        clones: Vec::new(),
        held: None,
        paused_draft: false,
        wip_heads: p.wip_heads.clone(),
        continues: Some(p.id.clone()),
        continued_by: None,
        team: None,
        finish_marker: false,
        exit_attempts: 0,
        exit_sent_at: None,
        exit_noted: false,
    });
    st.pickups[i].continued_by = Some(id.clone());
    st.pickups[i].released = true;
    audit.append(
        "requeued",
        json!({"pickup": id, "continues": p.id, "rule": p.rule, "task": p.key}),
    )?;
    state::save(paths, &mut st)?;
    Ok(Requeued {
        pickup: id,
        continues: p.id,
        task_id: p.task.task_id,
        key: p.key,
    })
}

fn fail_draft(
    audit: &Audit,
    paths: &Paths,
    st: &mut State,
    i: usize,
    message: &str,
) -> Result<PausedDraft> {
    st.pickups[i].publish_error = Some(message.to_string());
    audit.append(
        "publish_failed",
        json!({"pickup": st.pickups[i].id, "error": message, "draft": true, "stage": "wip"}),
    )?;
    state::save(paths, st)?;
    Err(Error::conflict(message))
}

pub fn approve(
    paths: &Paths,
    id: &str,
    shown_sha256: &str,
    pin: ProfilePin,
    now: DateTime<Utc>,
) -> Result<Pickup> {
    let _lock = paths.lock()?;
    let mut st = state::load(paths)?;
    let p = st
        .pickups
        .iter_mut()
        .find(|p| p.id == id && !p.released)
        .ok_or_else(|| {
            Error::not_found(format!("no open pickup {id}")).hint("tmgr queue status")
        })?;
    if p.status != Status::PendingApproval {
        return Err(Error::conflict(format!(
            "pickup {id} is {}, not waiting for approval",
            p.status.name()
        )));
    }
    if p.bundle_sha256 != shown_sha256 {
        return Err(
            Error::conflict("the task changed after it was shown to you; review it again")
                .hint(format!("tmgr queue approve {id}")),
        );
    }
    p.status = Status::Approved;
    p.approved_by = Some("local".into());
    p.profile_pin = Some(pin);
    p.updated_at = ts(now);
    let done = p.clone();
    Audit::new(paths).append(
        "approved",
        json!({"pickup": done.id, "rule": done.rule, "task": done.key, "bundle_sha256": done.bundle_sha256,
               "profile_sha256": done.profile_pin.as_ref().map(|p| p.profile_sha256.clone()),
               "exe_sha256": done.profile_pin.as_ref().map(|p| p.exe_sha256.clone())}),
    )?;
    state::save(paths, &mut st)?;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::{CloudTask, CloudWorkspace, Gated};
    use crate::rules::{QueueFile, VERSION};
    use crate::source::{Author, Scan};
    use crate::workdir::{init_repo, GitClone};
    use std::cell::{Cell, RefCell};
    use tmgr_ipc::api::CloudApproval;
    use tmgr_ipc::api::TaskRef;

    struct Source(RefCell<Vec<Candidate>>, Cell<bool>);

    impl TaskSource for Source {
        fn candidates(&self, _rule: &Rule) -> Result<Scan> {
            Ok(Scan {
                candidates: self.0.borrow().clone(),
                complete: self.1.get(),
                refusals: Vec::new(),
            })
        }
    }

    #[derive(Default)]
    struct Runs {
        created: RefCell<Vec<String>>,
        fail: Cell<bool>,
        exited: RefCell<Vec<String>>,
        failed: RefCell<Vec<String>>,
        lookup_mode: Cell<u8>,
        keys: RefCell<Vec<String>>,
        cwds: RefCell<Vec<String>>,
        requests: RefCell<Vec<StartRequest>>,
        lost: Cell<bool>,
        sent: RefCell<Vec<(String, String)>>,
        killed: RefCell<Vec<String>>,
        kill_failures: Cell<u32>,
        forced: RefCell<Vec<String>>,
        idle_runs: RefCell<Vec<String>>,
    }

    impl RunsClient for Runs {
        fn create(&self, req: &StartRequest) -> Result<String> {
            if self.fail.get() {
                return Err(Error::internal("runner said no"));
            }
            if self.lost.get() {
                return Err(Error::new(Kind::Offline, "lost the connection"));
            }
            self.keys.borrow_mut().push(req.start_key.clone());
            self.cwds.borrow_mut().push(req.cwd.clone());
            self.requests.borrow_mut().push(req.clone());
            if req.cloud.is_none() {
                assert_eq!(req.permission_mode, "ask");
                assert!(!req.unattended);
            }
            let id = format!("mock-{}", self.created.borrow().len() + 1);
            self.created
                .borrow_mut()
                .push(format!("{}:{}", req.task.task_id, req.bundle_sha256));
            Ok(id)
        }

        fn lookup(&self, key: &str) -> Lookup {
            match self.lookup_mode.get() {
                0 => Lookup::Unsupported,
                1 => Lookup::NotFound,
                _ => Lookup::Found(format!("found-{key}")),
            }
        }

        fn send(&self, run_id: &str, text: &str) -> Result<()> {
            self.sent
                .borrow_mut()
                .push((run_id.to_string(), text.to_string()));
            Ok(())
        }

        fn kill_run(&self, run_id: &str, force: bool, _reason: &str) -> Result<()> {
            if self.kill_failures.get() > 0 {
                self.kill_failures.set(self.kill_failures.get() - 1);
                return Err(Error::new(Kind::Offline, "the runner did not answer"));
            }
            self.killed.borrow_mut().push(run_id.to_string());
            if force {
                self.forced.borrow_mut().push(run_id.to_string());
            }
            Ok(())
        }

        fn idle(&self, run_id: &str) -> bool {
            self.idle_runs.borrow().iter().any(|r| r == run_id)
        }

        fn status(&self, run_id: &str) -> RunState {
            if self.failed.borrow().iter().any(|r| r == run_id) {
                RunState::Exited
            } else if self.exited.borrow().iter().any(|r| r == run_id) {
                RunState::Succeeded
            } else {
                RunState::Running
            }
        }
    }

    struct Profiles(Cell<bool>, Cell<u8>);

    impl ProfileResolver for Profiles {
        fn argv(&self, _p: &str, _m: Option<&str>) -> std::result::Result<Vec<String>, String> {
            Ok(if self.0.get() {
                vec!["claude".into(), "--dangerously-skip-permissions".into()]
            } else {
                vec!["claude".into()]
            })
        }

        fn pin(&self, p: &str, m: Option<&str>) -> std::result::Result<ProfilePin, String> {
            Ok(ProfilePin {
                argv: self.argv(p, m)?,
                profile_sha256: "p".repeat(64),
                exe_path: "/bin/claude".into(),
                exe_sha256: format!("{:064}", self.1.get()),
            })
        }
    }

    fn cand(id: i64, body: &str) -> Candidate {
        Candidate {
            task: TaskRef {
                workspace_id: -7,
                task_id: id,
            },
            key: format!("TM-{id}"),
            title: format!("Task {id}"),
            body: body.into(),
            author: Author::Human,
            comments: vec![],
            pages: vec![],
            context_tainted: false,
            persona_text: "persona rules".into(),
            cloud: None,
        }
    }

    struct Fx {
        _tmp: tempfile::TempDir,
        paths: Paths,
        repo: String,
        source: Source,
        runs: Runs,
        profiles: Profiles,
        cloud: CloudFake,
        publisher: PublisherFake,
        fresh: FreshFake,
    }

    impl Fx {
        fn new(edit: impl Fn(&mut Rule)) -> Fx {
            let tmp = tempfile::tempdir().unwrap();
            let repo = std::fs::canonicalize(tmp.path()).unwrap().join("repo");
            std::fs::create_dir(&repo).unwrap();
            init_repo(&repo);
            let repo = std::fs::canonicalize(repo)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let paths = Paths::at(&tmp.path().join("cfg"));
            let mut rule = Rule {
                name: "r1".into(),
                workspace: "local:personal".into(),
                project: None,
                status_type: "backlog".into(),
                persona: "builder".into(),
                profile: "claude-code".into(),
                model: None,
                repos: vec![repo.clone()],
                max_concurrent: 1,
                hours: None,
                trusted_authors: vec!["human".into()],
                auto: false,
                mode: None,
            };
            edit(&mut rule);
            let fx = Fx {
                _tmp: tmp,
                paths,
                repo,
                source: Source(RefCell::new(vec![]), Cell::new(true)),
                runs: Runs::default(),
                profiles: Profiles(Cell::new(false), Cell::new(0)),
                cloud: CloudFake::default(),
                publisher: PublisherFake::default(),
                fresh: FreshFake::default(),
            };
            fx.cloud.repos.replace(vec![fx.repo.clone()]);
            fx.write(QueueFile {
                version: VERSION,
                enabled: true,
                rules: vec![rule],
            });
            fx
        }

        fn write(&self, file: QueueFile) {
            let sha = rules::save(&self.paths, &file).unwrap();
            Audit::new(&self.paths)
                .append("enable", json!({"config_sha256": sha}))
                .unwrap();
        }

        fn pass(&self) -> Result<PassReport> {
            self.pass_at(12 * 60)
        }

        fn pass_with(&self, policy: StartPolicy) -> Result<PassReport> {
            run_once(
                &self.paths,
                &Deps {
                    source: &self.source,
                    cloud: &self.cloud,
                    publisher: &self.publisher,
                    runs: &self.runs,
                    profiles: &self.profiles,
                    workdirs: &GitClone,
                    fresh: &self.fresh,
                    now: Utc::now(),
                    local_minutes: 12 * 60,
                    policy,
                },
            )
        }

        fn pass_dirs(&self, workdirs: &dyn WorkDirs, policy: StartPolicy) -> Result<PassReport> {
            run_once(
                &self.paths,
                &Deps {
                    source: &self.source,
                    cloud: &self.cloud,
                    publisher: &self.publisher,
                    runs: &self.runs,
                    profiles: &self.profiles,
                    workdirs,
                    fresh: &self.fresh,
                    now: Utc::now(),
                    local_minutes: 12 * 60,
                    policy,
                },
            )
        }

        fn requeue(&self, id: &str, policy: StartPolicy) -> Result<Requeued> {
            requeue_paused(
                &self.paths,
                &Deps {
                    source: &self.source,
                    cloud: &self.cloud,
                    publisher: &self.publisher,
                    runs: &self.runs,
                    profiles: &self.profiles,
                    workdirs: &GitClone,
                    fresh: &self.fresh,
                    now: Utc::now(),
                    local_minutes: 12 * 60,
                    policy,
                },
                id,
                Utc::now(),
            )
        }

        fn draft(&self, id: &str) -> Result<PausedDraft> {
            pause_to_draft(
                &self.paths,
                &Deps {
                    source: &self.source,
                    cloud: &self.cloud,
                    publisher: &self.publisher,
                    runs: &self.runs,
                    profiles: &self.profiles,
                    workdirs: &GitClone,
                    fresh: &self.fresh,
                    now: Utc::now(),
                    local_minutes: 12 * 60,
                    policy: StartPolicy::default(),
                },
                id,
                "usage limit reached at 80%",
            )
        }

        fn pass_at(&self, minutes: u32) -> Result<PassReport> {
            run_once(
                &self.paths,
                &Deps {
                    source: &self.source,
                    cloud: &self.cloud,
                    publisher: &self.publisher,
                    runs: &self.runs,
                    profiles: &self.profiles,
                    workdirs: &GitClone,
                    fresh: &self.fresh,
                    now: Utc::now(),
                    local_minutes: minutes,
                    policy: StartPolicy::default(),
                },
            )
        }

        fn pass_now(&self, now: DateTime<Utc>) -> Result<PassReport> {
            run_once(
                &self.paths,
                &Deps {
                    source: &self.source,
                    cloud: &self.cloud,
                    publisher: &self.publisher,
                    runs: &self.runs,
                    profiles: &self.profiles,
                    workdirs: &GitClone,
                    fresh: &self.fresh,
                    now,
                    local_minutes: 12 * 60,
                    policy: StartPolicy::default(),
                },
            )
        }

        fn pickups(&self) -> Vec<Pickup> {
            state::load(&self.paths).unwrap().pickups
        }

        fn audit_events(&self, name: &str) -> usize {
            Audit::new(&self.paths)
                .events(1000)
                .unwrap()
                .iter()
                .filter(|e| e["event"] == name)
                .count()
        }

        fn approve_all(&self) {
            for p in self
                .pickups()
                .iter()
                .filter(|p| p.status == Status::PendingApproval)
            {
                approve(
                    &self.paths,
                    &p.id,
                    &p.bundle_sha256,
                    self.profiles.pin("claude-code", None).unwrap(),
                    Utc::now(),
                )
                .unwrap();
            }
        }
    }

    #[derive(Clone)]
    struct FakeTask {
        id: i64,
        title: String,
        body: String,
        refused: Option<String>,
    }

    #[derive(Default)]
    struct CloudFake {
        allow: Cell<u8>,
        repos: RefCell<Vec<String>>,
        claim_repos: RefCell<Vec<crate::clones::ClaimRepo>>,
        signed: RefCell<(Option<BundlePersona>, Vec<tmgr_ipc::api::BundlePage>)>,
        tasks: RefCell<Vec<FakeTask>>,
        hidden: RefCell<Vec<FakeTask>>,
        gate_calls: Cell<u32>,
        signed_at: Cell<i64>,
        gate_error: Cell<bool>,
    }

    impl CloudFake {
        fn hide_tasks(&self) {
            let moved = self.tasks.replace(vec![]);
            self.hidden.borrow_mut().extend(moved);
        }
    }

    impl CloudApi for CloudFake {
        fn allow(
            &self,
            code: &str,
            _now: DateTime<Utc>,
        ) -> std::result::Result<CloudWorkspace, String> {
            match self.allow.get() {
                0 => Ok(CloudWorkspace {
                    id: 56,
                    code: code.into(),
                    repos: self.repos.borrow().clone(),
                }),
                1 => Err(format!("workspace {code} is not allowed to run agents on this machine; run `tmgr runner allow {code}`")),
                _ => Err(format!("the permission for workspace {code} expired; run `tmgr runner allow {code}`")),
            }
        }

        fn list(&self, _rule: &Rule, _ws: &CloudWorkspace) -> Result<(Vec<i64>, bool)> {
            Ok((self.tasks.borrow().iter().map(|t| t.id).collect(), true))
        }

        fn gate(&self, _rule: &Rule, ws: &CloudWorkspace, id: i64) -> Result<Gated> {
            self.gate_calls.set(self.gate_calls.get() + 1);
            if self.signed_at.get() == 0 {
                self.signed_at.set(Utc::now().timestamp());
            }
            if self.gate_error.get() {
                return Err(Error::internal("the server is unreachable"));
            }
            let t = self
                .tasks
                .borrow()
                .iter()
                .chain(self.hidden.borrow().iter())
                .find(|t| t.id == id)
                .cloned()
                .expect("listed");
            let key = format!("TM-{id}");
            if let Some(reason) = t.refused {
                return Ok(Gated::Refused { key, reason });
            }
            let sha = tmgr_core::approval::content_sha256(&t.title, &t.body);
            Ok(Gated::Ready(Box::new(CloudTask {
                key,
                title: t.title,
                body: t.body,
                claim: CloudApproval {
                    repos_sha256: None,
                    persona_sha256: None,
                    context_sha256: None,
                    host: "api.example.com".into(),
                    user_id: 1,
                    workspace_id: ws.id,
                    task_id: id,
                    category_id: 127,
                    content_sha256: sha,
                    key_id: "k1".into(),
                    signed_at: self.signed_at.get(),
                    signature: "sig".into(),
                    kind: "confirm".into(),
                },
                repos: self.claim_repos.borrow().clone(),
                full_name: Some("acme/widgets".into()),
                persona: self.signed.borrow().0.clone(),
                context: self.signed.borrow().1.clone(),
            })))
        }
    }

    #[derive(Default)]
    struct PublisherFake {
        calls: RefCell<Vec<String>>,
        fail: Cell<bool>,
        hold: Cell<bool>,
        drafts: RefCell<Vec<String>>,
        pushed: RefCell<Option<Vec<String>>>,
    }

    impl Publisher for PublisherFake {
        fn take_pushed(&self) -> Option<Vec<String>> {
            self.pushed.borrow_mut().take()
        }

        fn publish_draft(&self, pickup: &Pickup) -> Result<String> {
            self.drafts.borrow_mut().push(pickup.id.clone());
            self.publish(pickup)
        }

        fn publish(&self, pickup: &Pickup) -> Result<String> {
            self.calls.borrow_mut().push(pickup.id.clone());
            if self.fail.get() {
                return Err(Error::internal("push refused"));
            }
            if self.hold.get() {
                return Err(state::held_error("the leak gate found 2 finding(s)"));
            }
            Ok(format!(
                "https://github.com/o/r/pull/{}",
                pickup.task.task_id
            ))
        }

        fn take_held(&self) -> Option<state::Held> {
            self.held_by_gate()
        }
    }

    impl PublisherFake {
        fn held_by_gate(&self) -> Option<state::Held> {
            self.hold.get().then(|| state::Held {
                shas: [("o/r".to_string(), "abc".to_string())].into(),
                categories: vec!["overlap".into()],
                findings: 2,
                ..Default::default()
            })
        }
    }

    fn signed(id: i64, body: &str) -> FakeTask {
        FakeTask {
            id,
            title: format!("Task {id}"),
            body: body.into(),
            refused: None,
        }
    }

    fn cloud_fx() -> Fx {
        Fx::new(|r| {
            r.workspace = "tmgrdev".into();
            r.project = Some("TM".into());
            r.auto = true;
            r.mode = Some("bypass".into());
        })
    }

    #[test]
    fn a_cloud_rule_is_refused_when_the_workspace_is_not_allowed_or_expired() {
        for (state, word) in [(1u8, "not allowed"), (2, "expired")] {
            let fx = cloud_fx();
            fx.cloud.allow.set(state);
            fx.cloud.tasks.replace(vec![signed(1, "do it")]);
            fx.pass().unwrap();
            assert!(fx.pickups().is_empty());
            assert!(fx.runs.created.borrow().is_empty());
            let events = Audit::new(&fx.paths).events(1000).unwrap();
            let skipped = events
                .iter()
                .find(|e| e["event"] == "skipped")
                .expect("skipped");
            assert_eq!(skipped["reason"], "rule_refused");
            let detail = skipped["detail"].as_str().unwrap();
            assert!(detail.contains(word) && detail.contains("tmgr runner allow tmgrdev"));
        }
    }

    #[test]
    fn a_cloud_rule_must_be_auto() {
        let fx = cloud_fx();
        let mut file = rules::load(&fx.paths).unwrap().file;
        file.rules[0].auto = false;
        fx.write(file);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert!(fx.pickups().is_empty());
        assert_eq!(fx.audit_events("skipped"), 1);
    }

    #[test]
    fn a_cloud_rule_needs_a_bound_repo() {
        let fx = cloud_fx();
        fx.cloud.repos.replace(vec!["/elsewhere".into()]);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert!(fx.pickups().is_empty());
        let events = Audit::new(&fx.paths).events(1000).unwrap();
        let detail = events
            .iter()
            .find(|e| e["event"] == "skipped")
            .and_then(|e| e["detail"].as_str().map(str::to_string))
            .unwrap();
        assert!(detail.contains("tmgr run <task>"));
    }

    #[test]
    fn unsigned_revoked_or_edited_tasks_are_skipped_and_never_started() {
        let fx = cloud_fx();
        let mut t = signed(1, "do it");
        t.refused = Some("the task has no approval for agent runs".into());
        let mut u = signed(2, "do it");
        u.refused = Some("the approval of this task was revoked".into());
        let mut v = signed(3, "do it");
        v.refused = Some("the task changed since it was approved".into());
        fx.cloud.tasks.replace(vec![t, u, v]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert!(fx.pickups().is_empty());
        assert!(fx.runs.created.borrow().is_empty());
        assert_eq!(fx.audit_events("skipped"), 3);
        assert_eq!(fx.audit_events("started"), 0);
    }

    #[test]
    fn a_task_edited_after_it_was_queued_is_not_started() {
        let fx = Fx::new(|r| {
            r.workspace = "tmgrdev".into();
            r.project = Some("TM".into());
            r.auto = true;
            r.hours = Some("09-19".into());
        });
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass_at(3 * 60).unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Approved);
        let mut edited = signed(1, "do it");
        edited.refused = Some("the task changed since it was approved".into());
        fx.cloud.tasks.replace(vec![edited]);
        fx.pass_at(12 * 60).unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Expired);
        assert!(fx.runs.created.borrow().is_empty());
    }

    #[test]
    fn a_re_signed_text_change_voids_the_approval() {
        let fx = Fx::new(|r| {
            r.workspace = "tmgrdev".into();
            r.project = Some("TM".into());
            r.auto = true;
            r.hours = Some("09-19".into());
        });
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass_at(3 * 60).unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Approved);
        let first = fx.pickups()[0].bundle_sha256.clone();
        fx.cloud.tasks.replace(vec![signed(1, "do something else")]);
        fx.pass_at(3 * 60).unwrap();
        assert_eq!(fx.audit_events("approval_voided"), 1);
        assert_eq!(fx.pickups()[0].status, Status::Approved);
        assert_ne!(fx.pickups()[0].bundle_sha256, first);
        fx.pass_at(12 * 60).unwrap();
        let created = fx.runs.created.borrow();
        assert_eq!(created.len(), 1);
        assert!(created[0].ends_with(&fx.pickups()[0].bundle_sha256));
    }

    #[test]
    fn a_signed_task_is_auto_approved_and_started_unattended_with_its_claim() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let reqs = fx.runs.requests.borrow();
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].unattended);
        assert_eq!(reqs[0].permission_mode, "bypass");
        let claim = reqs[0].cloud.clone().expect("claim");
        assert_eq!(claim.task_id, 1);
        assert_eq!(claim.workspace_id, 56);
        assert_eq!(reqs[0].clone_of, fx.repo);
        assert!(reqs[0].bundle.comments.is_empty() && reqs[0].bundle.pages.is_empty());
        assert!(reqs[0]
            .cwd
            .starts_with(&format!("{}-worktrees/queue/", fx.repo)));
        let branch = crate::publish::branch_slug("TM-1", "Task 1");
        let out = std::process::Command::new("git")
            .args(["-C", &reqs[0].cwd, "rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), branch);
        assert_eq!(fx.pickups()[0].approved_by.as_deref(), Some("rule-auto"));
    }

    #[derive(Default)]
    struct FreshFake {
        looks: Cell<u32>,
        taken_from: Cell<u32>,
        persona_missing_from: Cell<u32>,
        holders: RefCell<Vec<crate::taken::Holder>>,
        status_changed: Cell<bool>,
        comments: RefCell<Vec<String>>,
        fail: Cell<bool>,
        resume_looks: Cell<u32>,
        review_gone: Cell<bool>,
    }

    impl FreshTask for FreshFake {
        fn look_resumable(&self, rule: &Rule, task: TaskRef) -> Result<crate::taken::Fresh> {
            self.resume_looks.set(self.resume_looks.get() + 1);
            let mut f = self.look(rule, task)?;
            f.status_ok = !self.review_gone.get();
            Ok(f)
        }

        fn look(&self, _rule: &Rule, _task: TaskRef) -> Result<crate::taken::Fresh> {
            self.looks.set(self.looks.get() + 1);
            if self.fail.get() {
                return Err(Error::internal("task read failed"));
            }
            let taken = self.taken_from.get() > 0 && self.looks.get() >= self.taken_from.get();
            Ok(crate::taken::Fresh {
                holders: if taken {
                    self.holders.borrow().clone()
                } else {
                    Vec::new()
                },
                status_ok: !(taken && self.status_changed.get()),
                has_persona: !(self.persona_missing_from.get() > 0
                    && self.looks.get() >= self.persona_missing_from.get()),
            })
        }

        fn comment(&self, _rule: &Rule, _task: TaskRef, text: &str) -> Result<()> {
            self.comments.borrow_mut().push(text.to_string());
            Ok(())
        }
    }

    fn holder(name: &str, kind: &'static str) -> crate::taken::Holder {
        crate::taken::Holder {
            name: name.into(),
            kind,
        }
    }

    #[test]
    fn each_kind_of_taken_task_is_skipped_and_commented_once() {
        for h in [
            holder("Anna", "assignee"),
            holder("Reviewer", "persona"),
            holder("codex", "agent run"),
        ] {
            let fx = cloud_fx();
            fx.fresh.taken_from.set(1);
            fx.fresh.holders.replace(vec![h.clone()]);
            fx.cloud.tasks.replace(vec![signed(1, "do it")]);
            fx.pass().unwrap();
            fx.pass().unwrap();
            fx.pass().unwrap();
            assert!(fx.runs.requests.borrow().is_empty());
            assert!(fx.pickups().is_empty());
            assert_eq!(
                *fx.fresh.comments.borrow(),
                vec![format!(
                    "Auto-run skipped: this task was taken by {} ({}).",
                    h.name, h.kind
                )]
            );
            assert_eq!(fx.audit_events("skipped"), 1);
        }
    }

    #[test]
    fn a_task_without_the_rule_persona_never_starts_and_is_not_commented() {
        let fx = cloud_fx();
        fx.fresh.persona_missing_from.set(1);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert!(fx.runs.requests.borrow().is_empty());
        assert!(fx.pickups().is_empty());
        assert!(fx.fresh.comments.borrow().is_empty());
        assert_eq!(fx.audit_events("skipped"), 1);
    }

    fn optional(rule: &str, only: &[i64]) -> StartPolicy {
        StartPolicy {
            persona_optional_rule: Some(rule.into()),
            only: Some(only.iter().copied().collect()),
            ..StartPolicy::default()
        }
    }

    #[test]
    fn a_selected_task_without_the_persona_starts_for_the_optional_rule() {
        let fx = cloud_fx();
        fx.fresh.persona_missing_from.set(1);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass_with(optional("r1", &[1])).unwrap();
        assert_eq!(fx.runs.requests.borrow().len(), 1);
    }

    #[test]
    fn another_rule_or_an_unselected_task_still_needs_the_persona() {
        for policy in [optional("other", &[1]), optional("r1", &[2])] {
            let fx = cloud_fx();
            fx.fresh.persona_missing_from.set(1);
            fx.cloud.tasks.replace(vec![signed(1, "do it")]);
            fx.pass_with(policy).unwrap();
            assert!(fx.runs.requests.borrow().is_empty());
            assert!(fx.pickups().is_empty());
        }
    }

    #[test]
    fn the_default_policy_still_skips_a_task_without_the_persona() {
        let fx = cloud_fx();
        fx.fresh.persona_missing_from.set(1);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass_with(StartPolicy::default()).unwrap();
        assert!(fx.runs.requests.borrow().is_empty());
        assert_eq!(fx.audit_events("skipped"), 1);
    }

    #[test]
    fn a_persona_removed_after_approval_does_not_expire_a_selected_task() {
        let fx = Fx::new(|r| {
            r.auto = true;
            r.hours = Some("22-06".into());
        });
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        fx.fresh.persona_missing_from.set(fx.fresh.looks.get() + 1);
        fx.pass_with(optional("r1", &[1])).unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Approved);
        assert_eq!(fx.audit_events("skipped_taken"), 0);
    }

    #[test]
    fn persona_optional_only_matches_the_named_rule_and_selected_ids() {
        let p = optional("r1", &[1, 2]);
        assert!(p.persona_optional("r1", 1));
        assert!(!p.persona_optional("r1", 3));
        assert!(!p.persona_optional("r2", 1));
        let open = StartPolicy {
            persona_optional_rule: Some("r1".into()),
            ..StartPolicy::default()
        };
        assert!(!open.persona_optional("r1", 1));
        assert!(!StartPolicy::default().persona_optional("r1", 1));
    }

    #[test]
    fn a_task_with_the_rule_persona_starts() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert_eq!(fx.runs.requests.borrow().len(), 1);
    }

    #[test]
    fn a_persona_removed_between_listing_and_start_stops_the_start() {
        let fx = cloud_fx();
        fx.fresh.persona_missing_from.set(2);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert!(fx.runs.requests.borrow().is_empty());
        assert!(fx.fresh.comments.borrow().is_empty());
        let p = fx.pickups();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].status, Status::Expired);
        assert!(p[0].released);
        assert_eq!(fx.audit_events("skipped_taken"), 1);
        fx.pass().unwrap();
        assert!(fx.runs.requests.borrow().is_empty());
    }

    #[test]
    fn an_approved_pickup_whose_task_lost_the_persona_expires_even_outside_the_hours() {
        let fx = Fx::new(|r| {
            r.auto = true;
            r.hours = Some("22-06".into());
        });
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Approved);
        fx.fresh.persona_missing_from.set(fx.fresh.looks.get() + 1);
        fx.pass().unwrap();
        let p = fx.pickups();
        assert_eq!(p[0].status, Status::Expired);
        assert!(p[0].released);
        assert!(fx.runs.created.borrow().is_empty());
        assert_eq!(fx.audit_events("skipped_taken"), 1);
    }

    #[test]
    fn a_status_change_alone_skips_without_a_comment() {
        let fx = cloud_fx();
        fx.fresh.taken_from.set(1);
        fx.fresh.status_changed.set(true);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert!(fx.runs.requests.borrow().is_empty());
        assert!(fx.fresh.comments.borrow().is_empty());
        assert_eq!(fx.audit_events("skipped"), 1);
    }

    #[test]
    fn a_task_taken_between_listing_and_start_is_skipped_and_frees_the_slot() {
        let fx = cloud_fx();
        fx.fresh.taken_from.set(2);
        fx.fresh.holders.replace(vec![holder("Anna", "assignee")]);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert!(fx.runs.requests.borrow().is_empty());
        let p = fx.pickups();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].status, Status::Expired);
        assert!(p[0].reason.as_deref().unwrap().starts_with("skipped_taken"));
        assert!(p[0].released);
        assert_eq!(fx.fresh.comments.borrow().len(), 1);
        assert_eq!(fx.audit_events("skipped_taken"), 1);
        fx.pass().unwrap();
        assert_eq!(fx.fresh.comments.borrow().len(), 1);
        assert_eq!(fx.pickups().len(), 1);
        assert!(fx.runs.requests.borrow().is_empty());
    }

    #[test]
    fn a_task_that_becomes_free_is_picked_up_and_a_new_taking_is_commented_again() {
        let fx = cloud_fx();
        fx.fresh.taken_from.set(1);
        fx.fresh.holders.replace(vec![holder("Anna", "assignee")]);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert_eq!(fx.fresh.comments.borrow().len(), 1);
        fx.fresh.taken_from.set(0);
        fx.fresh.looks.set(0);
        fx.fresh.holders.replace(vec![holder("Bob", "assignee")]);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert_eq!(fx.runs.requests.borrow().len(), 1);
        fx.runs.requests.borrow_mut().clear();
        fx.cloud.tasks.replace(vec![signed(2, "other")]);
        fx.pass().unwrap();
        fx.fresh.taken_from.set(1);
        fx.fresh.looks.set(0);
        fx.cloud
            .tasks
            .replace(vec![signed(2, "other"), signed(3, "x")]);
        fx.pass().unwrap();
        assert_eq!(fx.fresh.comments.borrow().len(), 2);
    }

    #[test]
    fn a_failed_task_read_or_source_error_does_not_repeat_the_comment() {
        let fx = cloud_fx();
        fx.fresh.taken_from.set(1);
        fx.fresh.holders.replace(vec![holder("Anna", "assignee")]);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.fresh.fail.set(true);
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.audit_events("skipped"), 2);
        assert!(fx.runs.requests.borrow().is_empty());
        fx.fresh.fail.set(false);
        fx.pass().unwrap();
        assert_eq!(fx.fresh.comments.borrow().len(), 1);
    }

    #[test]
    fn a_free_task_starts() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert_eq!(fx.runs.requests.borrow().len(), 1);
        assert!(fx.fresh.comments.borrow().is_empty());
        assert!(fx.fresh.looks.get() >= 2);
    }

    #[test]
    fn the_cloud_bundle_carries_the_mode_the_daemon_will_compare() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let reqs = fx.runs.requests.borrow();
        assert_eq!(
            reqs[0].bundle.launch.permission_mode.as_deref(),
            Some(reqs[0].permission_mode)
        );
    }

    #[test]
    fn a_pickup_that_failed_on_the_persona_is_retried_once_and_its_folder_is_removed() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let old = fx.pickups().remove(0);
        let mut st = state::load(&fx.paths).unwrap();
        st.pickups[0].status = Status::Failed;
        st.pickups[0].run_id = None;
        st.pickups[0].reason =
            Some("agent_work: a cloud task run carries only the title and description".into());
        st.pickups[0].bundle.persona = Some(tmgr_ipc::api::BundlePersona {
            name: "Agent".into(),
            instructions_sha256: "0".repeat(64),
            id: None,
            instructions: None,
        });
        st.pickups[0].bundle_sha256 = st.pickups[0].bundle.sha256();
        state::save(&fx.paths, &mut st).unwrap();
        assert!(std::path::Path::new(&old.bundle.launch.cwd).exists());
        fx.pass().unwrap();
        let p = fx.pickups();
        assert_eq!(p.len(), 2);
        assert!(p[0].released && p[0].status == Status::Failed);
        assert!(!std::path::Path::new(&old.bundle.launch.cwd).exists());
        assert_eq!(fx.runs.requests.borrow().len(), 2);
        assert_eq!(fx.audit_events("retried"), 1);
    }

    #[test]
    fn a_failed_start_with_another_reason_is_not_retried_even_when_the_bundle_differs() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let mut st = state::load(&fx.paths).unwrap();
        st.pickups[0].status = Status::Failed;
        st.pickups[0].run_id = None;
        st.pickups[0].reason = Some("released by the user".into());
        st.pickups[0].bundle_sha256 = "0".repeat(64);
        state::save(&fx.paths, &mut st).unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.pickups().len(), 1);
        assert_eq!(fx.runs.requests.borrow().len(), 1);
    }

    #[test]
    fn a_refused_start_leaves_no_run_folder() {
        let fx = cloud_fx();
        fx.runs.fail.set(true);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let p = &fx.pickups()[0];
        assert_eq!(p.status, Status::Failed);
        assert!(!std::path::Path::new(&p.bundle.launch.cwd).exists());
    }

    fn runner_view_of(start: &StartRequest) -> tmgr_ipc::api::RunCreateReq {
        use serde_json::Value;
        use tmgr_ipc::api::{CloudApproval as Claim, RunCreateReq};
        let f: Value = serde_json::from_str(include_str!(
            "../../tmgr-core/tests/fixtures/agent-approval-fixtures.json"
        ))
        .unwrap();
        let case = &f["cases"][2];
        let task = TaskRef {
            workspace_id: 56,
            task_id: 9002,
        };
        let mut bundle = start.bundle.clone();
        bundle.task = task;
        bundle.title = case["title"].as_str().unwrap().into();
        bundle.body = case["description"].as_str().unwrap().into();
        RunCreateReq {
            manager: false,
            team: None,
            finish_marker: false,
            parent_session: None,
            spawn_card: None,
            prompt: None,
            clones: Vec::new(),
            profile: start.profile.clone(),
            task: Some(task),
            cwd: start.cwd.clone(),
            name: None,
            model: None,
            cols: 80,
            rows: 24,
            bundle_sha256: Some(bundle.sha256()),
            bundle: Some(bundle),
            cwd_pin: None,
            origin: None,
            permission_mode: Some(start.permission_mode.into()),
            start_key: None,
            clone_of: Some("/repo".into()),
            trust_cwd: None,
            trust_via_repo: None,
            agent_work: true,
            cloud: Some(Claim {
                repos_sha256: None,
                persona_sha256: None,
                context_sha256: None,
                host: "api.tmgr.dev".into(),
                user_id: 1,
                workspace_id: 56,
                task_id: 9002,
                category_id: 127,
                content_sha256: case["content_sha256"].as_str().unwrap().into(),
                key_id: f["key"]["key_id"].as_str().unwrap().into(),
                signed_at: 1760000002,
                signature: case["signature"].as_str().unwrap().into(),
                kind: "author".into(),
            }),
            unattended: true,
            exe_pin: None,
            argv_sha256: None,
            no_sandbox: None,
            external_resume: None,
            permission_cards: false,
            checkpoints: false,
        }
    }

    fn runner_allow() -> tmgr_approval::AllowFile {
        use serde_json::Value;
        let f: Value = serde_json::from_str(include_str!(
            "../../tmgr-core/tests/fixtures/agent-approval-fixtures.json"
        ))
        .unwrap();
        let mut a = tmgr_approval::AllowFile::default();
        a.upsert(tmgr_approval::Entry {
            server: "api.tmgr.dev".into(),
            user_id: 1,
            workspace_id: 56,
            workspace_code: "tmgrdev".into(),
            allowed_at: "2025-10-01T00:00:00Z".into(),
            expires_at: Some("2025-11-01T00:00:00Z".into()),
            keys: vec![tmgr_approval::PinnedKey {
                key_id: f["key"]["key_id"].as_str().unwrap().into(),
                public_key: f["key"]["public_key"].as_str().unwrap().into(),
                device_name: "laptop".into(),
            }],
            require_signed_rules: false,
            require_signed_persona: false,
            repos: [(
                "127".to_string(),
                tmgr_approval::RepoBinding::Path("/repo".into()),
            )]
            .into(),
        });
        a
    }

    #[test]
    fn a_cloud_pickup_passes_the_runners_cloud_verification() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let reqs = fx.runs.requests.borrow();
        assert_eq!(reqs.len(), 1);
        let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2025, 10, 10, 0, 0, 0).unwrap();
        let task = TaskRef {
            workspace_id: 56,
            task_id: 9002,
        };
        let verdict = tmgr_runner::cloud::check_with(
            &runner_view_of(&reqs[0]),
            task,
            Ok(runner_allow()),
            now,
            None,
        );
        assert_eq!(verdict, Ok(()));
    }

    fn owner_persona(text: &str) -> BundlePersona {
        BundlePersona {
            name: "Agent".into(),
            instructions_sha256: sha256_hex(text.as_bytes()),
            id: Some("993c30a6-3528-42bf-9a70-507841cebc08".into()),
            instructions: Some(text.into()),
        }
    }

    fn rules_page(body: &str) -> tmgr_ipc::api::BundlePage {
        tmgr_ipc::api::BundlePage {
            id: 125,
            revision: 14,
            title: "Rules".into(),
            body: body.into(),
        }
    }

    #[test]
    fn a_cloud_bundle_has_no_persona_unless_the_approval_signed_one() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let reqs = fx.runs.requests.borrow();
        assert!(reqs[0].bundle.persona.is_none() && reqs[0].bundle.context.is_empty());
        assert!(reqs[0].bundle.validate().is_ok());
    }

    #[test]
    fn a_signed_persona_and_rules_ride_in_the_cloud_bundle() {
        let fx = cloud_fx();
        fx.cloud.signed.replace((
            Some(owner_persona("Open a PR.")),
            vec![rules_page("# Rules")],
        ));
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let reqs = fx.runs.requests.borrow();
        let b = &reqs[0].bundle;
        let p = b.persona.as_ref().expect("persona");
        assert_eq!(p.instructions.as_deref(), Some("Open a PR."));
        assert_eq!(
            p.id.as_deref(),
            Some("993c30a6-3528-42bf-9a70-507841cebc08")
        );
        assert_eq!(b.context, vec![rules_page("# Rules")]);
        assert!(b.validate().is_ok());
        assert_eq!(reqs[0].bundle_sha256, b.sha256());
        let kept = fx.pickups();
        assert_eq!(kept[0].bundle.context.len(), 1);
        let again: State = serde_json::from_str(
            &serde_json::to_string(&State {
                pickups: kept.clone(),
                ..State::default()
            })
            .unwrap(),
        )
        .unwrap();
        assert_eq!(again.pickups[0].cloud.as_ref().unwrap().context.len(), 1);
    }

    #[test]
    fn a_changed_signed_text_voids_the_approval_and_changes_the_bundle() {
        let fx = Fx::new(|r| {
            r.workspace = "tmgrdev".into();
            r.project = Some("TM".into());
            r.auto = true;
            r.hours = Some("09-19".into());
        });
        fx.cloud
            .signed
            .replace((Some(owner_persona("Open a PR.")), Vec::new()));
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass_at(3 * 60).unwrap();
        let first = fx.pickups()[0].bundle_sha256.clone();
        fx.cloud
            .signed
            .replace((Some(owner_persona("Merge it.")), Vec::new()));
        fx.pass_at(3 * 60).unwrap();
        assert_eq!(fx.audit_events("approval_voided"), 1);
        assert_ne!(fx.pickups()[0].bundle_sha256, first);
    }

    #[test]
    fn a_local_candidate_keeps_the_rule_persona_hash_only() {
        let fx = Fx::new(|r| r.persona = "reviewer".into());
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        let pickups = fx.pickups();
        let p = pickups[0].bundle.persona.as_ref().expect("persona");
        assert_eq!(p.name, "reviewer");
        assert!(p.id.is_none() && p.instructions.is_none());
        assert!(pickups[0].bundle.context.is_empty());
    }

    fn multi_fx() -> (Fx, String) {
        let tmp = tempfile::tempdir().unwrap();
        let second = std::fs::canonicalize(tmp.path())
            .unwrap()
            .join("front")
            .to_string_lossy()
            .into_owned();
        std::fs::create_dir(&second).unwrap();
        init_repo(std::path::Path::new(&second));
        let second_for_rule = second.clone();
        let fx = Fx::new(move |r| {
            r.workspace = "tmgrdev".into();
            r.project = Some("TM".into());
            r.auto = true;
            r.mode = Some("bypass".into());
            r.repos.push(second_for_rule.clone());
        });
        std::mem::forget(tmp);
        fx.cloud
            .repos
            .replace(vec![fx.repo.clone(), second.clone()]);
        fx.cloud.claim_repos.replace(vec![
            crate::clones::ClaimRepo {
                full_name: "tmgr-dev/frontend".into(),
                path: second.clone(),
            },
            crate::clones::ClaimRepo {
                full_name: "tmgr-dev/backend".into(),
                path: fx.repo.clone(),
            },
        ]);
        (fx, second)
    }

    #[test]
    fn a_multi_pickup_prepares_every_clone_and_sends_them_with_their_identity() {
        use std::os::unix::fs::MetadataExt;
        let (fx, second) = multi_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let reqs = fx.runs.requests.borrow();
        assert_eq!(reqs.len(), 1);
        let cwd = reqs[0].cwd.clone();
        assert!(cwd.starts_with(&format!("{}-worktrees/queue/", fx.repo)));
        assert_eq!(
            reqs[0].clones,
            [
                CloneSpec {
                    name: "backend".into(),
                    clone_of: fx.repo.clone()
                },
                CloneSpec {
                    name: "frontend".into(),
                    clone_of: second.clone()
                }
            ]
        );
        assert!(!std::path::Path::new(&cwd).join(".git").exists());
        let branch = crate::publish::branch_slug("TM-1", "Task 1");
        for name in ["backend", "frontend"] {
            let out = std::process::Command::new("git")
                .args([
                    "-C",
                    &format!("{cwd}/{name}"),
                    "rev-parse",
                    "--abbrev-ref",
                    "HEAD",
                ])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), branch);
        }
        let p = &fx.pickups()[0];
        assert_eq!(p.clones.len(), 2);
        for c in &p.clones {
            let m = std::fs::metadata(format!("{cwd}/{}", c.name)).unwrap();
            assert_eq!((c.dev, c.ino), (m.dev(), m.ino()));
        }
        assert_eq!(p.cloud.as_ref().unwrap().repos.len(), 2);
    }

    #[test]
    fn a_failed_second_clone_leaves_no_run_folder_and_no_run() {
        let (fx, second) = multi_fx();
        std::fs::remove_dir_all(std::path::Path::new(&second).join(".git")).unwrap();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        assert!(fx.runs.requests.borrow().is_empty());
        let p = &fx.pickups()[0];
        assert_eq!(p.status, Status::Failed);
        assert!(!std::path::Path::new(&p.bundle.launch.cwd).exists());
        assert!(p.clones.is_empty());
    }

    #[test]
    fn single_repo_pickups_keep_their_state_shape() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let text = std::fs::read_to_string(fx.paths.state()).unwrap();
        assert!(
            !text.contains("\"clones\"") && !text.contains("\"repos\""),
            "{text}"
        );
        let reqs = fx.runs.requests.borrow();
        assert!(reqs[0].clones.is_empty());
        assert_eq!(reqs[0].clone_of, fx.repo);
    }

    #[test]
    fn publish_runs_once_after_exit_and_records_the_pr() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert!(fx.publisher.calls.borrow().is_empty());
        fx.runs.exited.borrow_mut().push("mock-1".into());
        fx.pass().unwrap();
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.publisher.calls.borrow().len(), 1);
        let p = &fx.pickups()[0];
        assert_eq!(p.pr_url.as_deref(), Some("https://github.com/o/r/pull/1"));
        assert_eq!(fx.audit_events("published"), 1);
    }

    #[test]
    fn a_held_publish_is_kept_not_retried_and_frees_its_slot() {
        let fx = cloud_fx();
        fx.publisher.hold.set(true);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        fx.runs.exited.borrow_mut().push("mock-1".into());
        fx.pass().unwrap();
        fx.pass().unwrap();
        for _ in 0..4 {
            fx.pass().unwrap();
        }
        assert_eq!(fx.publisher.calls.borrow().len(), 1);
        let p = &fx.pickups()[0];
        assert!(p.pr_url.is_none() && p.publish_error.is_none() && !p.released);
        assert_eq!(p.publish_attempts, state::MAX_PUBLISH_ATTEMPTS);
        let held = p.held.as_ref().expect("held");
        assert_eq!(held.categories, ["overlap"]);
        assert_eq!(held.shas["o/r"], "abc");
        assert!(!p.awaits_publish() && !p.occupies());
        assert_eq!(fx.audit_events("publish_held"), 1);
        assert_eq!(fx.audit_events("publish_failed"), 0);
        fx.publisher.hold.set(false);
        fx.cloud
            .tasks
            .replace(vec![signed(1, "do it"), signed(2, "next")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 2);
        assert_eq!(fx.publisher.calls.borrow().len(), 1);
    }

    fn busy_fx() -> Fx {
        Fx::new(|r| {
            r.workspace = "tmgrdev".into();
            r.project = Some("TM".into());
            r.auto = true;
            r.mode = Some("bypass".into());
            r.max_concurrent = 3;
        })
    }

    #[test]
    fn the_default_policy_changes_nothing_and_a_closed_gate_starts_nothing() {
        let fx = busy_fx();
        fx.cloud.tasks.replace(vec![signed(1, "a"), signed(2, "b")]);
        fx.pass_with(StartPolicy {
            starts_allowed: false,
            ..StartPolicy::default()
        })
        .unwrap();
        assert!(fx.runs.created.borrow().is_empty());
        assert!(fx.pickups().iter().all(|p| p.status == Status::Approved));
        let report = fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 2);
        assert_eq!(report.started.len(), 2);
        assert!(report.failed.is_empty() && report.published.is_empty());
    }

    #[test]
    fn new_starts_and_live_runs_are_capped_by_the_policy() {
        let fx = busy_fx();
        fx.cloud
            .tasks
            .replace(vec![signed(1, "a"), signed(2, "b"), signed(3, "c")]);
        let report = fx
            .pass_with(StartPolicy {
                max_new_starts: Some(1),
                ..StartPolicy::default()
            })
            .unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 1);
        assert_eq!(report.started.len(), 1);
        fx.pass_with(StartPolicy {
            max_live: Some(1),
            ..StartPolicy::default()
        })
        .unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 1);
        fx.pass_with(StartPolicy {
            max_live: Some(2),
            ..StartPolicy::default()
        })
        .unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 2);
    }

    fn plan(f: impl FnOnce(&mut TaskPlan)) -> StartPolicy {
        let mut p = TaskPlan::default();
        f(&mut p);
        StartPolicy {
            plan: Some(Arc::new(p)),
            ..StartPolicy::default()
        }
    }

    fn started_tasks(fx: &Fx) -> Vec<i64> {
        fx.runs
            .requests
            .borrow()
            .iter()
            .map(|r| r.task.task_id)
            .collect()
    }

    #[test]
    fn the_plan_order_beats_the_id_order_and_state_order_is_untouched() {
        let fx = busy_fx();
        fx.cloud
            .tasks
            .replace(vec![signed(1, "a"), signed(2, "b"), signed(3, "c")]);
        fx.pass_with(StartPolicy {
            starts_allowed: false,
            ..StartPolicy::default()
        })
        .unwrap();
        let before: Vec<i64> = fx.pickups().iter().map(|p| p.task.task_id).collect();
        let policy = plan(|p| p.order = vec![3, 1]);
        fx.pass_with(policy).unwrap();
        assert_eq!(started_tasks(&fx), [3, 1, 2]);
        let after: Vec<i64> = fx.pickups().iter().map(|p| p.task.task_id).collect();
        assert_eq!(before, after);
    }

    #[test]
    fn a_group_runs_one_task_at_a_time_and_released_members_free_it() {
        let fx = busy_fx();
        fx.cloud
            .tasks
            .replace(vec![signed(1, "a"), signed(2, "b"), signed(3, "c")]);
        let policy = plan(|p| {
            p.groups = [(1, "g".into()), (2, "g".into())].into();
        });
        fx.pass_with(policy.clone()).unwrap();
        assert_eq!(started_tasks(&fx), [1, 3]);
        fx.pass_with(policy.clone()).unwrap();
        assert_eq!(started_tasks(&fx), [1, 3]);
        fx.runs.exited.borrow_mut().push("mock-1".into());
        fx.runs.failed.borrow_mut().push("mock-1".into());
        fx.pass_with(policy.clone()).unwrap();
        fx.pass_with(policy).unwrap();
        assert_eq!(started_tasks(&fx), [1, 3, 2]);
    }

    #[test]
    fn a_planned_pickup_never_exceeds_max_live() {
        let fx = busy_fx();
        fx.cloud
            .tasks
            .replace(vec![signed(1, "a"), signed(2, "b"), signed(3, "c")]);
        let mut policy = plan(|p| p.order = vec![3, 2, 1]);
        policy.max_live = Some(2);
        fx.pass_with(policy.clone()).unwrap();
        fx.pass_with(policy).unwrap();
        assert_eq!(started_tasks(&fx), [3, 2]);
    }

    #[test]
    fn the_plan_profile_and_team_reach_the_start_and_both_passes_agree() {
        let fx = busy_fx();
        fx.cloud.tasks.replace(vec![signed(1, "a")]);
        let policy = plan(|p| {
            p.profile = Some("other".into());
            p.teams = [(
                1,
                BundleTeam {
                    size: 3,
                    mode: tmgr_ipc::api::TeamMode::Heavy,
                },
            )]
            .into();
        });
        let mut closed = policy.clone();
        closed.starts_allowed = false;
        fx.pass_with(closed).unwrap();
        assert!(fx.runs.requests.borrow().is_empty());
        fx.pass_with(policy).unwrap();
        assert_eq!(fx.audit_events("start_refused"), 0);
        let reqs = fx.runs.requests.borrow();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].profile, "other");
        assert_eq!(reqs[0].bundle.launch.profile, "other");
        assert_eq!(reqs[0].bundle.team.map(|t| t.size), Some(3));
        assert_eq!(reqs[0].bundle.sha256(), reqs[0].bundle_sha256);
    }

    #[test]
    fn an_only_list_keeps_other_tasks_out_of_pickups_and_skips() {
        let fx = busy_fx();
        let mut refused = signed(3, "c");
        refused.refused = Some("the task has no approval for agent runs".into());
        fx.cloud
            .tasks
            .replace(vec![signed(1, "a"), signed(2, "b"), refused]);
        let policy = StartPolicy {
            only: Some([2].into()),
            ..StartPolicy::default()
        };
        let report = fx.pass_with(policy.clone()).unwrap();
        let ids: Vec<i64> = fx.pickups().iter().map(|p| p.task.task_id).collect();
        assert_eq!(ids, [2]);
        assert_eq!(report.started.len(), 1);
        assert_eq!(fx.audit_events("skipped"), 0);
        fx.pass_with(policy).unwrap();
        assert_eq!(fx.pickups().len(), 1);
        assert!(fx.pickups().iter().all(|p| !p.released));
    }

    fn started_and_exited(fx: &Fx) -> Pickup {
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.runs.exited.borrow_mut().push("mock-1".into());
        fx.runs.failed.borrow_mut().push("mock-1".into());
        fx.pass().unwrap();
        fx.pickups().remove(0)
    }

    #[test]
    fn a_paused_draft_commits_the_clone_publishes_a_draft_and_is_never_retried() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        let live = fx.pickups().remove(0);
        assert!(fx.draft(&live.id).is_err(), "the run is still going");
        fx.runs.exited.borrow_mut().push("mock-1".into());
        fx.runs.failed.borrow_mut().push("mock-1".into());
        fx.pass().unwrap();
        let p = fx.pickups().remove(0);
        assert!(p.run_exited && !p.run_clean && p.pr_url.is_none());
        std::fs::write(
            std::path::Path::new(&p.bundle.launch.cwd).join("README.md"),
            "edited\n",
        )
        .unwrap();
        let out = fx.draft(&p.id).unwrap();
        assert_eq!(out.pr_url.as_deref(), Some("https://github.com/o/r/pull/1"));
        assert_eq!(out.commits.len(), 1);
        assert_eq!(fx.publisher.drafts.borrow().len(), 1);
        assert!(fx.publisher.calls.borrow().len() == 1);
        let p = fx.pickups().remove(0);
        assert!(p.paused_draft && !p.awaits_publish());
        assert_eq!(fx.audit_events("wip_committed"), 1);
        assert_eq!(fx.audit_events("published_draft"), 1);
        for _ in 0..3 {
            fx.pass().unwrap();
        }
        assert_eq!(fx.publisher.calls.borrow().len(), 1);
        assert!(fx.draft(&p.id).is_err());
    }

    #[test]
    fn a_paused_draft_with_a_failing_publisher_is_not_retried_by_the_publish_phase() {
        let fx = cloud_fx();
        let p = started_and_exited(&fx);
        fx.publisher.fail.set(true);
        assert!(fx.draft(&p.id).is_err());
        let p = fx.pickups().remove(0);
        assert!(p.paused_draft && p.pr_url.is_none() && p.publish_error.is_some());
        fx.publisher.fail.set(false);
        for _ in 0..3 {
            fx.pass().unwrap();
        }
        assert!(fx.publisher.calls.borrow().len() == 1);
        assert!(fx.pickups()[0].pr_url.is_none());
    }

    #[test]
    fn a_held_draft_is_recorded_as_held() {
        let fx = cloud_fx();
        let p = started_and_exited(&fx);
        fx.publisher.hold.set(true);
        let out = fx.draft(&p.id).unwrap();
        assert!(out.held && out.pr_url.is_none());
        let p = fx.pickups().remove(0);
        assert!(p.held.is_some() && p.paused_draft);
        assert_eq!(fx.audit_events("publish_held"), 1);
    }

    #[test]
    fn a_pickup_that_was_published_or_is_not_cloud_cannot_be_paused_again() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.runs.exited.borrow_mut().push("mock-1".into());
        fx.pass().unwrap();
        fx.pass().unwrap();
        let p = fx.pickups().remove(0);
        assert!(p.pr_url.is_some());
        assert!(fx.draft(&p.id).is_err());
        assert!(fx.publisher.drafts.borrow().is_empty());
    }

    #[test]
    fn a_run_that_did_not_end_cleanly_is_never_published() {
        let fx = cloud_fx();
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        fx.runs.failed.borrow_mut().push("mock-1".into());
        for _ in 0..4 {
            fx.pass().unwrap();
        }
        assert!(fx.publisher.calls.borrow().is_empty());
        let p = &fx.pickups()[0];
        assert!(p.run_exited && !p.run_clean && p.pr_url.is_none());
    }

    #[test]
    fn a_failed_publish_is_recorded_and_retried_a_bounded_number_of_times() {
        let fx = cloud_fx();
        fx.publisher.fail.set(true);
        fx.cloud.tasks.replace(vec![signed(1, "do it")]);
        fx.pass().unwrap();
        fx.runs.exited.borrow_mut().push("mock-1".into());
        for _ in 0..6 {
            fx.pass().unwrap();
        }
        assert_eq!(fx.publisher.calls.borrow().len(), 3);
        let p = &fx.pickups()[0];
        assert!(p.pr_url.is_none());
        assert_eq!(p.publish_error.as_deref(), Some("push refused"));
        assert_eq!(fx.audit_events("publish_failed"), 3);
    }

    #[test]
    fn local_pickups_are_never_published() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.pass().unwrap();
        fx.runs.exited.borrow_mut().push("mock-1".into());
        fx.pass().unwrap();
        assert!(fx.publisher.calls.borrow().is_empty());
        assert_eq!(fx.runs.requests.borrow()[0].cloud, None);
    }

    #[test]
    fn the_runner_is_needed_only_for_approved_or_live_pickups_or_auto_rules() {
        let fx = Fx::new(|_| {});
        assert!(!needs_runner(&fx.paths).unwrap());
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        assert!(!needs_runner(&fx.paths).unwrap());
        fx.approve_all();
        assert!(needs_runner(&fx.paths).unwrap());
        fx.pass().unwrap();
        assert!(needs_runner(&fx.paths).unwrap());
        let mut st = state::load(&fx.paths).unwrap();
        st.pickups[0].run_exited = true;
        st.pickups[0].run_clean = true;
        state::save(&fx.paths, &mut st).unwrap();
        assert!(!needs_runner(&fx.paths).unwrap());

        let auto = Fx::new(|r| r.auto = true);
        assert!(needs_runner(&auto.paths).unwrap());
        let mut st = state::load(&auto.paths).unwrap();
        st.paused = true;
        state::save(&auto.paths, &mut st).unwrap();
        assert!(!needs_runner(&auto.paths).unwrap());
    }

    #[test]
    fn a_start_names_the_task_and_clones_from_the_rule_repo() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.pass().unwrap();
        let created = fx.runs.requests.borrow();
        assert_eq!(created[0].name, "TM-1 rule:r1");
        assert_eq!(created[0].clone_of, fx.repo);
        assert_eq!(created[0].trigger, "rule:r1");
        let pin = fx.pickups()[0].profile_pin.clone().unwrap();
        assert_eq!(created[0].exe_path, pin.exe_path);
        assert_eq!(created[0].exe_sha256, pin.exe_sha256);
        let mut launched = pin.argv.clone();
        launched[0] = pin.exe_path.clone();
        assert_eq!(
            created[0].argv_sha256,
            tmgr_ipc::api::argv_sha256(&launched)
        );
    }

    #[test]
    fn an_unconfirmed_start_keeps_its_slot_until_the_key_is_looked_up() {
        let fx = Fx::new(|_| {});
        fx.source
            .0
            .replace(vec![cand(1, "do it"), cand(2, "and this")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.runs.lost.set(true);
        fx.pass().unwrap();
        let p = fx.pickups();
        assert_eq!(
            p.iter()
                .filter(|p| p.status == Status::UnknownStart)
                .count(),
            1
        );
        assert_eq!(p.iter().filter(|p| p.status == Status::Approved).count(), 1);
        assert_eq!(fx.audit_events("start_unconfirmed"), 1);
        fx.runs.lost.set(false);
        fx.pass().unwrap();
        assert!(fx.runs.created.borrow().is_empty());
        fx.runs.lookup_mode.set(2);
        fx.pass().unwrap();
        let p = fx.pickups();
        assert_eq!(p.iter().filter(|p| p.status == Status::Started).count(), 1);
        assert!(fx.runs.created.borrow().is_empty());
    }

    struct ChangesProfile<'a>(&'a Profiles);

    impl WorkDirs for ChangesProfile<'_> {
        fn prepare(&self, repo: &str, pickup_id: &str, cwd: &str) -> Result<()> {
            self.0 .1.set(self.0 .1.get() + 1);
            GitClone.prepare(repo, pickup_id, cwd)
        }
    }

    #[test]
    fn a_profile_changed_while_the_clone_is_made_stops_the_start() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        fx.approve_all();
        run_once(
            &fx.paths,
            &Deps {
                source: &fx.source,
                cloud: &fx.cloud,
                publisher: &fx.publisher,
                runs: &fx.runs,
                profiles: &fx.profiles,
                workdirs: &ChangesProfile(&fx.profiles),
                fresh: &fx.fresh,
                now: Utc::now(),
                local_minutes: 12 * 60,
                policy: StartPolicy::default(),
            },
        )
        .unwrap();
        assert!(fx.runs.created.borrow().is_empty());
        assert_eq!(fx.pickups()[0].status, Status::Failed);
        assert_eq!(fx.audit_events("start_refused"), 1);
    }

    #[test]
    fn a_manual_rule_waits_for_approval_and_never_starts_on_its_own() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        let p = fx.pickups();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].status, Status::PendingApproval);
        assert!(fx.runs.created.borrow().is_empty());
    }

    #[test]
    fn approval_starts_exactly_once_across_passes() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.pass().unwrap();
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 1);
        let p = &fx.pickups()[0];
        assert_eq!(p.status, Status::Started);
        assert_eq!(p.run_id.as_deref(), Some("mock-1"));
        assert_eq!(fx.audit_events("started"), 1);
    }

    #[test]
    fn a_content_change_voids_the_approval_and_nothing_starts() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        let first = fx.pickups()[0].bundle_sha256.clone();
        fx.approve_all();
        assert_eq!(fx.pickups()[0].status, Status::Approved);
        fx.source.0.replace(vec![cand(1, "do something else")]);
        fx.pass().unwrap();
        let p = &fx.pickups()[0];
        assert_eq!(p.status, Status::PendingApproval);
        assert_ne!(p.bundle_sha256, first);
        assert!(p.approved_by.is_none());
        assert!(fx.runs.created.borrow().is_empty());
        assert_eq!(fx.audit_events("approval_voided"), 1);
    }

    #[test]
    fn approving_a_stale_hash_is_refused() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "do it")]);
        fx.pass().unwrap();
        let p = fx.pickups().remove(0);
        let pin = fx.profiles.pin("claude-code", None).unwrap();
        let e = approve(&fx.paths, &p.id, &"0".repeat(64), pin, Utc::now()).unwrap_err();
        assert_eq!(e.exit_code(), 6);
        assert_eq!(fx.pickups()[0].status, Status::PendingApproval);
    }

    #[test]
    fn an_auto_rule_starts_human_tasks_but_tainted_context_needs_approval() {
        let fx = Fx::new(|r| r.auto = true);
        let mut tainted = cand(2, "with agent comment");
        tainted.context_tainted = true;
        fx.source.0.replace(vec![cand(1, "clean"), tainted]);
        fx.runs.fail.set(false);
        fx.pass().unwrap();
        let p = fx.pickups();
        assert_eq!(p[0].status, Status::Started);
        assert_eq!(p[0].approved_by.as_deref(), Some("rule-auto"));
        assert_eq!(p[1].status, Status::PendingApproval);
    }

    #[test]
    fn untrusted_authors_are_skipped_and_audited_once() {
        let fx = Fx::new(|_| {});
        let mut agent = cand(1, "x");
        agent.author = Author::Agent;
        let mut unknown = cand(2, "y");
        unknown.author = Author::Unrecorded;
        fx.source.0.replace(vec![agent, unknown, cand(3, "z")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.pickups().len(), 1);
        assert_eq!(fx.audit_events("skipped"), 2);
    }

    #[test]
    fn a_rule_may_trust_unrecorded_authors_explicitly() {
        let fx = Fx::new(|r| r.trusted_authors = vec!["human".into(), "unrecorded".into()]);
        let mut unknown = cand(2, "y");
        unknown.author = Author::Unrecorded;
        fx.source.0.replace(vec![unknown]);
        fx.pass().unwrap();
        assert_eq!(fx.pickups().len(), 1);
    }

    #[test]
    fn a_slot_is_held_until_the_run_exits_even_when_the_task_leaves() {
        let fx = Fx::new(|r| r.auto = true);
        fx.source.0.replace(vec![cand(1, "a"), cand(2, "b")]);
        fx.pass().unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 1);
        fx.source.0.replace(vec![cand(2, "b")]);
        fx.pass().unwrap();
        assert_eq!(
            fx.runs.created.borrow().len(),
            1,
            "a leaving task must not free a live run"
        );
        fx.runs.exited.borrow_mut().push("mock-1".into());
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 2);
        assert_eq!(fx.audit_events("run_exited"), 1);
    }

    #[test]
    fn a_task_that_returns_while_its_run_is_live_is_not_started_twice() {
        let fx = Fx::new(|r| {
            r.auto = true;
            r.max_concurrent = 2;
        });
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        fx.source.0.replace(vec![]);
        fx.pass().unwrap();
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 1);
        assert_eq!(fx.pickups().len(), 1);
    }

    #[test]
    fn an_incomplete_scan_releases_nothing() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        fx.source.0.replace(vec![]);
        fx.source.1.set(false);
        fx.pass().unwrap();
        assert_eq!(fx.pickups()[0].status, Status::PendingApproval);
        assert!(!fx.pickups()[0].released);
        assert_eq!(fx.audit_events("skipped"), 1);
        fx.source.1.set(true);
        fx.pass().unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Expired);
    }

    #[test]
    fn a_changed_profile_after_approval_sends_the_pickup_back_to_approval() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.profiles.1.set(1);
        fx.pass().unwrap();
        assert!(fx.runs.created.borrow().is_empty());
        let p = &fx.pickups()[0];
        assert_eq!(p.status, Status::PendingApproval);
        assert!(p.profile_pin.is_none());
    }

    #[test]
    fn runs_start_in_a_separate_clone_beside_the_repo() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.pass().unwrap();
        let cwd = fx.runs.cwds.borrow()[0].clone();
        assert_ne!(cwd, fx.repo);
        assert!(cwd.starts_with(&format!("{}-worktrees/queue/q_", fx.repo)));
        assert!(std::path::Path::new(&cwd).join("README.md").is_file());
        assert_eq!(fx.pickups()[0].bundle.launch.cwd, cwd);
    }

    #[test]
    fn an_oversized_bundle_is_skipped() {
        let fx = Fx::new(|_| {});
        fx.source
            .0
            .replace(vec![cand(1, &"x".repeat(MAX_BUNDLE + 1))]);
        fx.pass().unwrap();
        assert!(fx.pickups().is_empty());
        assert_eq!(fx.audit_events("skipped"), 1);
    }

    #[test]
    fn a_broken_audit_chain_stops_the_pass() {
        let fx = Fx::new(|_| {});
        let text = std::fs::read_to_string(fx.paths.audit()).unwrap();
        std::fs::write(fx.paths.audit(), text.replace("enable", "enabl3")).unwrap();
        assert_eq!(fx.pass().err().unwrap().exit_code(), 5);
    }

    #[test]
    fn the_global_cap_applies_across_rules() {
        let fx = Fx::new(|r| {
            r.auto = true;
            r.max_concurrent = 3;
        });
        fx.source.0.replace((1..=5).map(|i| cand(i, "t")).collect());
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), GLOBAL_MAX);
    }

    #[test]
    fn the_hours_window_gates_starts_not_proposals() {
        let fx = Fx::new(|r| {
            r.auto = true;
            r.hours = Some("22-06".into());
        });
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass_at(12 * 60).unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Approved);
        assert!(fx.runs.created.borrow().is_empty());
        fx.pass_at(23 * 60).unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Started);
    }

    #[test]
    fn pause_stops_everything_and_resume_continues() {
        let fx = Fx::new(|r| r.auto = true);
        fx.source.0.replace(vec![cand(1, "a")]);
        let mut st = state::load(&fx.paths).unwrap();
        st.paused = true;
        state::save(&fx.paths, &mut st).unwrap();
        let r = fx.pass().unwrap();
        assert!(r.paused);
        assert!(fx.pickups().is_empty());
        let mut st = state::load(&fx.paths).unwrap();
        st.paused = false;
        state::save(&fx.paths, &mut st).unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 1);
    }

    #[test]
    fn a_disabled_queue_does_nothing() {
        let fx = Fx::new(|r| r.auto = true);
        fx.write(QueueFile {
            version: VERSION,
            enabled: false,
            rules: vec![],
        });
        fx.source.0.replace(vec![cand(1, "a")]);
        assert!(!fx.pass().unwrap().enabled);
        assert!(fx.pickups().is_empty());
    }

    #[test]
    fn a_hand_edited_rules_file_stops_the_pass_and_is_audited() {
        let fx = Fx::new(|_| {});
        let text = std::fs::read_to_string(fx.paths.rules()).unwrap();
        std::fs::write(
            fx.paths.rules(),
            text.replace("auto = false", "auto = true"),
        )
        .unwrap();
        std::fs::set_permissions(
            fx.paths.rules(),
            std::os::unix::fs::PermissionsExt::from_mode(0o600),
        )
        .unwrap();
        fx.source.0.replace(vec![cand(1, "a")]);
        let e = fx.pass().err().unwrap();
        assert_eq!(e.exit_code(), 5);
        assert_eq!(fx.audit_events("config_tampered"), 1);
        assert!(fx.pickups().is_empty());
    }

    fn interrupted(fx: &Fx) {
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        fx.approve_all();
        let mut st = state::load(&fx.paths).unwrap();
        st.pickups[0].status = Status::Starting;
        state::save(&fx.paths, &mut st).unwrap();
    }

    #[test]
    fn an_interrupted_start_keeps_its_slot_and_is_never_retried() {
        let fx = Fx::new(|_| {});
        interrupted(&fx);
        fx.source.0.replace(vec![cand(1, "a"), cand(2, "b")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.pass().unwrap();
        assert_eq!(fx.pickups()[0].status, Status::UnknownStart);
        assert!(
            fx.runs.created.borrow().is_empty(),
            "the slot is still taken"
        );
        assert_eq!(fx.audit_events("start_interrupted"), 1);
        let mut st = state::load(&fx.paths).unwrap();
        st.pickups[0].updated_at = "2020-01-01T00:00:00Z".into();
        state::save(&fx.paths, &mut st).unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Failed);
        assert_eq!(fx.runs.created.borrow().len(), 1);
    }

    #[test]
    fn a_start_found_by_its_key_is_reconciled_to_started() {
        let fx = Fx::new(|_| {});
        interrupted(&fx);
        fx.runs.lookup_mode.set(2);
        fx.pass().unwrap();
        let p = &fx.pickups()[0];
        assert_eq!(p.status, Status::Started);
        assert!(p.run_id.as_deref().unwrap().starts_with("found-q_"));
        assert!(p.run_id.as_deref().unwrap().ends_with("-1"));
    }

    #[test]
    fn a_start_that_was_never_created_is_failed_and_frees_the_slot() {
        let fx = Fx::new(|_| {});
        interrupted(&fx);
        fx.runs.lookup_mode.set(1);
        fx.pass().unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Failed);
    }

    #[test]
    fn release_frees_an_unknown_start_and_is_audited() {
        let fx = Fx::new(|_| {});
        interrupted(&fx);
        fx.pass().unwrap();
        let id = fx.pickups()[0].id.clone();
        release(&fx.paths, &id, Utc::now()).unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Failed);
        assert_eq!(fx.audit_events("start_released"), 1);
        assert!(release(&fx.paths, &id, Utc::now()).is_err());
    }

    #[test]
    fn every_start_carries_a_stable_key() {
        let fx = Fx::new(|r| r.auto = true);
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        let id = fx.pickups()[0].id.clone();
        assert_eq!(fx.runs.keys.borrow()[0], format!("{id}-1"));
    }

    #[test]
    fn a_failed_start_is_not_retried_until_the_task_leaves_and_returns() {
        let fx = Fx::new(|r| r.auto = true);
        fx.runs.fail.set(true);
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        fx.runs.fail.set(false);
        fx.pass().unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Failed);
        assert!(fx.runs.created.borrow().is_empty());
        fx.source.0.replace(vec![]);
        fx.pass().unwrap();
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow().len(), 1);
        assert_eq!(fx.pickups().len(), 2);
    }

    #[test]
    fn a_profile_that_turns_into_bypass_is_refused_at_pickup() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.profiles.0.set(true);
        fx.pass().unwrap();
        assert!(fx.runs.created.borrow().is_empty());
        assert_eq!(fx.audit_events("skipped"), 1);
        assert_eq!(fx.pickups()[0].status, Status::Expired);
    }

    #[test]
    fn the_start_request_carries_the_approved_bundle_hash() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        let sha = fx.pickups()[0].bundle_sha256.clone();
        fx.approve_all();
        fx.pass().unwrap();
        assert_eq!(fx.runs.created.borrow()[0], format!("1:{sha}"));
        assert!(fx.pickups()[0]
            .bundle
            .launch
            .cwd
            .starts_with(&format!("{}-worktrees/queue/", fx.repo)));
    }

    #[test]
    fn stale_approvals_expire() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        let mut st = state::load(&fx.paths).unwrap();
        st.pickups[0].updated_at = "2020-01-01T00:00:00Z".into();
        state::save(&fx.paths, &mut st).unwrap();
        fx.pass().unwrap();
        assert_eq!(fx.pickups()[0].status, Status::Expired);
    }

    #[test]
    fn the_audit_chain_stays_valid_through_a_whole_flow() {
        let fx = Fx::new(|_| {});
        fx.source.0.replace(vec![cand(1, "a")]);
        fx.pass().unwrap();
        fx.approve_all();
        fx.pass().unwrap();
        assert!(Audit::new(&fx.paths).verify().unwrap().is_ok());
    }

    type ContinueCall = (String, String, String, usize, BTreeMap<String, String>);

    #[derive(Default)]
    struct Continuing {
        calls: RefCell<Vec<ContinueCall>>,
        names: RefCell<Vec<BTreeMap<String, String>>>,
        refuse: Cell<bool>,
    }

    impl WorkDirs for Continuing {
        fn prepare(&self, repo: &str, pickup_id: &str, cwd: &str) -> Result<()> {
            GitClone.prepare(repo, pickup_id, cwd)
        }

        #[allow(clippy::too_many_arguments)]
        fn prepare_continue(
            &self,
            primary: &str,
            pickup_id: &str,
            cwd: &str,
            clones: &[(String, String)],
            branch: &str,
            heads: &BTreeMap<String, String>,
            full_names: &BTreeMap<String, String>,
        ) -> Result<()> {
            self.names.borrow_mut().push(full_names.clone());
            self.calls.borrow_mut().push((
                pickup_id.to_string(),
                cwd.to_string(),
                branch.to_string(),
                clones.len(),
                heads.clone(),
            ));
            if self.refuse.get() {
                return Err(Error::conflict(
                    "the task branch on the remote is not at the commit saved when the run paused",
                ));
            }
            if clones.is_empty() {
                GitClone.prepare_branch(primary, pickup_id, cwd, branch)
            } else {
                GitClone.prepare_multi(primary, pickup_id, cwd, clones, branch)
            }
        }
    }

    fn paused_draft_of(fx: &Fx) -> Pickup {
        let p = started_and_exited(fx);
        fx.draft(&p.id).unwrap();
        fx.pickups().remove(0)
    }

    #[test]
    fn a_published_draft_records_the_pushed_head_of_every_clone() {
        let fx = cloud_fx();
        let p = paused_draft_of(&fx);
        let tip = crate::workdir::clone_tip(
            std::path::Path::new(&p.bundle.launch.cwd),
            &p.cloud.as_ref().unwrap().branch,
        )
        .unwrap();
        assert_eq!(p.wip_heads, BTreeMap::from([(String::new(), tip)]));
        assert_eq!(
            state::paused_resumable(&state::load(&fx.paths).unwrap()),
            [p.id]
        );
    }

    #[test]
    fn a_failed_or_held_draft_records_no_head_and_is_not_resumable() {
        let fx = cloud_fx();
        let p = started_and_exited(&fx);
        fx.publisher.hold.set(true);
        fx.draft(&p.id).unwrap();
        let p = fx.pickups().remove(0);
        assert!(p.held.is_some() && p.wip_heads.is_empty());
        assert!(state::paused_resumable(&state::load(&fx.paths).unwrap()).is_empty());
        assert!(fx.requeue(&p.id, StartPolicy::default()).is_err());
    }

    #[test]
    fn a_requeued_pause_becomes_an_approved_continuation_and_the_old_pickup_is_released() {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        let out = fx.requeue(&old.id, StartPolicy::default()).unwrap();
        assert_eq!((out.continues.as_str(), out.task_id), (old.id.as_str(), 1));
        let all = fx.pickups();
        let (was, now) = (&all[0], &all[1]);
        assert!(was.released && was.continued_by.as_deref() == Some(&out.pickup));
        assert_eq!(now.id, out.pickup);
        assert_eq!(now.continues.as_deref(), Some(old.id.as_str()));
        assert_eq!(now.status, Status::Approved);
        assert_eq!(now.rule, old.rule);
        assert_eq!(now.task, old.task);
        assert_eq!(now.cloud, old.cloud);
        assert_eq!(now.profile_pin, old.profile_pin);
        assert_eq!(now.wip_heads, old.wip_heads);
        assert!(now.pr_url.is_none() && !now.paused_draft && now.held.is_none());
        assert_ne!(now.bundle.launch.cwd, old.bundle.launch.cwd);
        assert_eq!(now.bundle_sha256, now.bundle.sha256());
        assert_eq!(fx.audit_events("requeued"), 1);
        assert!(state::paused_resumable(&state::load(&fx.paths).unwrap()).is_empty());
    }

    #[test]
    fn a_pause_is_requeued_once_and_only_when_it_has_a_published_draft_and_no_hold() {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        fx.requeue(&old.id, StartPolicy::default()).unwrap();
        let again = fx.requeue(&old.id, StartPolicy::default()).unwrap_err();
        assert!(
            again.message.contains("already continued"),
            "{}",
            again.message
        );
        assert_eq!(fx.pickups().len(), 2);

        let no_pr = cloud_fx();
        let p = paused_draft_of(&no_pr);
        let mut st = state::load(&no_pr.paths).unwrap();
        st.pickups[0].pr_url = None;
        state::save(&no_pr.paths, &mut st).unwrap();
        assert!(no_pr.requeue(&p.id, StartPolicy::default()).is_err());

        let held = cloud_fx();
        let p = paused_draft_of(&held);
        let mut st = state::load(&held.paths).unwrap();
        st.pickups[0].held = Some(state::Held::default());
        state::save(&held.paths, &mut st).unwrap();
        assert!(held.requeue(&p.id, StartPolicy::default()).is_err());

        let plain = cloud_fx();
        let p = started_and_exited(&plain);
        assert!(plain.requeue(&p.id, StartPolicy::default()).is_err());
        assert!(plain.requeue("q_nope", StartPolicy::default()).is_err());
        for f in [&no_pr, &held, &plain] {
            assert_eq!(f.pickups().len(), 1);
        }
    }

    #[test]
    fn a_continuation_must_be_selectable_by_the_start_policy() {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        let other = StartPolicy {
            only: Some(BTreeSet::from([7])),
            ..StartPolicy::default()
        };
        assert!(fx.requeue(&old.id, other).is_err());
        let mine = StartPolicy {
            only: Some(BTreeSet::from([1])),
            ..StartPolicy::default()
        };
        fx.requeue(&old.id, mine.clone()).unwrap();
        let dirs = Continuing::default();
        fx.cloud.hide_tasks();
        fx.pass_dirs(&dirs, mine).unwrap();
        assert_eq!(fx.runs.requests.borrow().len(), 2);
    }

    #[test]
    fn a_task_left_in_review_is_resumed_without_the_scan_and_from_the_saved_head() {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        let out = fx.requeue(&old.id, StartPolicy::default()).unwrap();
        fx.cloud.hide_tasks();
        let dirs = Continuing::default();
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        let calls = dirs.calls.borrow();
        assert_eq!(calls.len(), 1);
        let (id, cwd, branch, clones, heads) = &calls[0];
        assert_eq!(id, &out.pickup);
        assert_eq!(cwd, &fx.pickups()[1].bundle.launch.cwd);
        assert_eq!(branch, &old.cloud.as_ref().unwrap().branch);
        assert_eq!((*clones, heads), (0, &old.wip_heads));
        let reqs = fx.runs.requests.borrow();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[1].cwd, *cwd);
        let p = &fx.pickups()[1];
        assert_eq!(p.status, Status::Started);
        assert_eq!(fx.fresh.resume_looks.get(), 1);
        assert_eq!(fx.audit_events("expired"), 0);
        let head = crate::workdir::clone_tip(std::path::Path::new(cwd), branch);
        assert!(head.is_some());
    }

    #[test]
    fn a_continuation_that_finishes_publishes_like_any_run_and_can_pause_again() {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        let out = fx.requeue(&old.id, StartPolicy::default()).unwrap();
        fx.cloud.hide_tasks();
        fx.pass_dirs(&Continuing::default(), StartPolicy::default())
            .unwrap();
        fx.runs.exited.borrow_mut().push("mock-2".into());
        fx.pass_dirs(&Continuing::default(), StartPolicy::default())
            .unwrap();
        fx.pass_dirs(&Continuing::default(), StartPolicy::default())
            .unwrap();
        let now = fx.pickups().remove(1);
        assert_eq!(now.id, out.pickup);
        assert!(now.pr_url.is_some() && now.run_clean);
        assert_eq!(
            fx.publisher.calls.borrow().last().map(String::as_str),
            Some(now.id.as_str())
        );

        let again = cloud_fx();
        let old = paused_draft_of(&again);
        let out = again.requeue(&old.id, StartPolicy::default()).unwrap();
        again.cloud.hide_tasks();
        again
            .pass_dirs(&Continuing::default(), StartPolicy::default())
            .unwrap();
        again.runs.exited.borrow_mut().push("mock-2".into());
        again.runs.failed.borrow_mut().push("mock-2".into());
        again
            .pass_dirs(&Continuing::default(), StartPolicy::default())
            .unwrap();
        again.draft(&out.pickup).unwrap();
        let p = again.pickups().remove(1);
        assert!(p.paused_draft && p.pr_url.is_some() && !p.wip_heads.is_empty());
        assert_eq!(
            state::paused_resumable(&state::load(&again.paths).unwrap()),
            [p.id]
        );
    }

    #[test]
    fn a_branch_that_moved_fails_the_continuation_without_a_run_and_never_pushes() {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        fx.requeue(&old.id, StartPolicy::default()).unwrap();
        fx.cloud.hide_tasks();
        let dirs = Continuing::default();
        dirs.refuse.set(true);
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        let p = fx.pickups().remove(1);
        assert_eq!(p.status, Status::Failed);
        assert!(p.reason.as_deref().unwrap().contains("not at the commit"));
        assert_eq!(fx.runs.requests.borrow().len(), 1);
        assert_eq!(fx.publisher.calls.borrow().len(), 1);
        assert!(!std::path::Path::new(&p.bundle.launch.cwd).exists());
    }

    #[test]
    fn a_task_that_left_review_or_was_taken_is_not_resumed() {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        fx.requeue(&old.id, StartPolicy::default()).unwrap();
        fx.cloud.hide_tasks();
        fx.fresh.review_gone.set(true);
        let dirs = Continuing::default();
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        assert!(dirs.calls.borrow().is_empty() && fx.runs.requests.borrow().len() == 1);
        let p = fx.pickups().remove(1);
        assert_eq!(p.status, Status::Expired);
        assert!(p.reason.as_deref().unwrap().starts_with("skipped_taken"));
    }

    #[test]
    fn a_multi_repository_pause_records_a_head_per_clone_and_resumes_them_all() {
        let (fx, _second) = multi_fx();
        let old = {
            let p = started_and_exited(&fx);
            fx.draft(&p.id).unwrap();
            fx.pickups().remove(0)
        };
        assert_eq!(
            old.wip_heads.keys().cloned().collect::<Vec<_>>(),
            ["backend", "frontend"]
        );
        fx.requeue(&old.id, StartPolicy::default()).unwrap();
        fx.cloud.hide_tasks();
        let dirs = Continuing::default();
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        let calls = dirs.calls.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!((calls[0].3, &calls[0].4), (2, &old.wip_heads));
        assert_eq!(
            dirs.names.borrow()[0],
            BTreeMap::from([
                ("backend".to_string(), "tmgr-dev/backend".to_string()),
                ("frontend".to_string(), "tmgr-dev/frontend".to_string()),
            ])
        );
        let p = fx.pickups().remove(1);
        assert_eq!(p.status, Status::Started);
        assert_eq!(p.clones.len(), 2);
    }

    fn continuing_fx() -> (Fx, Pickup) {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        fx.requeue(&old.id, StartPolicy::default()).unwrap();
        fx.cloud.hide_tasks();
        (fx, old)
    }

    #[test]
    fn a_continuation_asks_the_cloud_gate_and_starts_on_the_same_approval() {
        let (fx, _) = continuing_fx();
        let before = fx.cloud.gate_calls.get();
        let dirs = Continuing::default();
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        assert_eq!(fx.cloud.gate_calls.get(), before + 1);
        assert_eq!(fx.pickups()[1].status, Status::Started);
        assert_eq!(
            dirs.names.borrow()[0],
            BTreeMap::from([(String::new(), "acme/widgets".to_string())])
        );
    }

    #[test]
    fn a_continuation_whose_approval_changed_or_was_withdrawn_expires_without_a_clone() {
        let (fx, _) = continuing_fx();
        fx.cloud.hidden.borrow_mut()[0].body = "edited after the pause".into();
        let dirs = Continuing::default();
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        let p = fx.pickups().remove(1);
        assert_eq!(p.status, Status::Expired);
        assert!(
            p.reason.as_deref().unwrap().contains("approval"),
            "{:?}",
            p.reason
        );
        assert!(dirs.calls.borrow().is_empty() && fx.runs.requests.borrow().len() == 1);

        let (fx, _) = continuing_fx();
        fx.cloud.hidden.borrow_mut()[0].refused = Some("the approval was withdrawn".into());
        let dirs = Continuing::default();
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        let p = fx.pickups().remove(1);
        assert_eq!(p.status, Status::Expired);
        assert!(p.reason.as_deref().unwrap().contains("withdrawn"));
        assert!(dirs.calls.borrow().is_empty());
    }

    #[test]
    fn a_continuation_waits_when_the_gate_cannot_be_reached() {
        let (fx, _) = continuing_fx();
        fx.cloud.gate_error.set(true);
        let dirs = Continuing::default();
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        assert_eq!(fx.pickups()[1].status, Status::Approved);
        assert!(dirs.calls.borrow().is_empty());
    }

    #[test]
    fn an_approval_older_than_the_limit_is_not_reused_even_when_the_pickup_is_fresh() {
        let (fx, _) = continuing_fx();
        let old = Utc::now().timestamp() - 25 * 3600;
        fx.cloud.signed_at.set(old);
        let mut st = state::load(&fx.paths).unwrap();
        st.pickups[1].cloud.as_mut().unwrap().claim.signed_at = old;
        state::save(&fx.paths, &mut st).unwrap();
        let dirs = Continuing::default();
        fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        let p = fx.pickups().remove(1);
        assert_eq!(p.status, Status::Expired);
        assert!(p.reason.as_deref().unwrap().contains("24 hours"));
        assert!(dirs.calls.borrow().is_empty());
    }

    #[test]
    fn resuming_needs_an_auto_rule() {
        let fx = cloud_fx();
        let old = paused_draft_of(&fx);
        let mut file = rules::load(&fx.paths).unwrap().file;
        file.rules[0].auto = false;
        fx.write(file);
        let e = fx.requeue(&old.id, StartPolicy::default()).unwrap_err();
        assert!(e.message.contains("auto rule"), "{}", e.message);
        assert_eq!(fx.pickups().len(), 1);
    }

    #[test]
    fn only_repositories_that_got_a_push_keep_a_saved_head() {
        let (fx, _second) = multi_fx();
        let p = started_and_exited(&fx);
        fx.publisher
            .pushed
            .replace(Some(vec!["tmgr-dev/backend".to_string()]));
        fx.draft(&p.id).unwrap();
        let old = fx.pickups().remove(0);
        assert_eq!(old.wip_heads.keys().collect::<Vec<_>>(), ["backend"]);
    }

    #[test]
    fn without_a_requeue_nothing_continues_and_a_review_task_stays_untouched() {
        let fx = cloud_fx();
        paused_draft_of(&fx);
        fx.cloud.hide_tasks();
        let dirs = Continuing::default();
        for _ in 0..3 {
            fx.pass_dirs(&dirs, StartPolicy::default()).unwrap();
        }
        assert!(dirs.calls.borrow().is_empty() && fx.runs.requests.borrow().len() == 1);
        assert_eq!(fx.pickups().len(), 1);
    }

    #[test]
    fn pin_of_refuses_agy_from_rule_or_plan_profile() {
        let fx = Fx::new(|_| {});
        let policy = StartPolicy {
            plan: Some(Arc::new(TaskPlan {
                profile: Some("agy".into()),
                ..Default::default()
            })),
            ..Default::default()
        };
        let deps = Deps {
            source: &fx.source,
            cloud: &fx.cloud,
            publisher: &fx.publisher,
            runs: &fx.runs,
            profiles: &fx.profiles,
            workdirs: &GitClone,
            fresh: &fx.fresh,
            local_minutes: 12 * 60,
            now: Utc::now(),
            policy,
        };
        let loaded = rules::load(&fx.paths).unwrap();
        let err = pin_of(&loaded.file.rules[0], false, &deps).unwrap_err();
        assert_eq!(
            err,
            "agy sessions accept input only from the owner (Google ToS)"
        );
    }

    mod team {
        use super::*;
        include!("engine/team_tests.rs");
    }

    mod solo {
        use super::*;
        include!("engine/solo_tests.rs");
    }
}
