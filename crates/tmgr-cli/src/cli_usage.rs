use clap::{Args, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub struct UsageArgs {
    #[command(subcommand)]
    pub command: Option<UsageCommand>,
    #[command(flatten)]
    pub summary: SummaryArgs,
}

#[derive(Args, Default)]
pub struct SummaryArgs {
    /// Today only
    #[arg(long, group = "period")]
    pub today: bool,
    /// Yesterday only
    #[arg(long, group = "period")]
    pub yesterday: bool,
    /// The last 7 days including today
    #[arg(long, group = "period")]
    pub week: bool,
    /// The last 30 days including today
    #[arg(long, group = "period")]
    pub month: bool,
    /// First day, YYYY-MM-DD (local time zone)
    #[arg(long, value_name = "DATE", conflicts_with = "period")]
    pub since: Option<String>,
    /// Last day, YYYY-MM-DD, included (default: today)
    #[arg(
        long,
        value_name = "DATE",
        requires = "since",
        conflicts_with = "period"
    )]
    pub until: Option<String>,
    /// Group by one dimension
    #[arg(long, value_enum, value_name = "DIMENSION")]
    pub by: Option<By>,
    /// Only usage linked to this task (TM-512 or #8974)
    #[arg(long, value_name = "REF")]
    pub task: Option<String>,
    /// Only this tool
    #[arg(long, value_enum)]
    pub tool: Option<ToolArg>,
    /// Only this account label
    #[arg(long, value_name = "LABEL")]
    pub account: Option<String>,
    /// Do not scan the logs first
    #[arg(long)]
    pub no_scan: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum By {
    Tool,
    Model,
    Account,
    Project,
    Branch,
    Day,
    Task,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ToolArg {
    Claude,
    Codex,
}

#[derive(Subcommand)]
pub enum UsageCommand {
    /// Rate limit windows with percent used and the time until reset
    Limits {
        /// Do not scan the logs first
        #[arg(long)]
        no_scan: bool,
    },
    /// Cost, time, tokens and the agent tree of one task
    Task(TaskArgs),
    /// Read new log lines into the local usage database (not when reading is denied, see `tmgr usage consent`)
    Scan,
    /// Accounts whose logs are scanned (default roots plus the ones you add)
    Accounts {
        #[command(subcommand)]
        command: Option<AccountsCommand>,
    },
    /// Model prices used for the API-equivalent cost
    Pricing {
        #[command(subcommand)]
        command: Option<PricingCommand>,
    },
    /// Upload per-task usage to TMGR (opt-in; automatic uploads only after a separate confirmation)
    Sync(SyncArgs),
    /// Send this machine's daily totals and rate limits to TMGR for the AI usage page (on by default; `off` stops it)
    #[command(
        long_about = "Send this machine's AI usage to your TMGR account: per day, agent, model and task the tokens, cost, number of sessions and events, and the rate limit windows (percent used, reset time, plan). The machine is shown under its name (default: the short hostname; `tmgr usage machine label NAME` changes it). Only the name and numbers are sent: never prompts, replies, code, file paths or command lines, and an account label that looks like a path or an email is sent as `default`.\n\nIt runs by itself after each agent run and every 15 minutes while the runner is up, and only reads logs when `tmgr usage consent` allows it. `tmgr usage machine off` stops it; remove the machine on the TMGR AI usage page to delete what was sent."
    )]
    Machine(MachineArgs),
    /// Whether tmgr may read the Claude Code and Codex logs on this device: status, allow or deny
    #[command(
        long_about = "Whether tmgr may read the local Claude Code and Codex logs on this device. The choice is stored in the usage data folder and shared with TMGR desktop (AI Usage, Settings -> Privacy).\n\nUntil you choose, commands you run by hand (`tmgr usage`, `limits`, `task`, `scan`, `sync`) still read the logs, while TMGR desktop and background scans (autopilot, automatic sync after an agent run) do not. After `deny` nothing reads them; the commands show the stored data. Kept: counts, tokens, cost, model names, timestamps, session ids, project folders and branches, names of the tools, skills and commands used, edited file types and pull requests. Prompt and reply text is never stored. Nothing leaves this device unless you upload it with `tmgr usage sync`.\n\nWithout it, agent notifications (the Claude Code Stop hook) do not read the session transcript either. The setting also covers the runner (`tmgr runner`, `tmgr attach`, `tmgr questions`). With reading allowed, for sessions it starts the runner reads their logs for titles, questions and status, saves detected questions (your prompt and the reply text) on disk (`tmgr questions`), and may send reply text to Claude (Haiku) to classify questions. Without `allow` the runner reads none of it, even for commands you run by hand (export, summary, fork, `tmgr runner session summary`); this is an exception to the rule above that hand-run commands still read while unset. Sessions then show the plain agent name and no questions are detected; running, waiting and exited keep working. `deny` stops the next read; questions already saved stay until `tmgr usage reset` (or Forget scanned data in TMGR desktop), which deletes them too and keeps the `tmgr questions haiku` setting. If reading is allowed again, questions from sessions whose logs are still there can be detected again."
    )]
    Consent {
        #[command(subcommand)]
        command: Option<ConsentCommand>,
    },
    /// Delete all usage data (database and statusline snapshots) and, where the runner is built in, saved runner questions
    Reset,
    /// Claude Code statusLine integration for rate limits
    Statusline {
        #[command(subcommand)]
        command: StatuslineCommand,
    },
    #[command(name = "statusline-hook", hide = true)]
    StatuslineHook(StatuslineHookArgs),
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct MachineArgs {
    #[command(subcommand)]
    pub command: Option<MachineCommand>,
}

#[derive(Subcommand)]
pub enum MachineCommand {
    /// Machine id, name, whether sending is on and when it last ran (default)
    Status,
    /// Rename this machine (1 to 64 characters)
    Label {
        #[arg(value_name = "NAME")]
        name: String,
    },
    /// Turn sending on again (also after the machine was removed on the server)
    On,
    /// Stop sending; what was sent stays until you remove the machine on the AI usage page
    Off,
    /// Send now
    Sync(MachineSyncArgs),
}

#[derive(Args)]
pub struct MachineSyncArgs {
    #[arg(long, hide = true)]
    pub auto: bool,
    /// How many local days to send (default 30; at most 120)
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(i64).range(1..=120))]
    pub days: Option<i64>,
    #[arg(long, hide = true, value_name = "PATH")]
    pub limit_hit_file: Option<PathBuf>,
}

#[derive(Args)]
pub struct TaskArgs {
    /// Task reference (TM-512 or #8974)
    #[arg(value_name = "REF")]
    pub reference: String,
    /// Show every agent, not only the top level
    #[arg(long)]
    pub tree: bool,
    /// How many days back to look for the task's work (at most 90, the kept history)
    #[arg(long, value_name = "N", default_value_t = 30, value_parser = clap::value_parser!(i64).range(1..=90))]
    pub days: i64,
    /// Do not scan the logs first
    #[arg(long)]
    pub no_scan: bool,
}

#[derive(Args)]
#[command(
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true,
    long_about = "Upload one summary per task (cost, tokens, time, the agent tree, tool and skill names; never prompts, replies, paths or arguments) so the members of the task's workspace can see it.\n\nNothing is uploaded until two locks are open: `tmgr usage sync on` (typed consent in a terminal) and the Agent usage sync setting in TMGR Settings -> Agent work. Uploads happen when you run `tmgr usage sync`, or after each agent run only if you also confirmed `tmgr usage sync auto on` (off by default; `tmgr usage sync auto off` or `tmgr usage sync off` stops it). Use --dry-run to see exactly what would be sent. Local workspaces are never uploaded."
)]
pub struct SyncArgs {
    #[command(subcommand)]
    pub command: Option<SyncCommand>,
    #[command(flatten)]
    pub run: SyncRunArgs,
}

#[derive(Args)]
pub struct SyncRunArgs {
    /// Only this task (TM-512 or #8974)
    #[arg(long, value_name = "REF")]
    pub task: Option<String>,
    /// How many days back to read (at most 90, the kept history)
    #[arg(long, value_name = "N", default_value_t = 30, value_parser = clap::value_parser!(i64).range(1..=90))]
    pub days: i64,
    /// Print what would be sent and send nothing (works without consent)
    #[arg(long)]
    pub dry_run: bool,
    /// Send even when the local usage is smaller than what was uploaded before
    #[arg(long, requires = "task")]
    pub force: bool,
    /// Do not scan the logs first
    #[arg(long)]
    pub no_scan: bool,
    #[arg(long, hide = true, requires = "task_id", conflicts_with_all = ["task", "dry_run", "force"])]
    pub auto: bool,
    #[arg(long, hide = true, value_name = "ID", requires = "auto")]
    pub task_id: Option<u64>,
}

#[derive(Subcommand)]
pub enum SyncCommand {
    /// Turn uploading on: shows who can see the data and a real sample, then asks you to type yes (terminal only)
    On {
        /// Also turn on automatic uploads after each agent run, without asking
        #[arg(long)]
        yes_auto: bool,
    },
    /// Upload automatically after each agent run: on, off or status
    Auto {
        #[command(subcommand)]
        command: AutoCommand,
    },
    /// Turn uploading off; earlier uploads stay until the server setting is turned off or you run `forget`
    #[command(
        long_about = "Turn uploading off. Uploads made earlier stay on the server until the Agent usage sync setting is turned off (that deletes them) or you run `tmgr usage sync forget`.\n\nRun `tmgr usage sync forget` before `tmgr usage reset`: reset clears the local upload history but keeps this install's source id, so afterwards a smaller upload could replace the fuller one on the server."
    )]
    Off,
    /// Whether uploading is on, and the result of the last run
    Status,
    /// Delete what you uploaded from the server (all tasks, or one with --task)
    #[command(
        long_about = "Delete what you uploaded from the server: everything with no flags, one task with --task. Needs a typed confirmation in a terminal or --yes.\n\nRun `tmgr usage sync forget` before `tmgr usage reset`: reset clears the local upload history but keeps this install's source id, so afterwards a smaller upload could replace the fuller one on the server."
    )]
    Forget {
        /// Only this task (TM-512 or #8974)
        #[arg(long, value_name = "REF")]
        task: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum AutoCommand {
    /// Turn automatic uploads on: shows exactly what is sent, then asks for a separate confirmation
    On {
        /// Confirm without a prompt (required when there is no terminal)
        #[arg(long)]
        yes_auto: bool,
    },
    /// Turn automatic uploads off (`tmgr usage sync` still works by hand)
    Off,
    /// Whether automatic uploads are on
    Status,
}

#[derive(Subcommand, Clone, Copy)]
pub enum ConsentCommand {
    /// Show the current choice (default)
    Status,
    /// Allow reading the logs on this device
    Allow,
    /// Stop reading the logs on this device, the runner's too (stored data and saved runner questions stay; `tmgr usage reset` deletes them)
    Deny,
    /// Opt in to reading Antigravity CLI (agy) transcripts for Manager chat
    AgyAllow,
    /// Stop reading Antigravity CLI (agy) transcripts for Manager chat
    AgyDeny,
    /// Opt in to reading OpenCode transcripts for Manager chat
    OpencodeAllow,
    /// Stop reading OpenCode transcripts for Manager chat
    OpencodeDeny,
}

#[derive(Subcommand)]
pub enum AccountsCommand {
    /// List accounts
    List,
    /// Add a log root as a named account
    Add {
        #[arg(long, value_enum)]
        tool: ToolArg,
        /// The tool's config directory (the one holding projects/ or sessions/)
        #[arg(long, value_name = "DIR", value_parser = crate::paths::PathArg)]
        root: PathBuf,
        #[arg(long, value_name = "LABEL")]
        label: String,
    },
    /// Remove an account you added (its stored usage stays)
    Remove { label: String },
}

#[derive(Subcommand)]
pub enum PricingCommand {
    /// Show the price source and, with --model, matching prices
    Show {
        /// Only models containing this text
        #[arg(long, value_name = "TEXT")]
        model: Option<String>,
    },
    /// Download the public LiteLLM price list and re-price stored events
    Update {
        /// Do not download: go back to the bundled snapshot
        #[arg(long)]
        offline: bool,
        #[arg(long, hide = true, value_name = "URL")]
        url: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum StatuslineCommand {
    /// Print the settings.json change; with --install write it after a terminal confirmation
    Install(StatuslineInstallArgs),
    /// Restore the previous statusLine command
    Uninstall(StatuslineAccountArgs),
}

#[derive(Args)]
pub struct StatuslineInstallArgs {
    #[command(flatten)]
    pub account: StatuslineAccountArgs,
    /// Edit settings.json (shows the diff, writes a backup, never accepts --yes)
    #[arg(long)]
    pub install: bool,
}

#[derive(Args)]
pub struct StatuslineAccountArgs {
    /// Claude account label (default: claude)
    #[arg(long, value_name = "LABEL")]
    pub account: Option<String>,
}

#[derive(Args)]
pub struct StatuslineHookArgs {
    /// Command to run with the same stdin; its stdout is printed
    #[arg(long, value_name = "CMD")]
    pub chain: Option<String>,
}
