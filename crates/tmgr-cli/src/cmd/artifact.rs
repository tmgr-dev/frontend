use crate::out::Output;
use clap::{Args, Subcommand, ValueEnum};
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;
use tmgr_core::error::{Error, Result};
use tmgr_ipc::artifacts::{
    limits, ArtifactAuthor, ArtifactDocument, ArtifactListParams, ArtifactListResult,
    ArtifactReadParams, ArtifactRollbackParams, ArtifactVersionsParams, ArtifactVersionsResult,
    ArtifactWriteParams,
};
use tmgr_ipc::chat::{method, RoomRef};
use tmgr_runner::client::Client;

#[derive(Subcommand)]
pub enum ArtifactCommand {
    /// List artifacts in the current session or manager room
    List(RoomScopeArgs),
    /// Read an artifact (latest or a specific version)
    Read(ReadArgs),
    /// Create or update an artifact from --file or piped stdin
    Write(WriteArgs),
    /// Show version history of an artifact
    Versions(VersionsArgs),
    /// Roll back an artifact to an earlier version (non-destructive)
    Rollback(RollbackArgs),
}

#[derive(Args, Clone, Default)]
pub struct RoomScopeArgs {
    /// Target session id (defaults to $TMGR_SESSION_ID inside a managed session)
    #[arg(long)]
    pub session: Option<String>,
    /// Target the machine's Manager room instead of a session room
    #[arg(long, conflicts_with = "session")]
    pub manager: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum AuthorArg {
    Agent,
    User,
}

impl From<AuthorArg> for ArtifactAuthor {
    fn from(a: AuthorArg) -> Self {
        match a {
            AuthorArg::Agent => ArtifactAuthor::Agent,
            AuthorArg::User => ArtifactAuthor::User,
        }
    }
}

#[derive(Args)]
pub struct ReadArgs {
    /// Artifact filename (e.g. plan.md)
    pub name: String,
    /// Specific 1-based version to read (defaults to latest)
    #[arg(long)]
    pub version: Option<u32>,
    #[command(flatten)]
    pub scope: RoomScopeArgs,
}

#[derive(Args)]
pub struct WriteArgs {
    /// Artifact filename (e.g. plan.md)
    pub name: String,
    /// File to read UTF-8 content from (otherwise read from piped stdin)
    #[arg(long)]
    pub file: Option<PathBuf>,
    /// Optional MIME type (e.g. text/markdown)
    #[arg(long)]
    pub mime: Option<String>,
    /// Optional short change summary (<= 256 bytes)
    #[arg(long)]
    pub summary: Option<String>,
    /// Optimistic concurrency check: 0 for create-only, N to require latest == vN
    #[arg(long)]
    pub expected_version: Option<u32>,
    /// Override author (defaults to agent inside $TMGR_SESSION_ID, user outside)
    #[arg(long, value_enum)]
    pub author: Option<AuthorArg>,
    #[command(flatten)]
    pub scope: RoomScopeArgs,
}

#[derive(Args)]
pub struct VersionsArgs {
    /// Artifact filename
    pub name: String,
    #[command(flatten)]
    pub scope: RoomScopeArgs,
}

#[derive(Args)]
pub struct RollbackArgs {
    /// Artifact filename
    pub name: String,
    /// 1-based historical version to restore as a new latest version
    pub version: u32,
    /// Optional short summary
    #[arg(long)]
    pub summary: Option<String>,
    /// Optimistic concurrency check: require latest == vN
    #[arg(long)]
    pub expected_version: Option<u32>,
    /// Override author (defaults to agent inside $TMGR_SESSION_ID, user outside)
    #[arg(long, value_enum)]
    pub author: Option<AuthorArg>,
    #[command(flatten)]
    pub scope: RoomScopeArgs,
}

pub fn run(command: &ArtifactCommand) -> Result<Output> {
    let dir = tmgr_ipc::dirs::runner_dir()
        .map_err(|e| Error::internal(format!("runner dir unavailable: {e}")))?;
    let local_machine = tmgr_runner::chat::machine_id(&dir)
        .map_err(|e| Error::internal(format!("runner machine id unavailable: {e}")))?;
    let in_session = std::env::var("TMGR_SESSION_ID")
        .ok()
        .filter(|v| !v.is_empty());
    let mut runner =
        Client::connect(&dir).map_err(|e| Error::internal(format!("runner unavailable: {e}")))?;

    match command {
        ArtifactCommand::List(scope) => {
            let room = resolve_room(scope, &local_machine, in_session.as_deref())?;
            let resp = runner
                .call(
                    method::ARTIFACT_LIST,
                    serde_json::to_value(ArtifactListParams { room }).unwrap(),
                )
                .map_err(|e| Error::internal(e.to_string()))?;
            let res: ArtifactListResult =
                serde_json::from_value(resp).map_err(|e| Error::internal(e.to_string()))?;
            let human = if res.artifacts.is_empty() {
                "No artifacts in this room.".to_owned()
            } else {
                res.artifacts
                    .iter()
                    .map(|a| {
                        let who = match a.updated_by {
                            ArtifactAuthor::Agent => "agent",
                            ArtifactAuthor::User => "user",
                        };
                        let sum = a
                            .summary
                            .as_deref()
                            .map(|s| format!(" — {s}"))
                            .unwrap_or_default();
                        format!(
                            "{}\tv{}\t{}\t+{}/-{}\t{}B{}",
                            a.name,
                            a.latest_version,
                            who,
                            a.added_lines,
                            a.removed_lines,
                            a.size,
                            sum
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(Output::new(serde_json::to_value(&res).unwrap(), human))
        }
        ArtifactCommand::Read(args) => {
            let room = resolve_room(&args.scope, &local_machine, in_session.as_deref())?;
            let resp = runner
                .call(
                    method::ARTIFACT_READ,
                    serde_json::to_value(ArtifactReadParams {
                        room,
                        name: args.name.clone(),
                        version: args.version,
                    })
                    .unwrap(),
                )
                .map_err(|e| Error::internal(e.to_string()))?;
            let doc: ArtifactDocument =
                serde_json::from_value(resp).map_err(|e| Error::internal(e.to_string()))?;
            let human = doc.content.clone();
            Ok(Output::new(serde_json::to_value(&doc).unwrap(), human))
        }
        ArtifactCommand::Write(args) => {
            let room = resolve_room(&args.scope, &local_machine, in_session.as_deref())?;
            let content = read_content(args.file.as_ref())?;
            let author = args.author.map(ArtifactAuthor::from).unwrap_or_else(|| {
                if in_session.is_some() {
                    ArtifactAuthor::Agent
                } else {
                    ArtifactAuthor::User
                }
            });
            let resp = runner
                .call(
                    method::ARTIFACT_WRITE,
                    serde_json::to_value(ArtifactWriteParams {
                        room,
                        name: args.name.clone(),
                        content,
                        mime: args.mime.clone(),
                        summary: args.summary.clone(),
                        expected_version: args.expected_version,
                        author: Some(author),
                    })
                    .unwrap(),
                )
                .map_err(|e| Error::internal(e.to_string()))?;
            let doc: ArtifactDocument =
                serde_json::from_value(resp).map_err(|e| Error::internal(e.to_string()))?;
            let human = format!(
                "{} saved as v{} (+{}/-{}, {} bytes)",
                doc.name, doc.version, doc.added_lines, doc.removed_lines, doc.size
            );
            Ok(Output::new(serde_json::to_value(&doc).unwrap(), human))
        }
        ArtifactCommand::Versions(args) => {
            let room = resolve_room(&args.scope, &local_machine, in_session.as_deref())?;
            let resp = runner
                .call(
                    method::ARTIFACT_VERSIONS,
                    serde_json::to_value(ArtifactVersionsParams {
                        room,
                        name: args.name.clone(),
                    })
                    .unwrap(),
                )
                .map_err(|e| Error::internal(e.to_string()))?;
            let res: ArtifactVersionsResult =
                serde_json::from_value(resp).map_err(|e| Error::internal(e.to_string()))?;
            let human = res
                .versions
                .iter()
                .map(|v| {
                    let who = match v.author {
                        ArtifactAuthor::Agent => "agent",
                        ArtifactAuthor::User => "user",
                    };
                    let rb = v
                        .rolled_back_from
                        .map(|f| format!(" (rollback from v{f})"))
                        .unwrap_or_default();
                    let sum = v
                        .summary
                        .as_deref()
                        .map(|s| format!(" — {s}"))
                        .unwrap_or_default();
                    format!(
                        "v{}\t{}\t+{}/-{}\t{}B{}{}",
                        v.version, who, v.added_lines, v.removed_lines, v.size, rb, sum
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            Ok(Output::new(serde_json::to_value(&res).unwrap(), human))
        }
        ArtifactCommand::Rollback(args) => {
            let room = resolve_room(&args.scope, &local_machine, in_session.as_deref())?;
            let author = args.author.map(ArtifactAuthor::from).unwrap_or_else(|| {
                if in_session.is_some() {
                    ArtifactAuthor::Agent
                } else {
                    ArtifactAuthor::User
                }
            });
            let resp = runner
                .call(
                    method::ARTIFACT_ROLLBACK,
                    serde_json::to_value(ArtifactRollbackParams {
                        room,
                        name: args.name.clone(),
                        target_version: args.version,
                        expected_version: args.expected_version,
                        summary: args.summary.clone(),
                        author: Some(author),
                    })
                    .unwrap(),
                )
                .map_err(|e| Error::internal(e.to_string()))?;
            let doc: ArtifactDocument =
                serde_json::from_value(resp).map_err(|e| Error::internal(e.to_string()))?;
            let human = format!(
                "{} rolled back to v{} (now v{}, +{}/-{})",
                doc.name, args.version, doc.version, doc.added_lines, doc.removed_lines
            );
            Ok(Output::new(serde_json::to_value(&doc).unwrap(), human))
        }
    }
}

fn resolve_room(
    scope: &RoomScopeArgs,
    local_machine: &str,
    in_session: Option<&str>,
) -> Result<RoomRef> {
    if let Some(sid) = in_session {
        if scope.manager {
            return Err(Error::usage(
                "--manager cannot be used from inside a managed session",
            ));
        }
        if let Some(explicit) = scope.session.as_deref() {
            if explicit != sid {
                return Err(Error::usage(
                    "explicit --session does not match $TMGR_SESSION_ID",
                ));
            }
        }
        return Ok(RoomRef::session(local_machine, sid));
    }
    if scope.manager {
        return Ok(RoomRef::manager(local_machine));
    }
    if let Some(sid) = scope.session.as_deref() {
        return Ok(RoomRef::session(local_machine, sid));
    }
    Err(Error::usage(
        "pass --session <id> or --manager outside a managed agent session",
    ))
}

fn read_content(file: Option<&PathBuf>) -> Result<String> {
    let max = limits::MAX_CONTENT_BYTES as u64;
    let mut bytes = Vec::new();
    if let Some(path) = file {
        let f = fs::File::open(path)
            .map_err(|e| Error::usage(format!("cannot read {}: {e}", path.display())))?;
        f.take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| Error::internal(format!("read file failed: {e}")))?;
    } else {
        if io::stdin().is_terminal() {
            return Err(Error::usage(
                "pipe UTF-8 content on stdin or pass --file PATH",
            ));
        }
        io::stdin()
            .take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| Error::internal(format!("read stdin failed: {e}")))?;
    }
    if bytes.len() > limits::MAX_CONTENT_BYTES {
        return Err(Error::usage("artifact content exceeds 512 KiB limit"));
    }
    String::from_utf8(bytes).map_err(|_| Error::usage("artifact content must be valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_room_enforces_managed_session_isolation() {
        let m = "mx_0123456789abcdef";
        let r = resolve_room(&RoomScopeArgs::default(), m, Some("s_abcdefghij")).unwrap();
        assert_eq!(r, RoomRef::session(m, "s_abcdefghij"));

        let bad_sess = RoomScopeArgs {
            session: Some("s_other00001".into()),
            manager: false,
        };
        assert!(resolve_room(&bad_sess, m, Some("s_abcdefghij")).is_err());

        let bad_mgr = RoomScopeArgs {
            session: None,
            manager: true,
        };
        assert!(resolve_room(&bad_mgr, m, Some("s_abcdefghij")).is_err());

        assert_eq!(
            resolve_room(&bad_mgr, m, None).unwrap(),
            RoomRef::manager(m)
        );
        assert!(resolve_room(&RoomScopeArgs::default(), m, None).is_err());
    }
}
