mod cli;
mod cli_agent;
mod cli_link;
mod cli_usage;
mod cmd;
mod ctx;
mod gitx;
mod interact;
#[cfg(feature = "runner")]
mod os_auth;
mod out;
mod paths;
mod runfinish;
mod usage;

use clap::error::ErrorKind;
use clap::Parser;
use cli::{AuthCommand, Cli, Command, GitCommand, HookCommand, VERSION};
use cli_agent::HookCmd;
use cli_link::LinkCommand;
use cli_usage::{UsageArgs, UsageCommand};
use ctx::Ctx;
use out::Output;
use serde_json::json;
use tmgr_core::error::{Error, Result};
use tmgr_core::VersionInfo;

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    #[cfg(feature = "runner")]
    if let Some(code) = cmd::runner::internal_entry() {
        return code;
    }
    #[cfg(feature = "runner")]
    let parsed = match cmd::runner::menu::entry() {
        cmd::runner::menu::Entry::Skip => Cli::try_parse(),
        cmd::runner::menu::Entry::Argv(argv) => Cli::try_parse_from(argv),
        cmd::runner::menu::Entry::Exit(code) => return code,
    };
    #[cfg(not(feature = "runner"))]
    let parsed = Cli::try_parse();
    let cli = match parsed {
        Ok(cli) => cli,
        Err(e) => return usage_exit(e),
    };
    if let Some(code) = cmd::ui::entry(&cli) {
        return code;
    }
    if let Some(code) = standalone(&cli) {
        return code;
    }
    let ctx = match Ctx::new(&cli) {
        Ok(ctx) => ctx,
        Err(e) => {
            return out::print_error(cli.json, cli.verbose, out::stderr_style(cli.no_color), &e)
        }
    };
    if let Some(code) = cmd::log::follow_entry(&ctx, &cli) {
        return code;
    }
    match dispatch(&ctx, &cli) {
        Ok(output) => out::emit(&ctx, output),
        Err(e) => out::print_error(ctx.json, ctx.verbose, ctx.err_style, &e),
    }
}

fn standalone(cli: &Cli) -> Option<i32> {
    match &cli.command {
        #[cfg(feature = "runner")]
        Some(Command::Runner(cmd::runner::RunnerCommands::Session {
            command: cmd::runner::SessionCmd::Read(c),
        })) => Some(cmd::session::run(c)),
        #[cfg(feature = "runner")]
        Some(Command::Runner(c)) => Some(cmd::runner::run(cli, c)),
        #[cfg(feature = "runner")]
        Some(Command::Device { command }) => Some(cmd::runner::run_device(cli, command)),
        #[cfg(feature = "runner")]
        Some(Command::Api(args)) => Some(cmd::api::run(args, cli.no_color)),
        Some(Command::Prompt(args)) => Some(cmd::prompt::prompt(args, cli.no_color)),
        Some(Command::Statusline { target }) => Some(cmd::prompt::statusline(*target)),
        Some(Command::Git {
            command:
                GitCommand::Hook {
                    command: HookCommand::CommitMsg { file },
                },
        }) => Some(cmd::githook::commit_msg(file)),
        Some(Command::Hook {
            command: HookCmd::Claude { event, .. },
        }) => Some(cmd::hook::claude(event, cli.server.clone())),
        Some(Command::Hook {
            command: HookCmd::Decisions { event, .. },
        }) => Some(cmd::hook::decisions(event)),
        Some(Command::Hook {
            command: HookCmd::Codex { args },
        }) => Some(cmd::hook::codex(args, cli.server.clone())),
        Some(Command::Usage(UsageArgs {
            command: Some(UsageCommand::StatuslineHook(args)),
            ..
        })) => Some(cmd::usage::statusline_hook(args)),
        Some(Command::Mcp) => Some(cmd::mcp::run(cli.server.clone(), cli.verbose)),
        Some(Command::Worker(_)) => Some(cmd::worker::run()),
        Some(Command::Link {
            command: LinkCommand::Shell(args),
        }) => Some(cmd::link_shell::run(args)),
        Some(Command::Transcribe(args)) => Some(cmd::transcribe::run(
            args,
            cli.json,
            cli.no_color,
            cli.verbose,
        )),
        _ => None,
    }
}

fn is_agent_hook_invocation() -> bool {
    let mut args = std::env::args().skip(1).filter(|a| !a.starts_with('-'));
    match args.next().as_deref() {
        Some("hook") => matches!(
            args.next().as_deref(),
            Some("claude" | "codex" | "decisions")
        ),
        Some("usage") => args.next().as_deref() == Some("statusline-hook"),
        _ => false,
    }
}

fn usage_exit(e: clap::Error) -> i32 {
    match e.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            let _ = e.print();
            0
        }
        _ if is_agent_hook_invocation() => 0,
        _ => {
            if e.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
                let _ = e.print();
                return 2;
            }
            let argv: Vec<String> = std::env::args().skip(1).collect();
            let json = argv.iter().any(|a| a == "--json");
            let no_color = argv.iter().any(|a| a == "--no-color");
            let err = usage::friendly(&e);
            let style = if json {
                out::Style::off()
            } else {
                out::stderr_style(no_color)
            };
            out::print_error(json, false, style, &err)
        }
    }
}

fn dispatch(ctx: &Ctx, cli: &Cli) -> Result<Output> {
    match &cli.command {
        None | Some(Command::Status) => cmd::status::run(ctx),
        Some(Command::Version) => Ok(version(ctx)),
        Some(Command::Login(args))
        | Some(Command::Auth {
            command: AuthCommand::Login(args),
        }) => cmd::auth::login(ctx, args),
        Some(Command::Logout)
        | Some(Command::Auth {
            command: AuthCommand::Logout,
        }) => cmd::auth::logout(ctx),
        Some(Command::Whoami)
        | Some(Command::Auth {
            command: AuthCommand::Status,
        }) => cmd::auth::whoami(ctx),
        Some(Command::Ws { command }) => cmd::ws::run(ctx, command),
        Some(Command::Task { command }) => cmd::task::run(ctx, command),
        Some(Command::Add(args)) => cmd::add::run(ctx, args),
        Some(Command::Config { command }) => cmd::config::run(ctx, command),
        Some(Command::Start(args)) => cmd::timer::start(ctx, args),
        Some(Command::Stop) => cmd::timer::stop(ctx),
        Some(Command::Switch(args)) => cmd::timer::switch(ctx, args),
        Some(Command::Done(args)) => cmd::timer::done(ctx, args),
        Some(Command::Project { command }) => cmd::project::run(ctx, command),
        Some(Command::Git { command }) => cmd::githook::run(ctx, command),
        Some(Command::Init(args)) => cmd::init::run(ctx, args),
        Some(Command::Agent { command }) => cmd::agent::run(ctx, command),
        Some(Command::Hook { command }) => match command {
            HookCmd::Install(a) => cmd::hookinstall::run(ctx, a, false),
            HookCmd::Uninstall(a) => cmd::hookinstall::run(ctx, a, true),
            HookCmd::Claude { .. } | HookCmd::Codex { .. } | HookCmd::Decisions { .. } => {
                Err(Error::internal("handled before the session starts"))
            }
        },
        Some(Command::Ask(args)) => cmd::ask::run(ctx, args),
        Some(Command::Propose { command }) => cmd::propose::run(ctx, command),
        Some(Command::Decisions { command }) => cmd::decisions::run(command),
        #[cfg(unix)]
        Some(Command::Outbox { command }) => cmd::outbox::run(command),
        Some(Command::Secret { command }) => cmd::secret::run(command, cli.json),
        Some(Command::Transcribe(_)) => Err(Error::internal("handled before the session starts")),
        Some(Command::Notify(args)) => cmd::notify::notify(ctx, args),
        Some(Command::Alarm(args)) => cmd::notify::alarm(ctx, args),
        #[cfg(feature = "runner")]
        Some(Command::Runner(_)) => Err(Error::internal("handled before the session starts")),
        #[cfg(feature = "runner")]
        Some(Command::Device { .. }) => Err(Error::internal("handled before the session starts")),
        #[cfg(feature = "runner")]
        Some(Command::Api(_)) => Err(Error::internal("handled before the session starts")),
        #[cfg(feature = "runner")]
        Some(Command::Chat { command }) => cmd::chat::run(ctx, command),
        #[cfg(feature = "runner")]
        Some(Command::Artifact { command }) => cmd::artifact::run(command),
        #[cfg(feature = "runner")]
        Some(Command::Time(args)) => cmd::time::run(ctx, args),
        #[cfg(feature = "runner")]
        Some(Command::Questions(args)) => cmd::questions::run(ctx, args),
        #[cfg(feature = "runner")]
        Some(Command::Checkpoints(args)) => cmd::runner::checkpoints::run(ctx, args),
        Some(Command::Mcp) => Err(Error::internal("handled before the session starts")),
        Some(Command::Worker(_)) => Err(Error::internal("handled before the session starts")),
        Some(Command::Link { command }) => cmd::link::run(ctx, command),
        #[cfg(feature = "runner")]
        Some(Command::Queue { command }) => cmd::queue::run(ctx, cli, command),
        #[cfg(feature = "runner")]
        Some(Command::Autopilot(args)) => cmd::autopilot::run(ctx, cli, args),
        Some(Command::Prompt(_)) | Some(Command::Statusline { .. }) => {
            Err(Error::internal("handled before the session starts"))
        }
        Some(Command::Log(args)) => cmd::log::run(ctx, args),
        Some(Command::Today(args)) => cmd::today::run(ctx, args),
        Some(Command::Routine { command }) => cmd::routine::run(ctx, command),
        Some(Command::Skills { command }) => cmd::skills::run(ctx, command),
        Some(Command::Note(args)) => cmd::note::run(ctx, args),
        Some(Command::Page { command }) => cmd::page::run(ctx, command),
        Some(Command::Board(args)) => cmd::board::run(ctx, args),
        Some(Command::Ui) => Err(Error::internal("handled before the session starts")),
        Some(Command::Usage(args)) => cmd::usage::run(ctx, args),
        Some(Command::SelfUpdate(args)) => cmd::self_update::run(ctx, args),
        Some(Command::Setup { command }) => match command {
            cli::SetupCommand::Terminal(args) => cmd::setup_terminal::run(ctx, args),
        },
        Some(Command::Refs) => Ok(Output::new(
            json!({"help": "refs"}),
            cli::REFS_HELP.to_string(),
        )),
    }
}

fn version(_ctx: &Ctx) -> Output {
    let info = VersionInfo {
        version: VERSION,
        commit: env!("TMGR_COMMIT"),
        target: env!("TMGR_TARGET"),
    };
    let human = format!("tmgr {} ({}, {})", info.version, info.commit, info.target);
    Output::new(info, human)
}
