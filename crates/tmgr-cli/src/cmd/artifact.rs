use crate::out::Output;
use clap::{Args, Subcommand, ValueEnum};
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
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

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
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
    let artifact_sock = std::env::var("TMGR_ARTIFACT_SOCK")
        .ok()
        .filter(|v| !v.is_empty());
    let in_session = std::env::var("TMGR_SESSION_ID")
        .ok()
        .filter(|v| !v.is_empty());
    run_with_env(command, artifact_sock.as_deref(), in_session.as_deref())
}

fn command_scope(command: &ArtifactCommand) -> &RoomScopeArgs {
    match command {
        ArtifactCommand::List(scope) => scope,
        ArtifactCommand::Read(args) => &args.scope,
        ArtifactCommand::Write(args) => &args.scope,
        ArtifactCommand::Versions(args) => &args.scope,
        ArtifactCommand::Rollback(args) => &args.scope,
    }
}

fn resolve_author(
    explicit: Option<AuthorArg>,
    in_session: Option<&str>,
    via_artifact_sock: bool,
) -> Result<ArtifactAuthor> {
    if via_artifact_sock {
        if explicit == Some(AuthorArg::User) {
            return Err(Error::usage(
                "--author user is not allowed inside a managed agent session",
            ));
        }
        return Ok(ArtifactAuthor::Agent);
    }
    Ok(explicit.map(ArtifactAuthor::from).unwrap_or_else(|| {
        if in_session.is_some() {
            ArtifactAuthor::Agent
        } else {
            ArtifactAuthor::User
        }
    }))
}

fn run_with_env(
    command: &ArtifactCommand,
    artifact_sock: Option<&str>,
    in_session: Option<&str>,
) -> Result<Output> {
    let via_artifact_sock = artifact_sock.is_some();
    if let ArtifactCommand::Write(args) = command {
        let _ = resolve_author(args.author, in_session, via_artifact_sock)?;
    } else if let ArtifactCommand::Rollback(args) = command {
        let _ = resolve_author(args.author, in_session, via_artifact_sock)?;
    }
    let (room, mut runner) = if let Some(sock) = artifact_sock {
        let sock_path = std::path::Path::new(sock);
        if !sock_path.is_absolute() {
            return Err(Error::usage("TMGR_ARTIFACT_SOCK must be an absolute path"));
        }
        let sid = in_session
            .filter(|s| tmgr_ipc::proto::valid_session_id(s))
            .ok_or_else(|| Error::usage("TMGR_ARTIFACT_SOCK requires a valid TMGR_SESSION_ID"))?;
        let room = resolve_room(command_scope(command), "", Some(sid))?;
        let client = Client::connect_artifact_socket(sock_path)
            .map_err(|e| Error::internal(format!("artifact socket unavailable: {e}")))?;
        (room, client)
    } else {
        let dir = tmgr_ipc::dirs::runner_dir()
            .map_err(|e| Error::internal(format!("runner dir unavailable: {e}")))?;
        let local_machine = tmgr_runner::chat::machine_id(&dir)
            .map_err(|e| Error::internal(format!("runner machine id unavailable: {e}")))?;
        let room = resolve_room(command_scope(command), &local_machine, in_session)?;
        let client = Client::connect(&dir)
            .map_err(|e| Error::internal(format!("runner unavailable: {e}")))?;
        (room, client)
    };

    match command {
        ArtifactCommand::List(_) => {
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
            let author = resolve_author(args.author, in_session, via_artifact_sock)?;
            let content = read_content(args.file.as_ref(), via_artifact_sock)?;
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
            let author = resolve_author(args.author, in_session, via_artifact_sock)?;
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

fn confined_to_session_dirs(path: &Path) -> bool {
    let Ok(real) = fs::canonicalize(path) else {
        return false;
    };
    let roots = [
        std::env::current_dir().ok(),
        std::env::var_os("HOME").map(PathBuf::from),
        Some(std::env::temp_dir()),
    ];
    roots
        .into_iter()
        .flatten()
        .filter_map(|r| fs::canonicalize(r).ok())
        .any(|r| real.starts_with(r))
}

fn read_content(file: Option<&PathBuf>, in_sandbox_session: bool) -> Result<String> {
    let max = limits::MAX_CONTENT_BYTES as u64;
    let mut bytes = Vec::new();
    if in_sandbox_session {
        let allowed = match file {
            Some(path) => confined_to_session_dirs(path),
            None => !io::stdin()
                .as_fd()
                .try_clone_to_owned()
                .ok()
                .and_then(|fd| fs::File::from(fd).metadata().ok())
                .is_some_and(|m| m.is_file()),
        };
        if !allowed {
            return Err(Error::usage(
                "inside a managed session --file must be under the working folder, $HOME or the temp dir, and stdin must be a pipe",
            ));
        }
    }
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

    #[test]
    fn run_with_env_rejects_invalid_artifact_sock_env_and_flags() {
        let list = ArtifactCommand::List(RoomScopeArgs::default());
        assert!(run_with_env(&list, Some("relative/s"), Some("s_abcdefghij")).is_err());
        assert!(run_with_env(&list, Some("/tmp/fake/s"), None).is_err());
        assert!(run_with_env(&list, Some("/tmp/fake/s"), Some("not_a_sid")).is_err());

        let mgr = ArtifactCommand::List(RoomScopeArgs {
            session: None,
            manager: true,
        });
        assert!(run_with_env(&mgr, Some("/tmp/fake/s"), Some("s_abcdefghij")).is_err());

        let other = ArtifactCommand::List(RoomScopeArgs {
            session: Some("s_other00001".into()),
            manager: false,
        });
        assert!(run_with_env(&other, Some("/tmp/fake/s"), Some("s_abcdefghij")).is_err());

        let write_user = ArtifactCommand::Write(WriteArgs {
            name: "plan.md".into(),
            file: Some(PathBuf::from("/nonexistent")),
            mime: None,
            summary: None,
            expected_version: None,
            author: Some(AuthorArg::User),
            scope: RoomScopeArgs::default(),
        });
        assert!(run_with_env(&write_user, Some("/tmp/fake/s"), Some("s_abcdefghij")).is_err());

        let rb_user = ArtifactCommand::Rollback(RollbackArgs {
            name: "plan.md".into(),
            version: 1,
            summary: None,
            expected_version: None,
            author: Some(AuthorArg::User),
            scope: RoomScopeArgs::default(),
        });
        assert!(run_with_env(&rb_user, Some("/tmp/fake/s"), Some("s_abcdefghij")).is_err());
    }

    #[test]
    fn run_with_env_e2e_over_artifact_socket_without_runner_dir() {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;
        use tmgr_ipc::frame::{read_frame, write_json, Frame};
        use tmgr_ipc::proto::{ClientMsg, Response, ServerMsg};

        let tmp = tempfile::Builder::new()
            .prefix("cliart")
            .tempdir_in("/tmp")
            .unwrap();
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let sock_path = tmp.path().join("s");
        let tok_path = tmp.path().join("t");
        let secret = tmgr_ipc::secret::write_new(&tok_path).unwrap();
        let listener = UnixListener::bind(&sock_path).unwrap();
        fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600)).unwrap();

        let secret_srv = secret.clone();
        let srv = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            tmgr_ipc::server::handshake_server(&stream, &secret_srv, "test").unwrap();
            let Frame::Json(v) = read_frame(&mut &stream).unwrap().unwrap() else {
                panic!("expected json");
            };
            let ClientMsg::Request(req) = serde_json::from_value(v).unwrap() else {
                panic!("expected request");
            };
            assert_eq!(req.method, method::ARTIFACT_LIST);
            let p: ArtifactListParams = serde_json::from_value(req.params).unwrap();
            assert_eq!(p.room, RoomRef::session("", "s_abcdefghij"));
            let res = ArtifactListResult { artifacts: vec![] };
            write_json(
                &mut &stream,
                &ServerMsg::Response(Response {
                    id: req.id,
                    ok: Some(serde_json::to_value(res).unwrap()),
                    err: None,
                }),
            )
            .unwrap();
        });

        let out = run_with_env(
            &ArtifactCommand::List(RoomScopeArgs::default()),
            Some(sock_path.to_str().unwrap()),
            Some("s_abcdefghij"),
        )
        .unwrap();
        assert_eq!(out.human, "No artifacts in this room.");
        srv.join().unwrap();
    }

    #[test]
    fn session_file_reads_are_confined_to_cwd_home_and_temp() {
        let dir = std::env::temp_dir().join(format!("tm1224-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let ok = dir.join("plan.md");
        fs::write(&ok, "x").unwrap();
        assert!(confined_to_session_dirs(&ok));
        assert!(!confined_to_session_dirs(Path::new("/etc/hosts")));
        assert!(!confined_to_session_dirs(&dir.join("missing.md")));
        let _ = fs::remove_file(&ok);
        let _ = fs::remove_dir(&dir);
    }
}
