//! The typed, versioned contract of the TMGR runner (see `PROTOCOL.md`).
//!
//! Compatibility rules: the major version is `PROTO_VERSION`; a mismatch is a
//! `proto_mismatch` error and the connection is closed. Additive changes (new
//! optional fields, methods, push types) keep the major and add a capability
//! string to `Welcome.caps`. Clients ignore unknown fields and unknown push
//! `type`s; servers answer unknown methods with `unknown_method`.

mod autopilot;
mod bundle;
mod checkpoints;
mod error;
mod handoff;
pub mod policy;
mod screen;
mod spawnauth;
mod switch;
mod types;
mod worklog;

pub use autopilot::*;
pub use bundle::*;
pub use checkpoints::*;
pub use error::ErrorCode;
pub use handoff::*;
pub use screen::*;
pub use spawnauth::*;
pub use switch::*;
pub use types::*;
pub use worklog::*;

pub use crate::proto::{
    Attention, Auth, Challenge, ClientMsg, ErrorBody, Focus, Handshake, Hello, Request, Resize,
    Response, Scroll, ServerMsg, Welcome, PROTO_VERSION,
};

pub mod caps {
    pub const SESSIONS_V1: &str = "sessions.v1";
    pub const ATTACH_V1: &str = "attach.v1";
    pub const RUNS_CREATE_V1: &str = "runs.create.v1";
    pub const TASK_REF_V1: &str = "task_ref.v1";
    pub const LAYOUT_V1: &str = "layout.v1";
    pub const RUN_BUNDLE_V1: &str = "run_bundle.v1";
    pub const CWD_PIN_V1: &str = "cwd_pin.v1";
    pub const LINK_ORIGIN_V1: &str = "link_origin.v1";
    pub const CANDIDATES_V1: &str = "candidates.v1";
    pub const WORKLOG_V1: &str = "worklog.v1";
    pub const RUNS_RESTORE_V1: &str = "runs.restore.v1";
    pub const PERMISSION_MODE_V1: &str = "permission_mode.v1";
    pub const START_KEY_V1: &str = "start_key.v1";
    pub const RUN_STATUS_V1: &str = "run_status.v1";
    pub const CLONE_DIR_V1: &str = "clone_dir.v1";
    pub const SESSION_TEXT_V1: &str = "session_text.v1";
    pub const TRUST_CWD_V1: &str = "trust_cwd.v1";
    pub const AGENT_WORK_V1: &str = "agent_work.v1";
    pub const EXE_PIN_V1: &str = "exe_pin.v1";
    pub const ARGV_PIN_V1: &str = "argv_pin.v1";
    pub const TRUSTED_FOLDERS_V1: &str = "trusted_folders.v1";
    pub const TRUST_VIA_REPO_V1: &str = "trust_via_repo.v1";
    pub const MULTI_CLONE_V1: &str = "multi_clone.v1";
    pub const AUTOPILOT_V1: &str = "autopilot.v1";
    pub const SIGNED_CONTEXT_V1: &str = "signed_context.v1";
    pub const TEAM_V1: &str = "team.v1";
    pub const TEAM_WORKERS_V1: &str = "team.workers.v1";
    pub const TEAM_MULTI_V1: &str = "team.multi.v1";
    pub const ORCHESTRATOR_V1: &str = "orchestrator.v1";
    pub const SESSIONS_RESUME_V1: &str = "sessions_resume.v1";
    pub const HUMAN_TIME_V1: &str = "human_time.v1";
    pub const SESSIONS_FORK_V1: &str = "sessions_fork.v1";
    pub const MANUAL_BYPASS_V1: &str = "manual_bypass.v1";
    pub const NO_SANDBOX_V1: &str = "no_sandbox.v1";
    pub const EXTERNAL_RESUME_V1: &str = "external_resume.v1";
    pub const CHECKPOINTS_V1: &str = "checkpoints.v1";
    pub const PERMISSION_CARDS_V1: &str = "permission_cards.v1";
    pub const PROFILES_LOGIN_CHECK_V1: &str = "profiles_login_check.v1";
    pub const CHAT_V1: &str = "chat.v1";
    pub const MANAGER_V1: &str = "manager.v1";
    pub const CHAT_ACTIVITY_V1: &str = "chat.activity.v1";
    pub const CHAT_MENTION_V1: &str = "chat.mention.v1";
    pub const CHAT_BLOB_V1: &str = "chat.blob.v1";
    pub const CHAT_ARTIFACTS_V1: &str = "chat.artifacts.v1";
    pub const RUN_PROMPT_V1: &str = "run_prompt.v1";
    pub const HANDOFF_V1: &str = "handoff.v1";
    pub const SWITCH_V1: &str = "switch.v1";
    pub const SWITCH_MODEL_V1: &str = "switch.model.v1";
    pub const SPAWNAUTH_V1: &str = "spawnauth.v1";
    pub const OBJECT_EXEMPT_V1: &str = "object_exempt.v1";
    pub const MANAGER_UNRESTRICTED_V1: &str = "manager.unrestricted.v1";
    pub const SPAWN_DECIDE_V1: &str = "spawn_decide.v1";
    pub const MANAGER_REMOTE_POLICY_V1: &str = "manager.remote_policy.v1";
    pub const FOLDERS_V1: &str = "folders.v1";
    pub const FS_V1: &str = "fs.v1";
    pub const SHELL_V1: &str = "shell.v1";
    pub const PROGRAM_STATUS_V1: &str = "program_status.v1";
    pub const SHELL_LAYOUT_V1: &str = "shell_layout.v1";
    pub const SHELL_SUGGEST_V1: &str = "shell_suggest.v1";
    pub const LINK_RESUME_V1: &str = "link_resume.v1";
    pub const PERMIT_POLICY_V1: &str = "permit_policy.v1";

    pub const ALL: [&str; 61] = [
        SESSIONS_V1,
        ATTACH_V1,
        RUNS_CREATE_V1,
        TASK_REF_V1,
        LAYOUT_V1,
        RUN_BUNDLE_V1,
        CWD_PIN_V1,
        LINK_ORIGIN_V1,
        CANDIDATES_V1,
        WORKLOG_V1,
        RUNS_RESTORE_V1,
        PERMISSION_MODE_V1,
        START_KEY_V1,
        RUN_STATUS_V1,
        CLONE_DIR_V1,
        SESSION_TEXT_V1,
        TRUST_CWD_V1,
        AGENT_WORK_V1,
        EXE_PIN_V1,
        ARGV_PIN_V1,
        TRUSTED_FOLDERS_V1,
        TRUST_VIA_REPO_V1,
        MULTI_CLONE_V1,
        AUTOPILOT_V1,
        SIGNED_CONTEXT_V1,
        TEAM_V1,
        ORCHESTRATOR_V1,
        SESSIONS_RESUME_V1,
        HUMAN_TIME_V1,
        SESSIONS_FORK_V1,
        MANUAL_BYPASS_V1,
        NO_SANDBOX_V1,
        EXTERNAL_RESUME_V1,
        CHECKPOINTS_V1,
        PERMISSION_CARDS_V1,
        TEAM_WORKERS_V1,
        TEAM_MULTI_V1,
        PROFILES_LOGIN_CHECK_V1,
        CHAT_V1,
        MANAGER_V1,
        RUN_PROMPT_V1,
        HANDOFF_V1,
        SWITCH_V1,
        SPAWNAUTH_V1,
        OBJECT_EXEMPT_V1,
        MANAGER_UNRESTRICTED_V1,
        CHAT_ACTIVITY_V1,
        SPAWN_DECIDE_V1,
        CHAT_MENTION_V1,
        MANAGER_REMOTE_POLICY_V1,
        CHAT_BLOB_V1,
        SWITCH_MODEL_V1,
        CHAT_ARTIFACTS_V1,
        FOLDERS_V1,
        FS_V1,
        SHELL_V1,
        PROGRAM_STATUS_V1,
        SHELL_LAYOUT_V1,
        SHELL_SUGGEST_V1,
        LINK_RESUME_V1,
        PERMIT_POLICY_V1,
    ];
}

pub mod method {
    pub const RUNNER_STATUS: &str = "runner.status";
    pub const RUNNER_STOP: &str = "runner.stop";
    pub const SESSIONS_LIST: &str = "sessions.list";
    pub const SESSIONS_CREATE: &str = "sessions.create";
    pub const SESSIONS_KILL: &str = "sessions.kill";
    pub const SESSIONS_SEND: &str = "sessions.send";
    pub const PERMISSIONS_LIST: &str = "permissions.list";
    pub const PERMISSIONS_ANSWER: &str = "permissions.answer";
    pub const SESSIONS_REMOVE: &str = "sessions.remove";
    pub const SESSIONS_RENAME: &str = "sessions.rename";
    pub const SESSIONS_WORKLOG: &str = "sessions.worklog";
    pub const RUNS_CREATE: &str = "runs.create";
    pub const MANAGER_UNRESTRICTED: &str = "manager.unrestricted";
    pub const MANAGER_REMOTE_POLICY: &str = "manager.remote_policy";
    pub const MANAGER_REMOTE_POLICY_SET: &str = "manager.remote_policy_set";
    pub const PERMIT_POLICY: &str = "permit.policy";
    pub const PERMIT_POLICY_SET: &str = "permit.policy_set";
    pub const LAYOUT_GET: &str = "layout.get";
    pub const LAYOUT_SET: &str = "layout.set";
    pub const ATTACH_OPEN: &str = "attach.open";
    pub const ATTACH_SET: &str = "attach.set";
    pub const ORIGIN_REVOKE: &str = "origin.revoke";
    pub const CANDIDATES_LIST: &str = "candidates.list";
    pub const PROFILES_LOGIN_CHECK: &str = "profiles.login_check";
    pub const RUNS_RESTORE: &str = "runs.restore";
    pub const SESSIONS_RESUME: &str = "sessions.resume";
    pub const SESSIONS_FORK: &str = "sessions.fork";
    pub const RUNS_LOOKUP: &str = "runs.lookup";
    pub const RUNS_STATUS: &str = "runs.status";
    pub const SESSIONS_TEXT: &str = "sessions.text";
    pub const TRUST_LIST: &str = "trust.list";
    pub const TRUST_ADD: &str = "trust.add";
    pub const TRUST_REMOVE: &str = "trust.remove";
    pub const OBJECTS_ALLOW: &str = "objects.allow";
    pub const OBJECTS_DENY: &str = "objects.deny";
    pub const OBJECTS_LIST: &str = "objects.list";
    pub const AUTOPILOT_START: &str = "autopilot.start";
    pub const AUTOPILOT_STATUS: &str = "autopilot.status";
    pub const AUTOPILOT_CONTROL: &str = "autopilot.control";
    pub const AUTOPILOT_LOG: &str = "autopilot.log";
    pub const ORCHESTRATOR_CREATE: &str = "orchestrator.create";
    pub const CHECKPOINTS_ENABLE: &str = "checkpoints.enable";
    pub const CHECKPOINTS_LIST: &str = "checkpoints.list";
    pub const CHECKPOINTS_DIFF: &str = "checkpoints.diff";
    pub const CHECKPOINTS_RESTORE: &str = "checkpoints.restore";
    pub const HANDOFF_PREPARE: &str = "handoff.prepare";
    pub const HANDOFF_FINISH: &str = "handoff.finish";
    pub const SESSIONS_SWITCH: &str = "sessions.switch";
    pub const SPAWN_CHALLENGE: &str = "spawn.challenge";
    pub const SPAWN_CARD: &str = "spawn.card";
    pub const SPAWN_DECIDE: &str = "spawn.decide";
    pub const SPAWN_KEYS_LIST: &str = "spawn.keys.list";
    pub const SPAWN_KEYS_APPROVE: &str = "spawn.keys.approve";
    pub const SPAWN_KEYS_REVOKE: &str = "spawn.keys.revoke";
    pub const PRESENCE_KEYS_LIST: &str = "presence.keys.list";
    pub const PRESENCE_KEYS_APPROVE: &str = "presence.keys.approve";
    pub const PRESENCE_KEYS_REVOKE: &str = "presence.keys.revoke";
    pub const FOLDERS_PROJECTS: &str = "folders.projects";
    pub const FOLDERS_BROWSE: &str = "folders.browse";
    pub const FOLDERS_WORKTREES: &str = "folders.worktrees";
    pub const FOLDERS_PIN: &str = "folders.pin";
    pub const FOLDERS_UNPIN: &str = "folders.unpin";
    pub const FOLDERS_MKDIR: &str = "folders.mkdir";
    pub const FOLDERS_CREATE_WORKTREE: &str = "folders.create_worktree";
    pub const FS_LIST: &str = "fs.list";
    pub const FS_READ: &str = "fs.read";
    pub const FS_WRITE: &str = "fs.write";
    pub const SHELL_CREATE: &str = "shell.create";
    pub const SHELL_HISTORY: &str = "shell.history";
    pub const SHELL_HISTORY_CLEAR: &str = "shell.history.clear";
    pub const SHELL_REVOKE: &str = "shell.revoke";
    pub const SHELL_LAYOUT_GET: &str = "shell.layout.get";
    pub const SHELL_LAYOUT_SET: &str = "shell.layout.set";
}

pub mod limits {
    pub const MAX_COLS: u16 = 500;
    pub const MAX_ROWS: u16 = 200;
    pub const MAX_INPUT: usize = 64 << 10;
    pub const MAX_PUSH: usize = 256 << 10;
    pub const MAX_BUNDLE: usize = 1 << 20;
    pub const MAX_RUN_PROMPT: usize = 100_000;
    pub const MAX_TEXT_LINES: u32 = 10_000;
    pub const MAX_AUTOPILOT_LOG: u32 = 1_000;
    pub const MAX_KILL_REASON: usize = 200;
    pub const MAX_SHELLS: usize = 32;
    pub const MAX_SHELL_COMMAND: usize = 4096;
    pub const MAX_BLOCK_OUTPUT_LINES: usize = 2000;
    pub const MAX_BLOCK_OUTPUT_BYTES: usize = 192 * 1024;
}

/// The only `Hello.client` value allowed to call `sessions.create`.
pub const CLIENT_CLI: &str = "cli";

/// The only `Hello.client` value allowed to call `runs.create` for a link (and it must).
pub const CLIENT_WORKER: &str = "worker";

/// The `Hello.client` value of the desktop app; with `cli` it may use the `autopilot.*` status, control and log methods.
pub const CLIENT_DESKTOP: &str = "desktop";

#[cfg(test)]
mod caps_tests {
    use super::caps::*;

    #[test]
    fn all_has_shell_caps_and_no_duplicates() {
        assert!(
            ALL.contains(&SHELL_V1)
                && ALL.contains(&PROGRAM_STATUS_V1)
                && ALL.contains(&SHELL_LAYOUT_V1)
                && ALL.contains(&SHELL_SUGGEST_V1)
        );
        let mut v = ALL.to_vec();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), ALL.len());
    }
}
