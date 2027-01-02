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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerStopParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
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

/// Result of `permit.policy`: the runner's `desktop_may_answer` (`none`, `safe`, `presence` or `all`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermitPolicyInfo {
    pub desktop: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermitPolicySetReq {
    pub desktop: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkParams {
    pub id: String,
    #[serde(default)]
    pub agent_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<SessionKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_status: Option<Vec<ProgramRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<ShellState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    Shell,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Permission,
    Question,
    Auth,
    #[serde(other)]
    Unknown,
}

/// One OSC 7501 program status record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub state: ProgramState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<BlockKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg: Option<String>,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellCommand {
    pub command: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub output_truncated: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interactive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellState {
    pub integration: bool,
    pub at_prompt: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<ShellCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<ShellCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggest: Option<ShellSuggest>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native_suggest: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestSource {
    History,
    Path,
    Git,
    Npm,
    Make,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellSuggest {
    pub line: String,
    pub completion: String,
    pub source: SuggestSource,
    pub row: u16,
    pub col: u16,
}

/// Params of `shell.create`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellCreateParams {
    pub cwd: std::path::PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub cols: u16,
    pub rows: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

/// Push `program_status`: the full record set of one session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramStatusPush {
    pub session: String,
    pub records: Vec<ProgramRecord>,
}

/// Push `shell_state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellStatePush {
    pub session: String,
    #[serde(flatten)]
    pub state: ShellState,
}

/// Params of `shell.history`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellHistoryParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellHistoryEntry {
    pub command: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub session: String,
}

/// Params of `shell.revoke`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellRevokeParams {
    pub link: String,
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
    /// When true, subdirectories under `path` are also trusted (if the ancestor at `path` still matches `dev`/`ino`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tree: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathParams {
    pub path: String,
    /// `trust.add`: the folder identity the person confirmed ; a different folder at the path is refused. `objects.deny`: also removes the entry with this identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dev: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ino: Option<u64>,
    /// `trust.add`: trust subdirectories under `path` too (refused on `/` and `$HOME`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tree: bool,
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

#[cfg(test)]
mod shell_tests {
    use super::*;
    use serde_json::json;

    fn rt<T: Serialize + for<'a> Deserialize<'a> + PartialEq + std::fmt::Debug>(v: T) {
        let j = serde_json::to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<T>(&j).unwrap(), v);
    }

    fn record() -> ProgramRecord {
        ProgramRecord {
            id: Some("build/x".into()),
            state: ProgramState::Blocked,
            kind: Some(BlockKind::Auth),
            progress: Some(40),
            app: Some("npm".into()),
            title: Some("t".into()),
            msg: Some("m".into()),
            updated_ms: 7,
        }
    }

    fn cmd() -> ShellCommand {
        ShellCommand {
            command: "ls".into(),
            cwd: "/a".into(),
            exit: Some(0),
            started_ms: 1,
            duration_ms: Some(2),
            output: Some("file.txt".into()),
            output_truncated: false,
            interactive: false,
        }
    }

    fn state() -> ShellState {
        ShellState {
            integration: true,
            at_prompt: false,
            cwd: Some("/a".into()),
            input_line: Some("ls".into()),
            running: Some(cmd()),
            last: Some(cmd()),
            suggest: Some(ShellSuggest {
                line: "git ch".into(),
                completion: "eckout".into(),
                source: SuggestSource::History,
                row: 3,
                col: 8,
            }),
            native_suggest: true,
        }
    }

    #[test]
    fn suggest_fields_are_optional_on_the_wire() {
        let old: ShellState =
            serde_json::from_str(r#"{"integration":true,"at_prompt":true}"#).unwrap();
        assert_eq!(old.suggest, None);
        assert!(!old.native_suggest);
        let json = serde_json::to_value(&old).unwrap();
        assert!(json.get("suggest").is_none() && json.get("native_suggest").is_none());
        let json = serde_json::to_value(state()).unwrap();
        assert_eq!(json["suggest"]["source"], "history");
        assert_eq!(json["native_suggest"], true);
        let odd: ShellSuggest =
            serde_json::from_str(r#"{"line":"a","completion":"b","source":"zzz","row":0,"col":1}"#)
                .unwrap();
        assert_eq!(odd.source, SuggestSource::Unknown);
    }

    #[test]
    fn command_output_fields_are_optional_on_the_wire() {
        let old: ShellCommand =
            serde_json::from_str(r#"{"command":"ls","cwd":"/a","started_ms":1}"#).unwrap();
        assert_eq!(old.output, None);
        assert!(!old.output_truncated);
        assert!(!old.interactive);
        let json = serde_json::to_value(&old).unwrap();
        assert!(json.get("output").is_none());
        assert!(json.get("output_truncated").is_none());
        assert!(json.get("interactive").is_none());

        let silent = ShellCommand {
            output: Some(String::new()),
            ..old.clone()
        };
        let silent_json = serde_json::to_value(&silent).unwrap();
        assert_eq!(silent_json["output"], "");
        let decoded: ShellCommand = serde_json::from_value(silent_json).unwrap();
        assert_eq!(decoded.output.as_deref(), Some(""));

        let tui = ShellCommand {
            interactive: true,
            output_truncated: true,
            ..old
        };
        let tui_json = serde_json::to_value(&tui).unwrap();
        assert_eq!(tui_json["interactive"], true);
        assert_eq!(tui_json["output_truncated"], true);
        assert!(tui_json.get("output").is_none());
        assert_eq!(
            serde_json::from_value::<ShellCommand>(tui_json).unwrap(),
            tui
        );
    }

    #[test]
    fn new_types_round_trip() {
        rt(record());
        rt(cmd());
        rt(state());
        rt(ShellCreateParams {
            cwd: "/tmp".into(),
            command: Some("ls".into()),
            name: Some("w".into()),
            cols: 80,
            rows: 24,
            origin: Some(Origin {
                link: "l".into(),
                generation: 2,
            }),
        });
        rt(ProgramStatusPush {
            session: "s_1".into(),
            records: vec![record()],
        });
        rt(ShellStatePush {
            session: "s_1".into(),
            state: state(),
        });
        rt(ShellHistoryParams {
            session: Some("s".into()),
            cwd: Some("/".into()),
            prefix: Some("g".into()),
            limit: Some(5),
            before_ms: Some(9),
        });
        rt(ShellHistoryEntry {
            command: "ls".into(),
            cwd: "/".into(),
            exit: Some(1),
            started_ms: 1,
            duration_ms: None,
            session: "s".into(),
        });
        rt(ShellRevokeParams { link: "l".into() });
    }

    #[test]
    fn shell_state_push_is_flat() {
        let v = serde_json::to_value(ShellStatePush {
            session: "s_1".into(),
            state: state(),
        })
        .unwrap();
        assert_eq!(v["session"], "s_1");
        assert_eq!(v["at_prompt"], false);
        assert!(v.get("state").is_none());
    }

    #[test]
    fn create_params_optionals_default() {
        let p: ShellCreateParams =
            serde_json::from_value(json!({"cwd": "/tmp", "cols": 80, "rows": 24, "extra": 1}))
                .unwrap();
        assert_eq!((p.command, p.name, p.origin), (None, None, None));
    }

    #[test]
    fn unknown_enum_values_are_tolerated() {
        assert_eq!(
            serde_json::from_value::<SessionKind>(json!("future")).unwrap(),
            SessionKind::Unknown
        );
        assert_eq!(
            serde_json::from_value::<ProgramState>(json!("clear")).unwrap(),
            ProgramState::Unknown
        );
        assert_eq!(
            serde_json::from_value::<BlockKind>(json!("x")).unwrap(),
            BlockKind::Unknown
        );
        assert_eq!(
            serde_json::to_value(SessionKind::Shell).unwrap(),
            json!("shell")
        );
    }

    fn base_info() -> Value {
        json!({"id":"s_1","name":"n","argv":["/bin/sh"],"cwd":"/","profile":null,
            "state":{"kind":"working","since_ms":1,"detail":null,"exit_code":null},"created_ms":1,"cols":80,"rows":24,"shim_pid":1,"child_pid":2})
    }

    #[test]
    fn old_session_info_parses_and_new_fields_stay_absent() {
        let Ok(info) = serde_json::from_value::<SessionInfo>(base_info()) else {
            panic!("old SessionInfo no longer parses");
        };
        assert!(info.kind.is_none() && info.program_status.is_none() && info.shell.is_none());
        let out = serde_json::to_value(&info).unwrap();
        for k in ["kind", "program_status", "shell"] {
            assert!(out.get(k).is_none(), "{k}");
        }
    }

    #[test]
    fn session_info_carries_shell_fields() {
        let mut j = base_info();
        j["kind"] = json!("shell");
        j["program_status"] = json!([{"state":"working","updated_ms":3}]);
        j["shell"] = json!({"integration":false,"at_prompt":true});
        let info: SessionInfo = serde_json::from_value(j).unwrap();
        assert_eq!(info.kind, Some(SessionKind::Shell));
        assert_eq!(info.program_status.unwrap()[0].state, ProgramState::Working);
        assert!(info.shell.unwrap().at_prompt);
    }
}
