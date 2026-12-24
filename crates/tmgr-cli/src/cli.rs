use crate::cli_agent::{AgentCommand, AlarmArgs, AskArgs, HookCmd, NotifyArgs, ProposeCmd};
use crate::cli_link::{LinkCommand, WorkerArgs};
use crate::cli_usage::UsageArgs;
use clap::{Args, Parser, Subcommand};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Parser)]
#[command(name = "tmgr", version = VERSION, about = "TMGR command line tool")]
pub struct Cli {
    /// Machine-readable output (schema tmgr.v1)
    #[arg(long, global = true)]
    pub json: bool,
    /// Workspace code, or local:<code> for a desktop workspace (default: `tmgr ws use`)
    #[arg(
        long,
        global = true,
        value_name = "CODE",
        long_help = "Workspace code (default: `tmgr ws use`).\n\nlocal:<code> selects a local workspace of the desktop app (~/.tmgr.dev/workspaces/<code>, or $TMGR_LOCAL_ROOT): no login and no network. When the desktop is signed in to an account, the CLI acts as that user, using the id the desktop writes to ~/.tmgr.dev/cloud-identity.json; `tmgr config set local_user_id <id>` overrides it. Otherwise it acts as the desktop's local account (id -1, name from ~/.tmgr.dev/profile.json). Agent runs can only be updated by the user who started them, and only personas of that user or of the local account can be assigned."
    )]
    pub ws: Option<String>,
    /// Never use colours
    #[arg(long, global = true)]
    pub no_color: bool,
    /// Print only what was asked for
    #[arg(short, long, global = true)]
    pub quiet: bool,
    /// Accept non-privileged confirmations without asking
    #[arg(short = 'y', long, global = true)]
    pub yes: bool,
    /// Log requests (never tokens) to stderr
    #[arg(short, long, global = true)]
    pub verbose: bool,
    /// API server
    #[arg(long, global = true, env = "TMGR_SERVER", value_name = "URL")]
    pub server: Option<String>,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    #[cfg(feature = "runner")]
    #[command(flatten)]
    Runner(crate::cmd::runner::RunnerCommands),
    /// Pair this runner with the chat relay
    #[cfg(feature = "runner")]
    Chat {
        #[command(subcommand)]
        command: crate::cmd::chat::ChatCommand,
    },
    /// Read, write, list and roll back versioned Manager Chat artifacts
    #[cfg(feature = "runner")]
    Artifact {
        #[command(subcommand)]
        command: crate::cmd::artifact::ArtifactCommand,
    },
    /// Pair this terminal's `tmgr attach` as a chat device, to write into sessions of other machines
    #[cfg(feature = "runner")]
    Device {
        #[command(subcommand)]
        command: crate::cmd::runner::DeviceCmd,
    },
    /// Time you spent in `tmgr attach`: totals, idle cap and sending to tasks
    #[cfg(feature = "runner")]
    Time(crate::cmd::time::TimeArgs),
    /// Unanswered questions the agents asked in `tmgr attach` sessions
    #[cfg(feature = "runner")]
    Questions(crate::cmd::questions::QuestionsArgs),
    /// Saved states of an agent session's working folder: list, diff and restore
    #[cfg(feature = "runner")]
    Checkpoints(crate::cmd::runner::checkpoints::CheckpointsArgs),
    /// Call a runner method directly: list, describe and call
    #[cfg(feature = "runner")]
    Api(crate::cmd::api::ApiArgs),
    /// Print version, commit and build target
    Version,
    /// Sign in with a device code
    Login(LoginArgs),
    /// Sign out and delete the local token
    Logout,
    /// Show who is signed in
    Whoami,
    /// Account commands (login, logout, status)
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },
    /// List and select workspaces
    Ws {
        #[command(subcommand)]
        command: Option<WsCommand>,
    },
    /// Active task and today's time (what plain `tmgr` prints outside a terminal)
    Status,
    /// Show and list tasks
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },
    /// Create a task (`-` reads title and description from stdin)
    Add(AddArgs),
    /// Read and write the config file
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Start a task: branch, status and timer
    Start(StartArgs),
    /// Stop the running timer
    Stop,
    /// Stop the running timer and start another task
    Switch(StartArgs),
    /// Finish a task: stop the timer, move to review, link the PR
    Done(DoneArgs),
    /// Map task projects to local repositories
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Git integration (commit hook)
    Git {
        #[command(subcommand)]
        command: GitCommand,
    },
    /// Print the prompt segment (reads only the local state file)
    Prompt(PromptArgs),
    /// Print a shell, tmux, starship or Claude Code snippet
    Init(InitArgs),
    /// Status line output for other tools
    Statusline {
        #[arg(value_enum)]
        target: StatuslineTarget,
    },
    /// Agent work runs of the workspace (`--follow` keeps polling)
    Log(LogArgs),
    /// Tracked time, agent time and routines for a day
    Today(TodayArgs),
    /// Daily routines
    Routine {
        #[command(subcommand)]
        command: RoutineCommand,
    },
    /// Write a note in $VISUAL / $EDITOR and save it as a page
    Note(NoteArgs),
    /// Sync pages with Markdown files
    Page {
        #[command(subcommand)]
        command: PageCommand,
    },
    /// Shared skills library and attaching skills to personas
    Skills {
        #[command(subcommand)]
        command: SkillsCommand,
    },
    /// Agent work runs (start, update, finish)
    Agent {
        #[command(subcommand)]
        command: AgentCommand,
    },
    /// Hooks for Claude Code and Codex, and their installation
    Hook {
        #[command(subcommand)]
        command: HookCmd,
    },
    /// Ask the owner a question in the TMGR desktop Decisions inbox
    Ask(Box<AskArgs>),
    /// Propose a write action (comment, task, PR, tag) for the owner to approve
    #[command(after_long_help = crate::cli_agent::PROPOSE_HELP)]
    Propose {
        #[command(subcommand)]
        command: ProposeCmd,
    },
    /// Look up answers already given in the Decisions inbox
    Decisions {
        #[command(subcommand)]
        command: crate::cmd::decisions::DecisionsCommand,
    },
    /// Manage draft replies in the TMGR Desktop Outbox
    #[cfg(unix)]
    Outbox {
        #[command(subcommand)]
        command: crate::cmd::outbox::OutboxCommand,
    },
    /// Send and read encrypted one-time secrets (never passed as CLI arguments)
    Secret {
        #[command(subcommand)]
        command: crate::cmd::secret::SecretCommand,
    },
    /// Transcribe an audio or video file locally (via TMGR Desktop STT or TMGR_STT_URL)
    Transcribe(crate::cmd::transcribe::TranscribeArgs),
    /// Send a push notification to your phone
    Notify(NotifyArgs),
    /// Raise a phone alarm (push, then a voice call), or check one
    Alarm(AlarmArgs),
    /// Run the MCP server over stdio (notify_user, alarm, alarm_status, find_answers, ask_owner, get_answer, reply_owner, withdraw_card, withdraw_cards, set_card_priority, list_agents, tmgr_cli)
    Mcp,
    /// Leader and follower links over SSH (experimental)
    #[command(hide = true)]
    Link {
        #[command(subcommand)]
        command: LinkCommand,
    },
    /// Auto-run queue for local workspaces (experimental)
    #[cfg(feature = "runner")]
    Queue {
        #[command(subcommand)]
        command: crate::cmd::queue::QueueCommand,
    },
    /// Work through a workspace's backlog with agent teams: one list, one typed confirmation
    #[cfg(feature = "runner")]
    Autopilot(Box<crate::cmd::autopilot::AutopilotArgs>),
    /// Forced command for a follower, started by sshd only (experimental)
    #[command(hide = true)]
    Worker(WorkerArgs),
    #[command(
        about = "How task references are written",
        long_about = REFS_HELP,
        after_help = ""
    )]
    Refs,
    /// Full-screen kanban board of the workspace
    Board(BoardArgs),
    /// Interactive menu: pick a command, fill its options, run it (also: `tmgr` in a terminal)
    Ui,
    /// Local AI tool usage: cost, tokens, tasks and rate limits
    Usage(UsageArgs),
    /// Update tmgr to the newest signed release
    #[command(name = "self-update")]
    SelfUpdate(SelfUpdateArgs),
    /// Set up this computer for tmgr
    Setup {
        #[command(subcommand)]
        command: SetupCommand,
    },
}

#[derive(Subcommand)]
pub enum SetupCommand {
    /// Let programs in your terminal write to the clipboard (OSC 52), so copying in `tmgr attach` over SSH works
    Terminal(SetupTerminalArgs),
}

#[derive(Args)]
pub struct SetupTerminalArgs {
    /// Only report what would change
    #[arg(long)]
    pub check: bool,
}

#[derive(Args)]
pub struct BoardArgs {
    /// Project (category) code
    #[arg(short, long, value_name = "CODE")]
    pub project: Option<String>,
    /// Only tasks assigned to you
    #[arg(long)]
    pub mine: bool,
    /// ASCII glyphs and borders only
    #[arg(long)]
    pub ascii: bool,
}

#[derive(Args)]
pub struct SelfUpdateArgs {
    /// Only report whether an update is available
    #[arg(long)]
    pub check: bool,
    /// Release channel
    #[arg(long, value_enum, default_value_t = UpdateChannel::Stable)]
    pub channel: UpdateChannel,
    /// Allow installing an older version (needs a terminal)
    #[arg(long)]
    pub allow_downgrade: bool,
    /// Do not restart a running runner after updating
    #[arg(long)]
    pub no_restart: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum UpdateChannel {
    Stable,
    Beta,
}

pub const REFS_HELP: &str = "Task references

  TM-512   category code and number, as shown in the task title (needs --ws or a default workspace)
  #8974    global task id
  8974     same as #8974 (a bare number is the global task id)

Grammar: ^[A-Z][A-Z0-9]{0,9}-[0-9]{1,7}$ for keys, ^#?[0-9]{1,9}$ for ids.
Anything else is rejected with exit code 2 before any request is made.";

#[derive(Subcommand)]
pub enum AuthCommand {
    /// Sign in with a device code
    Login(LoginArgs),
    /// Sign out and delete the local token
    Logout,
    /// Show who is signed in
    Status,
}

#[derive(Args)]
pub struct LoginArgs {
    /// Comma-separated scopes to request
    #[arg(long, value_name = "LIST")]
    pub scopes: Option<String>,
    /// Read an existing token from stdin instead of the device flow
    #[arg(long)]
    pub with_token: bool,
    /// Name shown on the approval page (never the machine hostname)
    #[arg(long, default_value = "tmgr cli", value_name = "TEXT")]
    pub label: String,
    /// Do not try to open a browser
    #[arg(long)]
    pub no_browser: bool,
}

#[derive(Subcommand)]
pub enum WsCommand {
    /// List workspaces
    List,
    /// Make a workspace the default
    Use {
        /// Workspace code (asked for in a terminal when omitted)
        code: Option<String>,
    },
    /// Create a cloud workspace
    Create {
        /// Workspace name (1 to 255 characters)
        name: String,
        /// Workspace code (letters, digits, - and _); the server picks one when omitted
        #[arg(long)]
        code: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum TaskCommand {
    /// Show one task
    Show {
        /// TM-512, #8974 or 8974 (see `tmgr help refs`)
        reference: String,
        /// Number of latest comments to show
        #[arg(long, default_value_t = 5, value_name = "N")]
        comments: usize,
        /// Maximum description size, e.g. 64k
        #[arg(long, default_value = "64k", value_name = "SIZE")]
        max_desc: String,
    },
    /// Let agents run on a local task: show its full text and confirm it (terminal only)
    Confirm {
        /// TM-512, #8974 or 8974 (see `tmgr help refs`)
        reference: String,
    },
    /// List tasks
    List {
        /// Project (category) code
        #[arg(short, long, value_name = "CODE")]
        project: Option<String>,
        /// default, active, completed, hidden or archived
        #[arg(long, value_name = "TYPE")]
        status_type: Option<String>,
        #[arg(long, default_value_t = 50, value_name = "N")]
        limit: usize,
        /// Value of next_cursor from the previous page
        #[arg(long, value_name = "C")]
        cursor: Option<String>,
    },
}

#[derive(Args)]
pub struct AddArgs {
    /// Task title, or `-` to read it from stdin (first line title, rest description)
    pub title: String,
    /// Project (category) code
    #[arg(short, long, value_name = "CODE")]
    pub project: Option<String>,
    /// Status name (default: the workspace's default status)
    #[arg(short, long, value_name = "NAME")]
    pub status: Option<String>,
    /// Inline description text
    #[arg(long, value_name = "TEXT", conflicts_with = "desc_file")]
    pub desc: Option<String>,
    /// Read the description from a file (up to 64 KiB)
    #[arg(long, value_name = "FILE", value_parser = crate::paths::PathArg)]
    pub desc_file: Option<std::path::PathBuf>,
    /// Create a daily routine instead of a regular task
    #[arg(long)]
    pub routine: bool,
    /// Recurrence frequency (requires --routine)
    #[arg(long, value_enum)]
    pub repeat: Option<RoutineRepeat>,
    /// Recurrence interval, e.g. 2 for every 2 days/weeks (requires --routine --repeat)
    #[arg(long, value_name = "N")]
    pub interval: Option<u32>,
    /// Day(s) for recurrence: mon,wed,fri for weekly or 1..31 for monthly/yearly (requires --routine --repeat)
    #[arg(long, value_name = "SPEC")]
    pub day: Option<String>,
    /// Month number 1..12 for yearly recurrence (requires --routine --repeat yearly)
    #[arg(long, value_name = "1-12")]
    pub month: Option<u32>,
    /// Scheduled time, HH:MM (requires --routine)
    #[arg(long, value_name = "HH:MM")]
    pub time: Option<String>,
    /// Reminder lead time before scheduled time, e.g. 15, 15m, 1h (requires --routine --repeat)
    #[arg(long, value_name = "DURATION")]
    pub remind: Option<String>,
    /// Initial scheduled date, YYYY-MM-DD (requires --routine)
    #[arg(long, value_name = "DATE")]
    pub date: Option<String>,
    /// Pattern start date, YYYY-MM-DD (requires --routine --repeat)
    #[arg(long, value_name = "DATE")]
    pub start: Option<String>,
    /// Pattern end date, YYYY-MM-DD (requires --routine --repeat)
    #[arg(long, value_name = "DATE")]
    pub end: Option<String>,
    /// Expected duration in minutes (requires --routine)
    #[arg(long, value_name = "MIN")]
    pub duration: Option<u32>,
    /// Priority: high, medium or low
    #[arg(long, value_name = "LEVEL")]
    pub priority: Option<String>,
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Print all settings
    List,
    /// Print one setting
    Get { key: String },
    /// Change one setting
    Set { key: String, value: String },
    /// Print the config file path
    Path,
}

#[derive(Args)]
pub struct StartArgs {
    /// TM-512, #8974 or 8974 (see `tmgr help refs`)
    pub reference: String,
    /// Branch name (default: from branch_template)
    #[arg(long, value_name = "NAME", conflicts_with = "no_branch")]
    pub branch: Option<String>,
    /// Do not create or switch a branch
    #[arg(long)]
    pub no_branch: bool,
    /// Create the branch from this base (default: the current HEAD)
    #[arg(long, value_name = "BASE")]
    pub from: Option<String>,
    /// Do not start the timer
    #[arg(long)]
    pub no_timer: bool,
    /// Move the task to this status instead of the first active one
    #[arg(long, value_name = "NAME")]
    pub status: Option<String>,
    /// Stash uncommitted changes (git stash push -u) instead of refusing
    #[arg(long)]
    pub stash: bool,
}

#[derive(Args)]
pub struct DoneArgs {
    /// Task reference (default: the active task)
    pub reference: Option<String>,
    /// Move the task to this status instead of the review status
    #[arg(long, value_name = "NAME")]
    pub status: Option<String>,
    /// Do not look for a pull request
    #[arg(long)]
    pub no_pr: bool,
    /// Text of the comment (the PR link is appended)
    #[arg(long, value_name = "TEXT")]
    pub comment: Option<String>,
    /// Continue although the working tree has uncommitted changes
    #[arg(long)]
    pub force: bool,
}

#[derive(Subcommand)]
pub enum ProjectCommand {
    /// Map a project code to a local repository
    Map {
        code: String,
        #[arg(value_parser = crate::paths::PathArg)]
        path: std::path::PathBuf,
    },
    /// Remove a mapping
    Unmap { code: String },
    /// List mappings
    List,
}

#[derive(Subcommand)]
pub enum GitCommand {
    /// Run a git hook (called by the installed hook script)
    Hook {
        #[command(subcommand)]
        command: HookCommand,
    },
    /// Install the commit-msg hook
    InstallHooks {
        /// Install for every repository (core.hooksPath in the global git config)
        #[arg(long)]
        global: bool,
    },
}

#[derive(Subcommand)]
pub enum HookCommand {
    /// Append a Refs trailer for the task of the current branch
    CommitMsg { file: std::path::PathBuf },
}

#[derive(Args)]
pub struct PromptArgs {
    /// plain, zsh, bash, fish, starship, tmux or claude
    #[arg(long, default_value = "plain", value_name = "FORMAT")]
    pub format: String,
}

#[derive(Clone, Copy, clap::ValueEnum, PartialEq, Eq)]
pub enum InitTarget {
    Zsh,
    Bash,
    Fish,
    Starship,
    Tmux,
    Claude,
}

#[derive(Args)]
pub struct InitArgs {
    #[arg(value_enum)]
    pub target: InitTarget,
    /// Add the snippet to the config file (shows a diff, asks, writes a backup)
    #[arg(long, conflicts_with = "uninstall")]
    pub install: bool,
    /// Remove the snippet added by --install
    #[arg(long)]
    pub uninstall: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum StatuslineTarget {
    Claude,
}

#[derive(Args)]
pub struct LogArgs {
    /// Keep polling every 5 seconds (NDJSON events with --json), Ctrl-C to stop
    #[arg(long)]
    pub follow: bool,
    /// Only runs of this task (TM-512 or #8974)
    #[arg(long, value_name = "REF")]
    pub task: Option<String>,
    /// Only runs from the last period, e.g. 30m, 2h, 1d
    #[arg(long, value_name = "PERIOD")]
    pub since: Option<String>,
    /// Only runs of this agent, e.g. claude-code
    #[arg(long, value_name = "NAME")]
    pub agent: Option<String>,
    #[arg(long, default_value_t = 20, value_name = "N")]
    pub limit: u32,
    /// Value of next_cursor from the previous page
    #[arg(long, value_name = "C", conflicts_with = "follow")]
    pub cursor: Option<String>,
}

#[derive(Args)]
pub struct TodayArgs {
    /// Day to show, YYYY-MM-DD (default: today)
    #[arg(long, value_name = "DATE", conflicts_with = "yesterday")]
    pub date: Option<String>,
    #[arg(long)]
    pub yesterday: bool,
    /// Count only agent runs started by you (tracked time is always yours)
    #[arg(long)]
    pub mine: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum RoutineRepeat {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum RoutineUpdateRepeat {
    Daily,
    Weekly,
    Monthly,
    Yearly,
    None,
}

#[derive(Args)]
pub struct RoutineAddArgs {
    /// Routine title, or `-` to read it from stdin (first line title, rest description)
    pub title: String,
    /// Recurrence frequency
    #[arg(long, value_enum)]
    pub repeat: Option<RoutineRepeat>,
    /// Recurrence interval, e.g. 2 for every 2 days/weeks (requires --repeat)
    #[arg(long, value_name = "N")]
    pub interval: Option<u32>,
    /// Day(s) for recurrence: mon,wed,fri for weekly or 1..31 for monthly/yearly
    #[arg(long, value_name = "SPEC")]
    pub day: Option<String>,
    /// Month number 1..12 for yearly recurrence
    #[arg(long, value_name = "1-12")]
    pub month: Option<u32>,
    /// Scheduled time, HH:MM
    #[arg(long, value_name = "HH:MM")]
    pub time: Option<String>,
    /// Reminder lead time before scheduled time, e.g. 15, 15m, 1h (requires --repeat)
    #[arg(long, value_name = "DURATION")]
    pub remind: Option<String>,
    /// Initial scheduled date, YYYY-MM-DD
    #[arg(long, value_name = "DATE")]
    pub date: Option<String>,
    /// Pattern start date, YYYY-MM-DD (requires --repeat)
    #[arg(long, value_name = "DATE")]
    pub start: Option<String>,
    /// Pattern end date, YYYY-MM-DD (requires --repeat)
    #[arg(long, value_name = "DATE")]
    pub end: Option<String>,
    /// Expected duration in minutes
    #[arg(long, value_name = "MIN")]
    pub duration: Option<u32>,
    /// Priority: high, medium or low
    #[arg(long, value_name = "LEVEL")]
    pub priority: Option<String>,
    /// Inline description text
    #[arg(long, value_name = "TEXT", conflicts_with = "desc_file")]
    pub desc: Option<String>,
    /// Read the description from a file (up to 64 KiB)
    #[arg(long, value_name = "FILE", value_parser = crate::paths::PathArg)]
    pub desc_file: Option<std::path::PathBuf>,
}

#[derive(Args)]
pub struct RoutineUpdateArgs {
    /// Routine task ID
    pub id: String,
    /// New title
    #[arg(long, value_name = "TEXT")]
    pub title: Option<String>,
    /// Inline description text
    #[arg(long, value_name = "TEXT", conflicts_with = "desc_file")]
    pub desc: Option<String>,
    /// Read the description from a file (up to 64 KiB)
    #[arg(long, value_name = "FILE", value_parser = crate::paths::PathArg)]
    pub desc_file: Option<std::path::PathBuf>,
    /// Routine category: work, health, learn, home, social or none
    #[arg(long, value_name = "CAT")]
    pub category: Option<String>,
    /// Priority: high, medium or low
    #[arg(long, value_name = "LEVEL")]
    pub priority: Option<String>,
    /// Recurrence frequency, or `none` to remove recurrence
    #[arg(long, value_enum)]
    pub repeat: Option<RoutineUpdateRepeat>,
    /// Recurrence interval (>= 1)
    #[arg(long, value_name = "N")]
    pub interval: Option<u32>,
    /// Day(s) for recurrence: mon,wed,fri for weekly or 1..31 for monthly/yearly
    #[arg(long, value_name = "SPEC")]
    pub day: Option<String>,
    /// Month number 1..12 for yearly recurrence
    #[arg(long, value_name = "1-12")]
    pub month: Option<u32>,
    /// Scheduled time, HH:MM
    #[arg(long, value_name = "HH:MM")]
    pub time: Option<String>,
    /// Reminder lead time before scheduled time, e.g. 15, 15m, 1h
    #[arg(long, value_name = "DURATION")]
    pub remind: Option<String>,
    /// Scheduled date for an instance, YYYY-MM-DD
    #[arg(long, value_name = "DATE")]
    pub date: Option<String>,
    /// Pattern start date, YYYY-MM-DD
    #[arg(long, value_name = "DATE")]
    pub start: Option<String>,
    /// Pattern end date, YYYY-MM-DD
    #[arg(long, value_name = "DATE")]
    pub end: Option<String>,
    /// Expected duration in minutes
    #[arg(long, value_name = "MIN")]
    pub duration: Option<u32>,
}

#[derive(Subcommand)]
pub enum RoutineCommand {
    /// List routines due on a day
    List {
        /// Day to show, YYYY-MM-DD (default: today)
        #[arg(long, value_name = "DATE")]
        date: Option<String>,
    },
    /// Create a routine (`-` reads title and description from stdin)
    #[command(visible_alias = "create")]
    Add(RoutineAddArgs),
    /// Show a routine task
    Show {
        /// Routine task ID
        id: String,
    },
    /// Update a routine task or its recurrence pattern
    Update(RoutineUpdateArgs),
    /// Delete a routine task permanently
    #[command(visible_alias = "delete")]
    Rm {
        /// Routine task ID
        id: String,
    },
    /// Mark a routine done (ID as shown by `routine list`)
    Done {
        id: String,
        /// Day of the routine instance, YYYY-MM-DD (default: today)
        #[arg(long, value_name = "DATE")]
        date: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum SkillsCommand {
    /// List the skills of your library and the personas they are attached to
    List,
    /// Show one library skill with its Markdown
    Show {
        /// Skill slug
        slug: String,
    },
    /// Create or update a library skill from a Markdown file with front matter
    Put {
        /// Skill slug (must match `slug:` in the front matter)
        slug: String,
        /// Markdown file, or `-` for stdin
        #[arg(long, value_name = "FILE", value_parser = crate::paths::PathArg)]
        file: std::path::PathBuf,
    },
    /// Delete a library skill; it is detached from every persona
    Delete {
        /// Skill slug
        slug: String,
    },
    /// Attach a library skill to a persona
    Attach {
        /// Persona id (UUID)
        persona: String,
        /// Skill slug
        slug: String,
    },
    /// Detach a library skill from a persona
    Detach {
        /// Persona id (UUID)
        persona: String,
        /// Skill slug
        slug: String,
    },
}

#[derive(Args)]
pub struct NoteArgs {
    /// Page title (default: the first heading of the note)
    #[arg(conflicts_with = "title_flag")]
    pub title: Option<String>,
    /// Page title
    #[arg(long = "title", value_name = "TEXT")]
    pub title_flag: Option<String>,
    /// Link the page to this task
    #[arg(long, value_name = "REF")]
    pub task: Option<String>,
    /// Parent page id
    #[arg(long, value_name = "ID")]
    pub parent: Option<String>,
}

#[derive(Subcommand)]
pub enum PageCommand {
    /// Write pages of the workspace as Markdown files into a directory
    Pull {
        #[arg(value_parser = crate::paths::PathArg)]
        dir: std::path::PathBuf,
        /// Only this page and its children
        #[arg(long, value_name = "PAGE_ID", conflicts_with = "all")]
        tree: Option<u64>,
        /// Every page of the workspace (default)
        #[arg(long)]
        all: bool,
        /// Overwrite files with local changes
        #[arg(long)]
        force: bool,
    },
    /// Upload changed files (default: the current directory)
    Push {
        #[arg(value_parser = crate::paths::PathArg)]
        files: Vec<std::path::PathBuf>,
    },
    /// Show which files changed locally or remotely
    Status {
        #[arg(value_parser = crate::paths::PathArg)]
        dir: Option<std::path::PathBuf>,
    },
}
