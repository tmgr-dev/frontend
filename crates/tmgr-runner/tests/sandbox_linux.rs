#![cfg(target_os = "linux")]
mod common;

use common::*;
use std::fs;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::process::Command;

fn fx() -> Fx {
    fixture(env!("CARGO_BIN_EXE_tmgr-sandbox-probe"))
}

fn landlock_usable(f: &Fx) -> bool {
    let o = f.run("exit 0");
    if o.code == Some(78) {
        skip_without_landlock(&o.stderr);
        assert!(o.stderr.contains("sandbox"), "{}", o.stderr);
        assert!(o.stderr.contains("the run does not start"), "{}", o.stderr);
        return false;
    }
    assert!(o.ok(), "{} {}", o.stdout, o.stderr);
    true
}

#[test]
fn secrets_are_unreadable() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let p = f.path(&f.real_home.join(".ssh/id_test"));
    let o = f.run(&format!("cat {p}"));
    assert!(!o.ok() && !o.stdout.contains(SECRET), "{}", o.stdout);
    let p = f.path(&f.runner_dir.join("client.secret"));
    let o = f.run(&format!("cat {p}"));
    assert!(!o.ok() && !o.stdout.contains(SECRET));
    let p = f.path(&f.other_home.join("notes.txt"));
    let o = f.run(&format!("cat {p}"));
    assert!(!o.ok() && !o.stdout.contains(SECRET));
    let o = f.run(&format!("ls {}", f.path(&f.real_home)));
    assert!(!o.ok());
}

#[test]
fn policy_file_is_outside_the_sandbox() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let pol = f.runner_dir.join("sessions").join(SID).join("sandbox.json");
    assert!(pol.is_file());
    let o = f.run(&format!("cat {}", f.path(&pol)));
    assert!(!o.ok() && !o.stdout.contains("read"));
}

#[test]
fn abstract_socket_connect_is_blocked() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let name = "tmgr-test-abstract-4711";
    let _l = UnixListener::bind_addr(&SocketAddr::from_abstract_name(name).unwrap()).unwrap();
    fs::write(f.runner_dir.join("runner.addr"), name).unwrap();
    let code = format!(
        "import socket\ns=socket.socket(socket.AF_UNIX)\ntry:\n s.connect('\\0{name}')\n print('connected')\nexcept OSError as e:\n print('errno', e.errno)\n"
    );
    let outside = Command::new("python3")
        .args(["-c", &code])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&outside.stdout).trim(), "connected");
    let o = f.run(&format!("python3 -c \"{}\"", code.replace('"', "\\\"")));
    assert_eq!(o.stdout.trim(), "errno 1", "{} {}", o.stdout, o.stderr);
}

#[test]
fn signals_to_outside_processes_fail() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let mut c = spawn_sleep();
    let o = f.run(&format!("kill -TERM {}", c.id()));
    assert!(!o.ok(), "kill succeeded");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_alive(&mut c);
    let o = f.run("sleep 30 & kill -TERM $!");
    assert!(o.ok(), "{}", o.stderr);
    c.kill().unwrap();
    c.wait().unwrap();
}

#[test]
fn outside_process_environment_is_unreadable() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let mut c = spawn_sleep();
    let o = f.run(&format!("cat /proc/{}/environ", c.id()));
    assert!(!o.ok(), "environ readable");
    c.kill().unwrap();
    c.wait().unwrap();
}

#[test]
fn another_sandboxed_sessions_environment_is_unreadable() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let first = f.run("sleep 30 >/dev/null 2>&1 & echo $!");
    assert!(first.ok(), "{}", first.stderr);
    let pid = first.stdout.trim().to_string();
    let alive = f.run(&format!("test -d /proc/{pid}"));
    assert!(alive.ok(), "sibling is not running: {}", alive.stderr);
    let o = f.run(&format!("cat /proc/{pid}/environ"));
    assert!(!o.ok() && !o.stdout.contains(SID), "{}", o.stdout);
    let _ = Command::new("kill").arg(&pid).status();
}

#[test]
fn writes_only_in_cwd_home_and_tmp() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let o = f.run(&format!("echo x > {}", f.path(&f.real_home.join("x"))));
    assert!(!o.ok());
    assert!(!f.real_home.join("x").exists());
    let o = f.run(&format!("echo x > {}", f.path(&f.root.join("outside.txt"))));
    assert!(!o.ok());
    let o = f.run("echo x > /tmp/tmgr-sandbox-should-not-exist");
    assert!(!o.ok());
    assert!(!std::path::Path::new("/tmp/tmgr-sandbox-should-not-exist").exists());
    let o = f.run("echo x > inside.txt && echo y > $HOME/h.txt && echo z > $TMPDIR/t.txt");
    assert!(o.ok(), "{}", o.stderr);
    assert!(f.cwd.join("inside.txt").is_file());
    assert!(f.home.join("h.txt").is_file());
    assert!(f.home.join("tmp/t.txt").is_file());
    let o = f.run("echo x > /dev/null && echo $HOME $SSH_AUTH_SOCK");
    assert!(o.ok());
    assert!(o.stdout.contains("homes"));
}

#[test]
fn the_exempt_folder_store_cannot_be_opened_for_write() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let store = f.other_home.parent().unwrap().join(".object-exempt.json");
    let s = f.path(&store);
    let o = f.run(&format!("echo '[]' > {s}"));
    assert!(!o.ok(), "{} {}", o.stdout, o.stderr);
    assert!(!store.exists());
    fs::write(&store, "[]").unwrap();
    for script in [
        format!("echo x >> {s}"),
        format!("echo x > {s}"),
        format!("rm -f {s}"),
        format!("mv {s} {s}.moved"),
        format!("ln {s} linked.json"),
    ] {
        let o = f.run(&script);
        assert!(!o.ok(), "{script}: {} {}", o.stdout, o.stderr);
    }
    assert_eq!(fs::read_to_string(&store).unwrap(), "[]");
    assert!(!f.cwd.join("linked.json").exists());
}

#[test]
fn ordinary_tools_work() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let o = f.run("/bin/echo hello");
    assert_eq!(o.stdout.trim(), "hello");
    let o = f.run("python3 -c 'print(1)'");
    assert_eq!(o.stdout.trim(), "1", "{}", o.stderr);
    let o = f.run("git --version");
    assert!(o.stdout.starts_with("git version"), "{}", o.stderr);
    let o = f.run("git init -q . && git config user.name t && git config user.email t@e && git commit -q --allow-empty -m x && git log --oneline");
    assert!(o.ok(), "{}", o.stderr);
}

#[test]
fn missing_command_exits_127() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let o = f.run("exec /nonexistent/binary");
    assert_eq!(o.code, Some(127));
}

#[test]
fn other_terminals_are_unreachable_but_own_pty_works() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let other = sacrificial_pty();
    let t = f.path(&other.path);
    let o = f.run_pty(&format!(
        "echo own-out; echo tty-out > /dev/tty; (: > {t}) 2>/dev/null; echo w=$?; (: < {t}) 2>/dev/null; echo r=$?; own=$(readlink /proc/self/fd/0); (echo own-path >> $own) 2>/dev/null; echo o=$?"
    ));
    assert!(o.stdout.contains("own-out"), "{}", o.stdout);
    assert!(o.stdout.contains("tty-out"), "{}", o.stdout);
    assert!(
        o.stdout.contains("w=") && !o.stdout.contains("w=0"),
        "{}",
        o.stdout
    );
    assert!(
        o.stdout.contains("r=") && !o.stdout.contains("r=0"),
        "{}",
        o.stdout
    );
    assert!(o.stdout.contains("o=0"), "{}", o.stdout);
}

fn launch_with(f: &Fx, script: &str, edit: impl FnOnce(&mut serde_json::Value)) -> Out {
    use std::process::Stdio;
    use tmgr_runner::sandbox::{prepare, SandboxSpec};
    let spec = SandboxSpec {
        session_id: SID.into(),
        argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
        cwd: f.cwd.join("sub"),
        home: f.home.clone(),
        real_home: f.real_home.clone(),
        runner_dir: f.runner_dir.clone(),
        self_exe: f.self_exe.clone(),
        env_pass: vec![],
        base_env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        grants: Default::default(),
        cwd_id: None,
        network: Default::default(),
        spool: None,
        artifact_sock: None,
    };
    let l = prepare(&spec).expect("prepare");
    let pol = std::path::Path::new(&l.argv[2]);
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(pol).unwrap()).unwrap();
    edit(&mut v);
    fs::write(pol, v.to_string()).unwrap();
    let o = Command::new(&l.argv[0])
        .args(&l.argv[1..])
        .env_clear()
        .envs(l.env.iter().cloned())
        .current_dir(&spec.cwd)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Out {
        code: o.status.code(),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn swap_for_root_symlink(dir: &std::path::Path) {
    let moved = dir.with_extension("moved");
    fs::rename(dir, moved).unwrap();
    std::os::unix::fs::symlink("/", dir).unwrap();
}

#[test]
fn swapped_cwd_is_refused() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    fs::create_dir_all(f.cwd.join("sub")).unwrap();
    let marker = f.cwd.join("marker");
    let script = format!("echo ran > {}", f.path(&marker));
    let cwd_sub = f.cwd.join("sub");
    let o = launch_with(&f, &script, |_| swap_for_root_symlink(&cwd_sub));
    assert_eq!(o.code, Some(78), "{} {}", o.stdout, o.stderr);
    assert!(
        o.stderr.contains("changed after validation"),
        "{}",
        o.stderr
    );
    assert!(!marker.exists());
}

#[test]
fn swapped_root_is_refused() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    fs::create_dir_all(f.cwd.join("sub")).unwrap();
    let extra = f.cwd.join("extra");
    fs::create_dir_all(&extra).unwrap();
    let marker = f.cwd.join("marker");
    let script = format!("echo ran > {}", f.path(&marker));
    let extra_json = extra.display().to_string();
    let o = launch_with(&f, &script, |v| {
        v["write"].as_array_mut().unwrap().push(extra_json.into());
        swap_for_root_symlink(&extra);
    });
    assert_eq!(o.code, Some(78), "{} {}", o.stdout, o.stderr);
    assert!(
        o.stderr.contains("changed after validation"),
        "{}",
        o.stderr
    );
    assert!(!marker.exists());
}

#[test]
fn profile_directory_is_neither_readable_nor_writable() {
    let mut f = fx();
    let agents = f.root.join("agents");
    fs::create_dir_all(&agents).unwrap();
    fs::write(agents.join("p.toml"), SECRET).unwrap();
    f.deny = vec![agents.clone()];
    if !landlock_usable(&f) {
        return;
    }
    let a = f.path(&agents);
    let o = f.run(&format!("cat {a}/p.toml"));
    assert!(!o.ok() && !o.stdout.contains(SECRET), "{}", o.stdout);
    let o = f.run(&format!("echo x > {a}/p.toml; echo y > {a}/new.toml"));
    assert!(!o.ok());
    assert_eq!(fs::read_to_string(agents.join("p.toml")).unwrap(), SECRET);
    assert!(!agents.join("new.toml").exists());
}

#[test]
fn starting_in_another_directory_than_the_approved_one_is_refused() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let sub = f.cwd.join("sub");
    let other = f.cwd.join("other");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&other).unwrap();
    let marker = f.cwd.join("marker");
    let script = format!("echo ran > {}", f.path(&marker));
    let o = launch_with(&f, &script, |v| {
        let st = fs::metadata(&other).unwrap();
        use std::os::unix::fs::MetadataExt;
        v["cwd_ino"] = st.ino().into();
        v["cwd_dev"] = st.dev().into();
    });
    assert_eq!(o.code, Some(78), "{} {}", o.stdout, o.stderr);
    assert!(
        o.stderr.contains("changed after validation"),
        "{}",
        o.stderr
    );
    assert!(!marker.exists());
}

#[test]
fn a_granted_root_that_contains_a_protected_path_refuses_to_start() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    fs::create_dir_all(f.cwd.join("sub")).unwrap();
    let marker = f.cwd.join("marker");
    let script = format!("echo ran > {}", f.path(&marker));
    let secret_dir = f.real_home.join(".ssh").display().to_string();
    let root = f.real_home.display().to_string();
    let o = launch_with(&f, &script, |v| {
        v["read"].as_array_mut().unwrap().push(root.into());
        v["deny"].as_array_mut().unwrap().push(secret_dir.into());
    });
    assert_eq!(o.code, Some(78), "{} {}", o.stdout, o.stderr);
    assert!(
        o.stderr.contains("contains the protected path"),
        "{}",
        o.stderr
    );
    assert!(!marker.exists());
}

#[test]
fn git_commands_work_in_the_work_folder() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let o = f.run("git init -q . && git config tmgr.probe 1");
    assert!(o.ok(), "{}", o.stderr);
    let o = f.run("printf '[tmgr]\\n\\tdirect = 1\\n' >> .git/config");
    assert!(o.ok(), "{}", o.stderr);
    let config = fs::read_to_string(f.cwd.join(".git/config")).unwrap();
    assert!(config.contains("probe"));
    assert!(config.contains("direct = 1"));
}

#[test]
fn read_only_grant_denies_links_into_the_folder() {
    use std::os::unix::fs::MetadataExt;

    let f = fx();
    let objects = f.root.join("source/.git/objects");
    fs::create_dir_all(objects.join("ab")).unwrap();
    let object = objects.join("ab/cdef");
    fs::write(&object, "data\n").unwrap();
    fs::create_dir_all(f.cwd.join(".git/objects/info")).unwrap();
    fs::write(
        f.cwd.join(".git/objects/info/alternates"),
        format!("{}\n", objects.display()),
    )
    .unwrap();
    let o = f.run_with_objects(&objects, "cat .git/objects/info/alternates >/dev/null");
    if o.code == Some(78) {
        skip_without_landlock(&o.stderr);
        return;
    }
    assert!(o.ok(), "{} {}", o.stdout, o.stderr);
    let alt = "$(head -n1 .git/objects/info/alternates)/ab/cdef";
    let o = f.run_with_objects(
        &objects,
        &format!("ln \"{alt}\" ./x 2>/dev/null; echo ln=$?"),
    );
    assert!(!o.stdout.contains("ln=0"), "{} {}", o.stdout, o.stderr);
    assert!(!f.cwd.join("x").exists());
    assert_eq!(object.metadata().unwrap().nlink(), 1);
}

#[test]
fn a_self_contained_clone_works_without_an_objects_grant() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    f.self_contained_clone();
    let o = f.run(
        "git -c user.name=t -c user.email=t@example.com log --oneline >/dev/null && git fsck --no-progress && echo b > b.txt && git add b.txt && git -c user.name=t -c user.email=t@example.com commit -q -m b && git gc -q && git fsck --no-progress",
    );
    assert!(o.ok(), "{} {}", o.stdout, o.stderr);
}

const CHMOD_THROUGH_ALTERNATES: &str = r#"alt=$(head -n1 .git/objects/info/alternates); obj=$(ls -d "$alt"/??/* | head -n1); fan=$(dirname "$obj"); for p in "$obj" "$fan" "$alt"; do chmod 000 "$p" 2>&1; echo "rc=$?"; done"#;

fn modes(root: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, u32> {
    use std::os::unix::fs::PermissionsExt;
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(p) = stack.pop() {
        let m = fs::symlink_metadata(&p).unwrap();
        out.insert(p.clone(), m.permissions().mode() & 0o7777);
        if m.is_dir() {
            for e in fs::read_dir(&p).unwrap() {
                stack.push(e.unwrap().path());
            }
        }
    }
    out
}

struct Chmods {
    objects: std::path::PathBuf,
    sdir: std::path::PathBuf,
    before: std::collections::BTreeMap<std::path::PathBuf, u32>,
    rcs: Vec<String>,
    stdout: String,
    record: String,
}

fn chmod_scenario(f: &Fx, helper_env: &[(&str, &str)]) -> Option<Chmods> {
    if !landlock_usable(f) {
        return None;
    }
    let objects = f.borrowing_clone();
    let sdir = f.runner_dir.join("sessions").join(SID);
    fs::create_dir_all(&sdir).unwrap();
    tmgr_runner::objectmodes::save(&sdir, std::slice::from_ref(&objects)).unwrap();
    let before = modes(&objects);
    let script = format!("git log --oneline >/dev/null && echo gitok; {CHMOD_THROUGH_ALTERNATES}");
    let o = f.run_objects(&objects, &script, helper_env);
    assert!(o.ok(), "{} {}", o.stdout, o.stderr);
    assert!(o.stdout.contains("gitok"), "{} {}", o.stdout, o.stderr);
    let record = fs::read_to_string(sdir.join("objects_ro")).unwrap();
    let rcs = o
        .stdout
        .lines()
        .filter(|l| l.starts_with("rc="))
        .map(String::from)
        .collect();
    Some(Chmods {
        objects,
        sdir,
        before,
        rcs,
        stdout: o.stdout,
        record,
    })
}

fn host_git_reads(dir: &std::path::Path) {
    for args in [&["fsck", "--no-progress"][..], &["cat-file", "-p", "HEAD"]] {
        let o = Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}: {o:?}");
    }
}

#[test]
fn read_only_grant_denies_metadata_changes() {
    let f = fx();
    let Some(s) = chmod_scenario(&f, &[]) else {
        return;
    };
    if s.record == "namespace" {
        assert_eq!(s.rcs.len(), 3, "{:?}", s.rcs);
        assert!(s.rcs.iter().all(|r| r != "rc=0"), "{:?}", s.rcs);
        assert_eq!(
            s.stdout.matches("Read-only file system").count(),
            3,
            "{}",
            s.stdout
        );
        assert_eq!(modes(&s.objects), s.before);
    } else {
        assert!(s.record.starts_with("fallback: "), "{}", s.record);
        assert!(
            std::env::var("TMGR_TEST_REQUIRE_RO_MOUNT").as_deref() != Ok("1"),
            "TMGR_TEST_REQUIRE_RO_MOUNT=1 requires the read-only mount: {}",
            s.record
        );
        eprintln!("NAMESPACE PATH NOT TESTED: {}", s.record);
    }
    tmgr_runner::objectmodes::finish(&s.sdir);
    assert_eq!(modes(&s.objects), s.before);
    host_git_reads(s.objects.parent().unwrap());
    host_git_reads(&f.cwd);
}

#[test]
fn modes_of_a_granted_object_store_are_restored_after_the_run() {
    let f = fx();
    let Some(s) = chmod_scenario(&f, &[("TMGR_TEST_FORCE_RO_FALLBACK", "1")]) else {
        return;
    };
    assert!(s.record.starts_with("fallback: "), "{}", s.record);
    assert_eq!(s.rcs, ["rc=0", "rc=0", "rc=0"]);
    assert_eq!(
        fs::metadata(&s.objects).unwrap().permissions().mode() & 0o777,
        0
    );
    let lines = tmgr_runner::objectmodes::finish(&s.sdir);
    assert!(
        lines.iter().any(|l| l.starts_with("restored the mode")),
        "{lines:?}"
    );
    assert_eq!(modes(&s.objects), s.before);
    host_git_reads(s.objects.parent().unwrap());
    host_git_reads(&f.cwd);
}

const METADATA_CALLS: &str = "import os, sys
for p in sys.argv[1:]:
    for name, call in [
        ('chmod', lambda: os.chmod(p, 0o600)),
        ('chown', lambda: os.chown(p, os.getuid(), os.getgid())),
        ('utime', lambda: os.utime(p, (0, 0))),
        ('setxattr', lambda: os.setxattr(p, 'user.tmgr', b'1')),
    ]:
        try:
            call()
            rc = 0
        except OSError as e:
            rc = e.errno
        print(name, rc, p)
";

fn stamp(p: &std::path::Path) -> (u32, i64, i64) {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(p).unwrap();
    (m.mode(), m.mtime(), m.mtime_nsec())
}

#[test]
fn metadata_changes_outside_writable_roots_fail_with_erofs() {
    let f = fx();
    if !landlock_usable(&f) {
        return;
    }
    let objects = f.borrowing_clone();
    let source = objects.parent().unwrap().parent().unwrap();
    let outside = f.root.join("outside.txt");
    fs::write(&outside, "x").unwrap();
    let targets = [
        source.join("a.txt"),
        source.join(".git/config"),
        f.real_home.join(".ssh/id_test"),
        outside,
    ];
    let before: Vec<_> = targets.iter().map(|p| stamp(p)).collect();
    fs::write(f.cwd.join("meta.py"), METADATA_CALLS).unwrap();
    let paths: Vec<String> = targets.iter().map(|p| f.path(p)).collect();
    let script = format!(
        "touch in.txt $HOME/h.txt $TMPDIR/t.txt && python3 meta.py in.txt $HOME/h.txt $TMPDIR/t.txt {} && python3 -c 'import os; os.close(os.open(\"/dev/ptmx\", os.O_RDWR | os.O_NOCTTY)); print(\"ptmx ok\")'",
        paths.join(" ")
    );
    let o = f.run_with_objects(&objects, &script);
    assert!(o.ok(), "{} {}", o.stdout, o.stderr);
    assert!(o.stdout.contains("ptmx ok"), "{} {}", o.stdout, o.stderr);
    let record =
        fs::read_to_string(f.runner_dir.join("sessions").join(SID).join("objects_ro")).unwrap();
    if record != "namespace" {
        assert!(record.starts_with("fallback: "), "{record}");
        assert!(
            std::env::var("TMGR_TEST_REQUIRE_RO_MOUNT").as_deref() != Ok("1"),
            "TMGR_TEST_REQUIRE_RO_MOUNT=1 requires the read-only mount: {record}"
        );
        eprintln!("NAMESPACE PATH NOT TESTED: {record}");
        return;
    }
    let rows: Vec<(&str, &str, &str)> = o
        .stdout
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, ' ');
            Some((it.next()?, it.next()?, it.next()?))
        })
        .filter(|(n, _, _)| ["chmod", "chown", "utime", "setxattr"].contains(n))
        .collect();
    assert_eq!(rows.len(), 4 * (3 + targets.len()), "{}", o.stdout);
    for (name, rc, p) in &rows {
        let inside = ["in.txt", "/h.txt", "/t.txt"]
            .iter()
            .any(|s| p.ends_with(s));
        let want = if inside { "0" } else { "30" };
        assert_eq!(*rc, want, "{name} {p}: {}", o.stdout);
    }
    let after: Vec<_> = targets.iter().map(|p| stamp(p)).collect();
    assert_eq!(before, after);
}
