use crate::out::Output;
use clap::{Args, Subcommand};
use serde_json::json;
use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tmgr_core::error::{Error, Result};
use tmgr_ipc::chat::{
    method, SecretContentKind, SecretPreflightParams, SecretPublishParams, SecretPublishResult,
    ZeroizingJson,
};
use tmgr_onetime::{save_file, save_text, HOST, MAX_TEXT};
use tmgr_runner::client::Client;
use zeroize::Zeroizing;

#[derive(Subcommand)]
pub enum SecretCommand {
    /// Read text from piped stdin or a file; no secret appears in argv or CLI output
    Send(SendArgs),
}

#[derive(Args)]
pub struct SendArgs {
    /// File to encrypt; otherwise read UTF-8 text from piped stdin
    #[arg(long)]
    file: Option<PathBuf>,
    /// Origin session; required outside a TMGR-managed agent shell
    #[arg(long)]
    session: Option<String>,
    /// Target runner machine; required outside a TMGR-managed agent shell
    #[arg(long)]
    machine: Option<String>,
    /// Pinned one-time service host
    #[arg(long, default_value = HOST)]
    host: String,
}

pub fn run(command: &SecretCommand) -> Result<Output> {
    match command {
        SecretCommand::Send(args) => send(args),
    }
}

fn origin(args: &SendArgs, local_machine: &str) -> Result<(String, String)> {
    let in_session = std::env::var("TMGR_SESSION_ID")
        .ok()
        .filter(|v| !v.is_empty());
    origin_with(args, local_machine, in_session)
}

fn origin_with(
    args: &SendArgs,
    local_machine: &str,
    in_session: Option<String>,
) -> Result<(String, String)> {
    match in_session {
        Some(id) => {
            if args.session.as_deref().is_some_and(|v| v != id)
                || args.machine.as_deref().is_some_and(|v| v != local_machine)
            {
                return Err(Error::usage(
                    "explicit origin does not match this managed session",
                ));
            }
            Ok((id, local_machine.to_owned()))
        }
        None => {
            let session = args.session.clone().ok_or_else(|| {
                Error::usage("--session and --machine are required outside a managed agent shell")
            })?;
            let machine = args.machine.clone().ok_or_else(|| {
                Error::usage("--session and --machine are required outside a managed agent shell")
            })?;
            if machine != local_machine {
                return Err(Error::usage("target machine is not this runner"));
            }
            Ok((session, machine))
        }
    }
}

fn send(args: &SendArgs) -> Result<Output> {
    if args.host != HOST {
        return Err(Error::usage(
            "Secret Drop host must be https://onetime.aow.space",
        ));
    }
    if args.file.is_none() && io::stdin().is_terminal() {
        return Err(Error::usage("pipe text on stdin or pass --file PATH"));
    }
    let dir =
        tmgr_ipc::dirs::runner_dir().map_err(|_| Error::internal("runner dir unavailable"))?;
    let local_machine = tmgr_runner::chat::machine_id(&dir)
        .map_err(|_| Error::internal("runner machine id unavailable"))?;
    let (origin_session, expected_machine) = origin(args, &local_machine)?;
    let mut runner = Client::connect(&dir).map_err(|_| Error::internal("runner unavailable"))?;
    let preflight = SecretPreflightParams {
        origin_session: origin_session.clone(),
        expected_machine: expected_machine.clone(),
    };
    runner
        .call(
            method::SECRET_PREFLIGHT,
            serde_json::to_value(preflight).unwrap(),
        )
        .map_err(|_| Error::internal("secret send preflight failed"))?;

    let expires_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::internal("clock unavailable"))?
        .checked_add(Duration::from_secs(3600))
        .ok_or_else(|| Error::internal("clock unavailable"))?
        .as_millis() as u64;
    let (link, content_kind) = if let Some(path) = &args.file {
        (
            save_file(path).map_err(|e| Error::internal(e.to_string()))?,
            SecretContentKind::File,
        )
    } else {
        let mut input = Zeroizing::new(Vec::new());
        io::stdin()
            .take((MAX_TEXT + 1) as u64)
            .read_to_end(&mut input)
            .map_err(|_| Error::internal("could not read stdin"))?;
        (
            save_text(&input).map_err(|e| Error::internal(e.to_string()))?,
            SecretContentKind::Text,
        )
    };
    let publish = SecretPublishParams {
        origin_session,
        expected_machine,
        url: link.expose().to_owned(),
        content_kind,
        expires_at_ms,
    };
    let response = runner
        .call_sensitive(
            method::SECRET_PUBLISH,
            ZeroizingJson(serde_json::to_value(publish).unwrap()),
        )
        .map_err(|_| Error::internal("secret was uploaded but chat delivery is uncertain; create a new drop after checking the Manager card"))?;
    let result: SecretPublishResult = serde_json::from_value(response)
        .map_err(|_| Error::internal("secret delivery status is uncertain"))?;
    Ok(Output::new(
        json!({"card_id": result.card_id, "queued_devices": result.queued_devices}),
        format!(
            "Secret Drop {} queued for {} trusted devices",
            result.card_id, result.queued_devices
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(session: Option<&str>, machine: Option<&str>) -> SendArgs {
        SendArgs {
            file: None,
            session: session.map(str::to_owned),
            machine: machine.map(str::to_owned),
            host: HOST.into(),
        }
    }

    #[test]
    fn managed_session_origin_is_unambiguous_and_cannot_be_overridden() {
        assert_eq!(
            origin_with(&args(None, None), "mx_local", Some("s_local".into())).unwrap(),
            ("s_local".into(), "mx_local".into())
        );
        assert!(origin_with(
            &args(Some("s_other"), None),
            "mx_local",
            Some("s_local".into())
        )
        .is_err());
        assert!(origin_with(
            &args(None, Some("mx_other")),
            "mx_local",
            Some("s_local".into())
        )
        .is_err());
    }

    #[test]
    fn manual_send_requires_explicit_session_and_local_machine() {
        assert!(origin_with(&args(None, None), "mx_local", None).is_err());
        assert!(origin_with(&args(Some("s_local"), None), "mx_local", None).is_err());
        assert!(origin_with(&args(Some("s_local"), Some("mx_other")), "mx_local", None).is_err());
        assert_eq!(
            origin_with(&args(Some("s_local"), Some("mx_local")), "mx_local", None).unwrap(),
            ("s_local".into(), "mx_local".into())
        );
    }
}
