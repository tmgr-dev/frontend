use std::path::{Path, PathBuf};

const HINT: &str = "\
tmgr artifact: versioned files shared with the owner, who reads and edits them in the tmgr desktop. This is what the owner means by \"artifact\".
Create one proactively for a plan, report, draft or table the owner should read or edit, instead of pasting it into the terminal, and name it in your reply: tmgr artifact write <name.md> --file <path> [--summary \"<what changed>\"] (or pipe the content on stdin). No --session or --manager flag is needed inside a session.
Before changing an existing one, read the latest: tmgr artifact read <name> (also --version N); the owner may have edited it. tmgr artifact versions <name> shows the author of each version (user = the owner).
Write back with --expected-version <latest>; on a conflict read again and merge, never overwrite the owner's edits.
A message starting with [artifact:<name> vN] and a quote points at that artifact. Also: tmgr artifact list | rollback <name> <N>.";

pub fn args(profile_id: &str) -> Vec<String> {
    match profile_id {
        "claude-code" => vec!["--append-system-prompt".into(), HINT.into()],
        "codex" => vec![
            "-c".into(),
            format!("developer_instructions={}", toml_basic_string(HINT)),
        ],
        _ => Vec::new(),
    }
}

pub fn session_args(builtin: bool, profile_id: &str, config_dir: Option<&Path>) -> Vec<String> {
    if builtin && enabled(config_dir) {
        args(profile_id)
    } else {
        Vec::new()
    }
}

fn toml_basic_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn config_dir() -> Option<PathBuf> {
    let abs = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
    std::env::var_os("XDG_CONFIG_HOME")
        .and_then(abs)
        .or_else(|| {
            std::env::var_os("HOME")
                .and_then(abs)
                .map(|h| h.join(".config"))
        })
        .map(|d| d.join("tmgr"))
}

pub fn enabled(config_dir: Option<&Path>) -> bool {
    config_dir
        .and_then(|d| std::fs::read_to_string(d.join("config.toml")).ok())
        .and_then(|t| t.parse::<toml::Table>().ok())
        .and_then(|t| t.get("attach")?.get("artifact_hint")?.as_bool())
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_is_short_and_names_the_syntax_and_the_co_editing_rules() {
        assert!(HINT.lines().count() <= 6);
        assert!(HINT.chars().all(|c| c == '\n' || !c.is_control()));
        for part in [
            "tmgr artifact write <name.md> --file",
            "read <name>",
            "proactively",
            "--expected-version",
            "versions <name>",
            "[artifact:<name> vN]",
        ] {
            assert!(HINT.contains(part), "{part}");
        }
    }

    #[test]
    fn claude_gets_append_system_prompt() {
        assert_eq!(
            args("claude-code"),
            vec!["--append-system-prompt".to_string(), HINT.to_string()]
        );
    }

    #[test]
    fn codex_gets_a_toml_string_that_round_trips() {
        let a = args("codex");
        assert_eq!(a[0], "-c");
        assert!(a[1].starts_with("developer_instructions=\"tmgr artifact:"));
        assert!(!a[1].contains('\n'));
        let value = a[1].strip_prefix("developer_instructions=").unwrap();
        let parsed: toml::Table = format!("v = {value}").parse().unwrap();
        assert_eq!(parsed["v"].as_str(), Some(HINT));
    }

    #[test]
    fn other_agents_are_skipped() {
        for id in ["agy", "cursor-agent", "opencode", "aider", "custom"] {
            assert!(args(id).is_empty(), "{id}");
        }
    }

    #[test]
    fn manager_and_task_sessions_get_the_hint_but_custom_profiles_do_not() {
        let tmp = tempfile::tempdir().unwrap();
        for id in ["claude-code", "codex"] {
            assert_eq!(session_args(true, id, Some(tmp.path())), args(id), "{id}");
            assert!(session_args(false, id, Some(tmp.path())).is_empty(), "{id}");
        }
        std::fs::write(
            tmp.path().join("config.toml"),
            "[attach]\nartifact_hint = false\n",
        )
        .unwrap();
        assert!(session_args(true, "claude-code", Some(tmp.path())).is_empty());
    }

    #[test]
    fn setting_defaults_on_and_follows_the_config_file() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(enabled(None));
        assert!(enabled(Some(tmp.path())));
        let write = |s: &str| std::fs::write(tmp.path().join("config.toml"), s).unwrap();
        write("[attach]\nartifact_hint = false\n");
        assert!(!enabled(Some(tmp.path())));
        write("[attach]\nartifact_hint = true\n");
        assert!(enabled(Some(tmp.path())));
        write("not toml {{{");
        assert!(enabled(Some(tmp.path())));
    }
}
