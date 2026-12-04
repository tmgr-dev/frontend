use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

const FILES: &[(&str, &str)] = &[
    (
        "zsh/.zshenv",
        include_str!("../shell-integration/zsh/.zshenv"),
    ),
    (
        "zsh/.zprofile",
        include_str!("../shell-integration/zsh/.zprofile"),
    ),
    (
        "zsh/.zshrc",
        include_str!("../shell-integration/zsh/.zshrc"),
    ),
    (
        "zsh/.zlogin",
        include_str!("../shell-integration/zsh/.zlogin"),
    ),
    ("bash/rc", include_str!("../shell-integration/bash/rc")),
    (
        "fish/tmgr.fish",
        include_str!("../shell-integration/fish/tmgr.fish"),
    ),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub argv: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub integrated: bool,
    pub nonce_in_env: bool,
}

fn private_dir(path: &Path) -> io::Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.is_dir() {
            return Err(io::Error::other(
                "shell integration path is not a directory",
            ));
        }
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

pub fn prepare(dir: &Path) -> io::Result<PathBuf> {
    let root = dir.join("shell-integration");
    private_dir(&root)?;
    for sub in ["zsh", "bash", "fish"] {
        private_dir(&root.join(sub))?;
    }
    for (rel, content) in FILES {
        let path = root.join(rel);
        let same = std::fs::read(&path).is_ok_and(|cur| cur == content.as_bytes());
        if !same {
            crate::wire::write_atomic(&path, content.as_bytes())?;
        }
    }
    Ok(root)
}

fn fish_quote(p: &Path) -> String {
    let s = String::from_utf8_lossy(p.as_os_str().as_bytes());
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

pub fn plan(
    shell: &Path,
    integ_dir: &Path,
    home: &Path,
    zdotdir: Option<&Path>,
    nonce: &str,
) -> Plan {
    let name = shell.file_name().unwrap_or_default();
    let login = |extra: &[OsString]| {
        let mut argv = vec![shell.as_os_str().to_owned()];
        argv.extend_from_slice(extra);
        argv
    };
    if name == OsStr::new("zsh") {
        Plan {
            argv: login(&["-l".into()]),
            env: vec![
                ("ZDOTDIR".into(), integ_dir.join("zsh").into_os_string()),
                (
                    "TMGR_USER_ZDOTDIR".into(),
                    zdotdir.unwrap_or(home).as_os_str().to_owned(),
                ),
            ],
            integrated: true,
            nonce_in_env: true,
        }
    } else if name == OsStr::new("bash") {
        Plan {
            argv: login(&[
                "--rcfile".into(),
                integ_dir.join("bash").join("rc").into_os_string(),
                "-i".into(),
            ]),
            env: Vec::new(),
            integrated: true,
            nonce_in_env: true,
        }
    } else if name == OsStr::new("fish") {
        let script = integ_dir.join("fish").join("tmgr.fish");
        Plan {
            argv: login(&[
                "-l".into(),
                "--init-command".into(),
                format!(
                    "set -g __tmgr_nonce {nonce}; source {}",
                    fish_quote(&script)
                )
                .into(),
            ]),
            env: Vec::new(),
            integrated: true,
            nonce_in_env: false,
        }
    } else {
        Plan {
            argv: login(&["-l".into()]),
            env: Vec::new(),
            integrated: false,
            nonce_in_env: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    fn os(s: &str) -> OsString {
        s.into()
    }

    #[test]
    fn zsh_plan() {
        let p = plan(
            Path::new("/bin/zsh"),
            Path::new("/r/shell-integration"),
            Path::new("/home/u"),
            None,
            "ab12",
        );
        assert_eq!(p.argv, vec![os("/bin/zsh"), os("-l")]);
        assert_eq!(
            p.env,
            vec![
                (os("ZDOTDIR"), os("/r/shell-integration/zsh")),
                (os("TMGR_USER_ZDOTDIR"), os("/home/u")),
            ]
        );
        assert!(p.integrated);
        let p = plan(
            Path::new("/bin/zsh"),
            Path::new("/r/i"),
            Path::new("/home/u"),
            Some(Path::new("/home/u/.config/zsh")),
            "ab12",
        );
        assert_eq!(p.env[1].1, os("/home/u/.config/zsh"));
    }

    #[test]
    fn bash_plan() {
        let p = plan(
            Path::new("/usr/bin/bash"),
            Path::new("/r/i"),
            Path::new("/h"),
            None,
            "ab12",
        );
        assert_eq!(
            p.argv,
            vec![
                os("/usr/bin/bash"),
                os("--rcfile"),
                os("/r/i/bash/rc"),
                os("-i")
            ]
        );
        assert!(p.env.is_empty() && p.integrated && p.nonce_in_env);
    }

    #[test]
    fn fish_plan_quotes_path() {
        let p = plan(
            Path::new("/usr/bin/fish"),
            Path::new("/r/it's"),
            Path::new("/h"),
            None,
            "ab12",
        );
        assert_eq!(p.argv[1], os("-l"));
        assert_eq!(p.argv[2], os("--init-command"));
        assert_eq!(
            p.argv[3],
            os("set -g __tmgr_nonce ab12; source '/r/it\\'s/fish/tmgr.fish'")
        );
        assert!(p.integrated && p.env.is_empty() && !p.nonce_in_env);
    }

    #[test]
    fn unknown_shell_has_no_integration() {
        let p = plan(
            Path::new("/bin/dash"),
            Path::new("/r/i"),
            Path::new("/h"),
            None,
            "ab12",
        );
        assert_eq!(p.argv, vec![os("/bin/dash"), os("-l")]);
        assert!(p.env.is_empty() && !p.integrated && p.nonce_in_env);
    }

    #[test]
    fn prepare_writes_private_files_and_is_idempotent() {
        let d = tempfile::tempdir().unwrap();
        let root = prepare(d.path()).unwrap();
        assert_eq!(root, d.path().join("shell-integration"));
        for (rel, content) in FILES {
            let path = root.join(rel);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), *content);
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        for sub in ["", "zsh", "bash", "fish"] {
            let mode = std::fs::metadata(root.join(sub))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "{sub}");
        }
        let target = root.join("bash/rc");
        let before = std::fs::metadata(&target).unwrap().modified().unwrap();
        prepare(d.path()).unwrap();
        assert_eq!(
            std::fs::metadata(&target).unwrap().modified().unwrap(),
            before
        );
        std::fs::write(&target, "stale").unwrap();
        prepare(d.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            include_str!("../shell-integration/bash/rc")
        );
    }

    fn have(shell: &str) -> bool {
        Command::new(shell).arg("--version").output().is_ok()
    }

    fn syntax_check(shell: &str, files: &[&str]) {
        if !have(shell) {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let root = prepare(d.path()).unwrap();
        for f in files {
            let out = Command::new(shell)
                .arg("-n")
                .arg(root.join(f))
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{shell} -n {f}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn zsh_scripts_parse() {
        syntax_check(
            "zsh",
            &["zsh/.zshenv", "zsh/.zprofile", "zsh/.zshrc", "zsh/.zlogin"],
        );
    }

    #[test]
    fn bash_script_parses() {
        syntax_check("bash", &["bash/rc"]);
    }

    #[test]
    fn fish_script_parses() {
        syntax_check("fish", &["fish/tmgr.fish"]);
    }

    fn marks(out: &[u8]) -> Vec<String> {
        let s = String::from_utf8_lossy(out);
        s.split("\x1b]133;")
            .skip(1)
            .map(|m| m.split("\x1b\\").next().unwrap_or_default().to_string())
            .collect()
    }

    #[test]
    fn bash_hooks_emit_marks_in_a_pty_free_harness() {
        if !have("bash") {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let root = prepare(d.path()).unwrap();
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join(".bash_profile"),
            "export FROM_PROFILE=yes\n",
        )
        .unwrap();
        let script = "eval \"$PROMPT_COMMAND\"; PS1_AFTER=$PS1; \
                      _tmgr_ready=1; HISTCMD_BAK=$HISTCMD; \
                      printf 'ENV[%s] PROFILE[%s]\\n' \"${TMGR_SHELL_NONCE-unset}\" \"$FROM_PROFILE\"";
        let out = Command::new("bash")
            .arg("--rcfile")
            .arg(root.join("bash/rc"))
            .arg("-i")
            .env("HOME", home.path())
            .env("TMGR_SHELL_NONCE", "n0nce")
            .env("PS1", "$ ")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                c.stdin.take().unwrap().write_all(script.as_bytes())?;
                c.wait_with_output()
            })
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("ENV[unset] PROFILE[yes]"), "{text}");
        let m = marks(&out.stdout);
        assert!(
            m.iter().any(|x| x.starts_with("A;tmgr=n0nce;cwd=/")),
            "{m:?}"
        );
    }

    #[test]
    fn bash_prompt_mark_reports_ble_as_native_suggestions() {
        if !have("bash") {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let root = prepare(d.path()).unwrap();
        let home = tempfile::tempdir().unwrap();
        let prompt_mark = |ble: bool| {
            let mut cmd = Command::new("bash");
            cmd.arg("--rcfile")
                .arg(root.join("bash/rc"))
                .arg("-i")
                .env("HOME", home.path())
                .env("TMGR_SHELL_NONCE", "n0nce")
                .env("PS1", "$ ")
                .env_remove("BLE_VERSION");
            if ble {
                cmd.env("BLE_VERSION", "0.4");
            }
            let out = cmd
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .and_then(|mut c| {
                    use std::io::Write;
                    c.stdin
                        .take()
                        .unwrap()
                        .write_all(b"eval \"$PROMPT_COMMAND\"\n")?;
                    c.wait_with_output()
                })
                .unwrap();
            marks(&out.stdout)
                .into_iter()
                .find(|x| x.starts_with("A;"))
                .unwrap_or_default()
        };
        assert!(prompt_mark(true).ends_with(";sugg=1"));
        let plain = prompt_mark(false);
        assert!(plain.starts_with("A;tmgr=n0nce;cwd=/") && !plain.contains("sugg"));
    }
}
