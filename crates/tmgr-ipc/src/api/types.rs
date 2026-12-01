use super::bundle::{RunBundle, TeamLink};
use super::screen::{Line, Modes, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

fn default_cols() -> u16 {
    80
}

fn default_rows() -> u16 {
    24
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateKind {
    Starting,
    Working,
    Waiting,
    Blocked,
    Exited,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub kind: StateKind,
    pub since_ms: u64,
    pub detail: Option<String>,
    pub exit_code: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRef {
    pub workspace_id: i64,
    pub task_id: i64,
}

/// Params of `sessions.create` (raw argv, `client: "cli"` only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateReq {
    pub argv: Vec<String>,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_pass: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskRef>,
}

/// A conversation the agent recorded outside the runner, resumed or forked by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalResume {
    pub id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fork: bool,
}

/// Params of `runs.create` (the runner resolves argv from the profile).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunCreateReq {
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskRef>,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<RunBundle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd_pin: Option<CwdPin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust_cwd: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust_via_repo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe_pin: Option<ExePin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argv_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_work: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud: Option<CloudApproval>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unattended: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clones: Vec<CloneSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_sandbox: Option<NoSandbox>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_resume: Option<ExternalResume>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub permission_cards: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checkpoints: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<TeamLink>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub finish_marker: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manager: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn_card: Option<String>,
}

/// A manual run outside the OS sandbox (`client: "cli"` only): the agent gets the real home and the caller's environment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoSandbox {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

/// Params of `manager.unrestricted` (`client: "cli"` only): a manager without the sandbox, in bypass mode, after the follower PIN.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagerUnrestrictedReq {
    pub run: RunCreateReq,
    pub pin: String,
}

impl std::fmt::Debug for ManagerUnrestrictedReq {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManagerUnrestrictedReq")
            .field("run", &self.run)
            .field("pin", &"<redacted>")
            .finish()
    }
}

/// Params of `manager.remote_policy_set` (`client: "cli"` or `"desktop"`, never from inside a session).
/// `ask: true` is accepted only from `cli` with the follower `pin`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemotePolicySetReq {
    pub leader: String,
    pub ask: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
}

impl std::fmt::Debug for RemotePolicySetReq {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemotePolicySetReq")
            .field("leader", &self.leader)
            .field("ask", &self.ask)
            .field("pin", &self.pin.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePolicyLeader {
    pub machine: String,
    pub ask: bool,
    pub ops: Vec<crate::mgr_rpc::Op>,
}

/// Result of `manager.remote_policy`; `legacy` is true while the policy file has no `ask_from` key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePolicyInfo {
    pub leaders: Vec<RemotePolicyLeader>,
    pub legacy: bool,
}

/// Params of `orchestrator.create` (`client: "cli"` only): the runner builds the command and the prompt itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrchestratorCreateReq {
    pub profile: String,
    pub cwd: String,
    pub start_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe_pin: Option<ExePin>,
}

impl OrchestratorCreateReq {
    pub fn as_run(&self) -> RunCreateReq {
        RunCreateReq {
            team: None,
            finish_marker: false,
            parent_session: None,
            spawn_card: None,
            manager: false,
            prompt: None,
            profile: self.profile.clone(),
            task: None,
            cwd: self.cwd.clone(),
            name: self.name.clone(),
            model: None,
            cols: default_cols(),
            rows: default_rows(),
            bundle: None,
            bundle_sha256: None,
            cwd_pin: None,
            origin: None,
            permission_mode: None,
            start_key: Some(self.start_key.clone()),
            clone_of: None,
            trust_cwd: None,
            trust_via_repo: None,
            exe_pin: self.exe_pin.clone(),
            argv_sha256: None,
            agent_work: false,
            cloud: None,
            unattended: true,
            clones: Vec::new(),
            no_sandbox: None,
            external_resume: None,
            permission_cards: false,
            checkpoints: false,
        }
    }
}

/// One clone of a multi-repository run: the folder `<cwd>/<name>` cloned from the repository `clone_of`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneSpec {
    pub name: String,
    pub clone_of: String,
}

/// The owner's signed approval of a task of a cloud workspace, checked again by the runner against its local allow store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudApproval {
    pub host: String,
    pub user_id: i64,
    pub workspace_id: i64,
    pub task_id: i64,
    pub category_id: i64,
    pub content_sha256: String,
    pub key_id: String,
    pub signed_at: i64,
    pub signature: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repos_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_sha256: Option<String>,
}

/// The leader to follower link a run was started for, and the link's generation at that time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub link: String,
    pub generation: u64,
}

/// Params of `origin.revoke`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginRevokeParams {
    pub link: String,
    pub generation: u64,
}

/// Result of `origin.revoke`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginRevoked {
    pub killed: u32,
    #[serde(default)]
    pub unconfirmed: Vec<String>,
}

/// One element of the `candidates.list` result: a refreshed agent login waiting for `tmgr agents sync`. Never carries contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateInfo {
    pub profile: String,
    pub source: String,
    pub created_ms: u64,
    pub session: String,
}

/// Result of `runs.restore`: the new session and whether the agent was started with its resume arguments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoredRun {
    pub session: SessionInfo,
    pub resumed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

/// Params of `sessions.resume`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResumeParams {
    pub id: String,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_sandbox: Option<NoSandbox>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkParams {
    pub id: String,
    pub agent_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
}

/// The agent executable a human approved: canonical path and the SHA-256 of its contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExePin {
    pub path: String,
    pub sha256: String,
}

/// Identity (`stat` device and inode) of the folder a human approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CwdPin {
    pub dev: u64,
    pub ino: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub name: String,
    pub argv: Vec<String>,
    pub cwd: String,
    pub profile: Option<String>,
    pub state: State,
    pub created_ms: u64,
    pub cols: u16,
    pub rows: u16,
    pub shim_pid: u32,
    pub child_pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_s: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_sandbox: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoints: Option<super::checkpoints::CheckpointStatus>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub permission_cards: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<TeamLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<LimitHit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_from: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub managed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manager: bool,
}

/// The agent printed its usage-limit message and the message stayed on screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitHit {
    pub line: String,
    pub at_ms: u64,
}

/// Params of `runs.lookup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookupParams {
    pub start_key: String,
}

/// Params of `profiles.login_check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginCheckParams {
    pub profile: String,
}

/// Result of `profiles.login_check`: why a session of the profile cannot start for lack of a login, or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Result of `runs.status`: cheap, no screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunStatus {
    pub id: String,
    pub alive: bool,
    pub state: StateKind,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
}

/// Params of `sessions.text`; `lines` is 1..=10000, default is the screen height.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextParams {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
}

/// Result of `sessions.text`: plain text, oldest line first, the last line is the bottom screen row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionText {
    pub id: String,
    pub rows: u16,
    pub cols: u16,
    pub lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrapped: Vec<bool>,
    pub scroll_max: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusInfo {
    pub pid: u32,
    pub version: String,
    pub proto: u32,
    pub uptime_s: u64,
    pub sessions: usize,
}

/// Payload of an `Event` push (a session state change).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventMsg {
    pub session: String,
    pub state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

/// Payload of a `Screen` push; `full` carries `snapshot`, otherwise `lines` are changed rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenPush {
    pub session: String,
    pub full: bool,
    #[serde(default)]
    pub snapshot: Option<Snapshot>,
    #[serde(default)]
    pub lines: Vec<(usize, Line)>,
    #[serde(default)]
    pub cursor: Option<(u16, u16)>,
    #[serde(default)]
    pub modes: Option<Modes>,
    #[serde(default)]
    pub scroll_offset: usize,
    #[serde(default)]
    pub scroll_max: usize,
}

/// Params of `sessions.remove`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdParams {
    pub id: String,
}

/// Params of `sessions.rename`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameParams {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KillParams {
    pub id: String,
    pub signal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendParams {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_prompt: bool,
}

/// Params of `attach.open` and `attach.set`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachParams {
    #[serde(default)]
    pub sessions: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sizes: BTreeMap<String, (u16, u16)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutSetParams {
    pub layout: Value,
}

/// A folder whose agent folder-trust question is answered in advance (`trust.list`, `trust.add`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedFolder {
    pub path: String,
    pub dev: u64,
    pub ino: u64,
    pub added_ms: u64,
    /// `command` (`tmgr runner trust`) or `answered` (the owner said yes in a session).
    pub how: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathParams {
    pub path: String,
    /// `trust.add`: the folder identity the person confirmed ; a different folder at the path is refused. `objects.deny`: also removes the entry with this identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dev: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ino: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustRemoved {
    pub removed: bool,
}

/// Params of `objects.allow`: the folder identity and walk time the person confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectsAllowParams {
    pub path: String,
    pub dev: u64,
    pub ino: u64,
    pub birth_ns: u64,
    pub fsid: u64,
    pub measured_ms: u64,
}

/// A folder exempt from the shared git object check (`objects.allow`, `objects.list`); `stale` is set by `objects.list` only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExemptFolder {
    pub path: String,
    pub dev: u64,
    pub ino: u64,
    #[serde(default)]
    pub birth_ns: u64,
    #[serde(default)]
    pub fsid: u64,
    pub added_ms: u64,
    pub measured_ms: u64,
    #[serde(default)]
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectsDenied {
    pub removed: bool,
}

/// One agent permission prompt, from `permissions.list` (`client: "cli"` only).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionCard {
    pub id: String,
    pub session: String,
    pub agent: String,
    pub tool: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub danger: Vec<String>,
    pub can_answer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_label: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero_ms")]
    pub armed_in_ms: u64,
}

fn is_zero_ms(v: &u64) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionChoice {
    Yes,
    Always,
    No,
}

/// Params of `permissions.answer` (`client: "cli"` only). The daemon re-checks the live prompt and refuses if it changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionAnswer {
    pub session: String,
    pub card: String,
    pub choice: PermissionChoice,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed: bool,
}
