use crate::cmd::runner::{connect, rerr, runner_config};
use crate::out::{print_error, stderr_style};
use clap::{Args, Subcommand};
use serde_json::Value;
use std::io::Read;
use tmgr_core::error::{Error, Result};
use tmgr_core::text::sanitize_line;

#[derive(Args)]
pub struct ApiArgs {
    #[command(subcommand)]
    pub command: ApiCommand,
}

#[derive(Subcommand)]
pub enum ApiCommand {
    /// List the runner methods this command can call
    List,
    /// Describe one method and show a params example
    Describe {
        #[arg(value_name = "METHOD")]
        method: String,
    },
    /// Call a method once and print the JSON result
    Call {
        #[arg(value_name = "METHOD")]
        method: String,
        /// JSON params, or - to read them from stdin (default: {})
        #[arg(value_name = "PARAMS")]
        params: Option<String>,
    },
}

struct Entry {
    method: &'static str,
    about: &'static str,
    example: &'static str,
}

const TABLE: &[Entry] = &[
    Entry {
        method: "runner.status",
        about: "Runner version, uptime and session counts",
        example: "{}",
    },
    Entry {
        method: "sessions.list",
        about: "List sessions",
        example: "{}",
    },
    Entry {
        method: "sessions.create",
        about: "Start a session from an argv in a folder",
        example: r#"{"argv":["sh"],"cwd":"/path/to/folder","cols":80,"rows":24}"#,
    },
    Entry {
        method: "sessions.kill",
        about: "Signal a session (term, kill, int, hup)",
        example: r#"{"id":"s_abcdefghij","signal":"term"}"#,
    },
    Entry {
        method: "sessions.send",
        about: "Type text into an agent session",
        example: r#"{"id":"s_abcdefghij","text":"hello\r"}"#,
    },
    Entry {
        method: "sessions.text",
        about: "Plain text of a session's screen and scrollback",
        example: r#"{"id":"s_abcdefghij","lines":50}"#,
    },
    Entry {
        method: "shell.create",
        about: "Start a shell session in a folder",
        example: r#"{"cwd":"/path/to/folder","name":"build","cols":80,"rows":24}"#,
    },
    Entry {
        method: "shell.history",
        about: "Command history of shells",
        example: r#"{"prefix":"git","limit":20}"#,
    },
    Entry {
        method: "shell.history.clear",
        about: "Delete the shell command history",
        example: "{}",
    },
    Entry {
        method: "shell.layout.get",
        about: "Stored shell tab layout, or null",
        example: "{}",
    },
    Entry {
        method: "shell.layout.set",
        about: "Store the shell tab layout (a JSON object, at most 64 KiB)",
        example: r#"{"layout":{"tabs":[],"active":null}}"#,
    },
    Entry {
        method: "shell.revoke",
        about: "Hang up the shells of a link",
        example: r#"{"link":"link-id"}"#,
    },
];

fn lookup(method: &str) -> Result<&'static Entry> {
    TABLE.iter().find(|e| e.method == method).ok_or_else(|| {
        let streaming = method.starts_with("attach.");
        let why = if streaming {
            "it streams and cannot be called one-shot"
        } else {
            "it is not in the supported list"
        };
        Error::usage(format!(
            "method {} is not callable: {why}",
            sanitize_line(method)
        ))
        .hint("run `api list` to see the supported methods")
    })
}

fn parse_params(arg: Option<&str>, stdin: &mut dyn Read) -> Result<Value> {
    let text = match arg {
        None => return Ok(Value::Object(Default::default())),
        Some("-") => {
            let mut s = String::new();
            stdin
                .read_to_string(&mut s)
                .map_err(|e| Error::usage(format!("cannot read params from stdin: {e}")))?;
            s
        }
        Some(s) => s.to_string(),
    };
    serde_json::from_str(&text).map_err(|e| Error::usage(format!("params are not valid JSON: {e}")))
}

fn list() -> String {
    let width = TABLE.iter().map(|e| e.method.len()).max().unwrap_or(0);
    TABLE
        .iter()
        .map(|e| format!("{:<width$}  {}", e.method, e.about))
        .collect::<Vec<_>>()
        .join("\n")
}

fn describe(method: &str) -> Result<String> {
    let e = lookup(method)?;
    Ok(format!(
        "{}\n{}\nparams example: {}",
        e.method, e.about, e.example
    ))
}

fn call(method: &str, params: Option<&str>) -> std::result::Result<String, Failure> {
    let e = lookup(method).map_err(Failure::Local)?;
    let params = parse_params(params, &mut std::io::stdin()).map_err(Failure::Local)?;
    let cfg = runner_config().map_err(Failure::Local)?;
    let mut c = connect(&cfg).map_err(Failure::Local)?;
    match c.call(e.method, params) {
        Ok(v) => Ok(serde_json::to_string_pretty(&v).expect("a JSON value serializes")),
        Err(err)
            if err.kind() == std::io::ErrorKind::Other
                || err.kind() == std::io::ErrorKind::InvalidData =>
        {
            Err(Failure::Runner(sanitize_line(&err.to_string())))
        }
        Err(err) => Err(Failure::Local(rerr(err))),
    }
}

enum Failure {
    Local(Error),
    Runner(String),
}

pub fn run(args: &ApiArgs, no_color: bool) -> i32 {
    let result = match &args.command {
        ApiCommand::List => Ok(list()),
        ApiCommand::Describe { method } => describe(method).map_err(Failure::Local),
        ApiCommand::Call { method, params } => call(method, params.as_deref()),
    };
    match result {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(Failure::Runner(msg)) => {
            eprintln!("{msg}");
            1
        }
        Err(Failure::Local(e)) => print_error(false, false, stderr_style(no_color), &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_has_the_required_methods_and_no_streaming_ones() {
        for m in [
            "shell.create",
            "shell.layout.get",
            "shell.layout.set",
            "sessions.list",
            "sessions.create",
            "sessions.kill",
            "sessions.send",
            "sessions.text",
        ] {
            assert!(lookup(m).is_ok(), "{m}");
        }
        assert!(TABLE.iter().all(|e| !e.method.starts_with("attach.")));
        let mut names: Vec<_> = TABLE.iter().map(|e| e.method).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), TABLE.len());
    }

    #[test]
    fn examples_are_valid_json() {
        for e in TABLE {
            serde_json::from_str::<Value>(e.example).unwrap_or_else(|_| panic!("{}", e.method));
        }
    }

    #[test]
    fn unlisted_and_streaming_methods_are_refused() {
        let streaming = lookup("attach.open").err().unwrap();
        assert!(streaming.message.contains("streams"));
        let unknown = lookup("runner.stop").err().unwrap();
        assert!(unknown.message.contains("not in the supported list"));
        assert!(call("attach.open", None).is_err());
        assert!(describe("nope").is_err());
    }

    #[test]
    fn params_default_parse_and_stdin() {
        let mut empty: &[u8] = b"";
        assert_eq!(
            parse_params(None, &mut empty).unwrap(),
            serde_json::json!({})
        );
        assert_eq!(
            parse_params(Some(r#"{"a":1}"#), &mut empty).unwrap(),
            serde_json::json!({"a": 1})
        );
        let mut input: &[u8] = br#"{"layout":{}}"#;
        assert_eq!(
            parse_params(Some("-"), &mut input).unwrap(),
            serde_json::json!({"layout": {}})
        );
        assert!(parse_params(Some("{nope"), &mut empty).is_err());
    }

    #[test]
    fn list_and_describe_render_every_entry() {
        assert_eq!(list().lines().count(), TABLE.len());
        let d = describe("shell.layout.set").unwrap();
        assert!(d.contains("params example:") && d.contains("layout"));
    }

    #[test]
    fn clap_parses_the_subcommands() {
        use clap::Parser;
        #[derive(Parser)]
        struct P {
            #[command(flatten)]
            a: ApiArgs,
        }
        let p = P::try_parse_from(["x", "call", "sessions.list", "-"]).unwrap();
        assert!(matches!(
            p.a.command,
            ApiCommand::Call { ref method, params: Some(ref s) } if method == "sessions.list" && s == "-"
        ));
        assert!(P::try_parse_from(["x", "describe"]).is_err());
    }
}
