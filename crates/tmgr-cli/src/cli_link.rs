use clap::{Args, Subcommand};

#[derive(Subcommand)]
pub enum LinkCommand {
    /// Create this machine's link identity (leader side, interactive)
    Init(InitArgs),
    /// Pin a follower's SSH host key and add it (leader side, interactive)
    Add(AddArgs),
    /// Trust a leader's public key on this machine (follower side, interactive)
    Trust(TrustArgs),
    /// Leaders of this machine, followers of this machine, and the own identity
    List,
    /// Show or change what a leader may do (widening needs a terminal)
    Scope(ScopeArgs),
    /// Remove a leader's access immediately (always allowed)
    Revoke(RevokeArgs),
    /// Forget a follower (leader side)
    Remove { name: String },
    /// Connect to a follower and run the handshake
    Test { name: String },
    /// Remote shell on a follower, framed on stdin and stdout (used by the desktop app)
    Shell(ShellArgs),
    /// Enrol a follower machine into the manager chat; the join code is read from stdin
    ChatEnroll(ChatEnrollArgs),
    /// Show the local link audit log, or verify its hash chain
    Audit(AuditArgs),
    /// The follower PIN that gates remote bypass and no-sandbox starts (local, interactive)
    #[command(subcommand)]
    Pin(PinCommand),
}

#[derive(Subcommand)]
pub enum PinCommand {
    /// Set or replace the follower PIN (asked twice, input hidden, at least 12 characters)
    Set,
    /// Clear the wrong-try counter and unlock the PIN (needs a terminal)
    Reset,
    /// Show whether a PIN is set and whether it is locked (never the PIN)
    Status,
}

#[derive(Args)]
pub struct ChatEnrollArgs {
    /// Link name of the follower
    pub follower: String,
    #[arg(hide = true, value_parser = reject_argv_code)]
    pub code: Option<String>,
}

fn reject_argv_code(_: &str) -> Result<String, String> {
    Err("a join code must not be passed as an argument; pipe it in on stdin".into())
}

#[derive(Args)]
pub struct InitArgs {
    /// Replace an existing identity; every follower must then trust the new key
    #[arg(long)]
    pub rotate: bool,
}

#[derive(Args)]
pub struct AddArgs {
    /// Link name: a-z, 0-9 and -, at most 32
    pub name: String,
    /// user@host of the follower
    #[arg(long, value_name = "USER@HOST")]
    pub ssh: String,
    #[arg(long, default_value_t = 22, value_name = "N")]
    pub port: u32,
    /// Reach the follower through another pinned link (its sshd must allow forwarding to the follower)
    #[arg(long, value_name = "LINK")]
    pub jump: Option<String>,
}

#[derive(Args)]
pub struct TrustArgs {
    /// The leader's public key: ssh-ed25519 <base64> [comment]
    #[arg(required = true, num_args = 1..=3, value_name = "PUBKEY")]
    pub pubkey: Vec<String>,
    #[arg(long = "as", required = true, value_parser = ["leader"], value_name = "ROLE")]
    pub role: String,
    #[arg(long, required = true, value_name = "NAME")]
    pub name: String,
    /// Existing absolute directories the leader may run in
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "DIR")]
    pub repos: Vec<String>,
    /// Agents the leader may start, e.g. claude-code,codex,opencode,agy,cursor-agent,aider or `all`
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "AGENT")]
    pub agents: Vec<String>,
    /// Models the leader may ask for (default: any)
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "MODEL")]
    pub models: Vec<String>,
    /// Concurrent runs the leader may have (default 1)
    #[arg(long, value_name = "N")]
    pub max: Option<u32>,
    /// Only accept connections from these CIDRs
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "CIDR")]
    pub from: Vec<String>,
    /// Let the leader type into attached runs (default: view only)
    #[arg(long)]
    pub allow_attach_input: bool,
    /// Enrol the key as a jump host key: it may only forward to these HOST:PORT (at most 4)
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "HOST:PORT")]
    pub as_jump_for: Vec<String>,
    /// Do not let the leader enrol this machine into the manager chat (default: allowed)
    #[arg(long)]
    pub no_chat_enroll: bool,
}

#[derive(Args)]
pub struct ScopeArgs {
    pub name: String,
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "DIR")]
    pub repos: Option<Vec<String>>,
    /// Agents the leader may start, e.g. claude-code,codex,opencode,agy,cursor-agent,aider or `all`
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "AGENT")]
    pub agents: Option<Vec<String>>,
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "MODEL")]
    pub models: Option<Vec<String>>,
    #[arg(long, value_name = "N")]
    pub max: Option<u32>,
    /// CIDRs, or `any` to accept every address
    #[arg(long, num_args = 1.., value_delimiter = ',', value_name = "CIDR")]
    pub from: Option<Vec<String>>,
    /// Let the leader type into attached runs (widening needs a terminal)
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    pub allow_attach_input: Option<bool>,
    /// on|off. Remote control: this leader can see, attach with input to, and halt ALL runner sessions on this machine, including ones you started locally. Only sessions started by the runner are controllable; a plain `claude` outside the runner is not. Turning it on needs a terminal and a typed confirmation; turning it off is always allowed
    #[arg(long, value_enum, value_name = "on|off")]
    pub remote_control: Option<Switch>,
    /// on|off. Extend remote control to sessions started with --no-sandbox or --mode bypass. Has no effect unless remote control is on. Turning it on needs a terminal and a typed confirmation; turning it off is always allowed
    #[arg(long, value_enum, value_name = "on|off")]
    pub include_bypass: Option<Switch>,
    /// on|off. Let this leader start sessions with --mode bypass: the agent runs every tool without asking. Needs remote control on and the follower PIN at each start. Turning it on needs a terminal and a typed confirmation; turning it off is always allowed
    #[arg(long, value_enum, value_name = "on|off")]
    pub allow_bypass: Option<Switch>,
    /// on|off. Let this leader start sessions with --no-sandbox: the agent gets full access to this machine's files, network and keychain-accessible data as your user. Needs remote control on and the follower PIN at each start. Turning it on needs a terminal and a typed confirmation; turning it off is always allowed
    #[arg(long, value_enum, value_name = "on|off")]
    pub allow_no_sandbox: Option<Switch>,
    /// Let this leader enrol this machine into the manager chat with a join code (widening needs a terminal)
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, num_args = 0..=1, default_missing_value = "true")]
    pub chat_enroll: Option<bool>,
    /// Let this leader open interactive shells on this machine as your user (needs a follower PIN, a terminal and typed confirmations; each new shell also needs the PIN)
    #[arg(long, conflicts_with = "deny_shell")]
    pub allow_shell: bool,
    /// Take the remote shell permission away and end this leader's live shells (always allowed)
    #[arg(long, conflicts_with = "allow_shell")]
    pub deny_shell: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Switch {
    On,
    Off,
}

impl Switch {
    pub fn is_on(self) -> bool {
        self == Switch::On
    }
}

#[derive(Args)]
pub struct RevokeArgs {
    pub name: String,
    /// Also stop the runs this leader started (default: they keep running)
    #[arg(long)]
    pub halt_runs: bool,
}

#[derive(Args)]
pub struct AuditArgs {
    /// Number of entries to show
    #[arg(long, default_value_t = 20, value_name = "N")]
    pub tail: usize,
    /// Check the hash chain instead of listing entries
    #[arg(long)]
    pub verify: bool,
}

#[derive(Args)]
pub struct ShellArgs {
    /// Link name of the follower
    pub name: String,
    /// Length-prefixed JSON frames on stdin and stdout
    #[arg(long, required = true)]
    pub stdio: bool,
}

#[derive(Args)]
pub struct WorkerArgs {
    /// Link name (the only accepted form is: tmgr worker --link NAME --enrollment ID)
    #[arg(long, value_name = "NAME")]
    pub link: String,
    #[arg(long, value_name = "ID")]
    pub enrollment: String,
}
