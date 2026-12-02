#![cfg(target_os = "macos")]
mod common;

use common::*;
use std::fs;
use std::os::unix::net::UnixListener;
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

fn fx() -> Fx {
    fixture("/usr/bin/true")
}

const CONNECT: &str = "use Socket; socket(S, PF_UNIX, SOCK_STREAM, 0); if (connect(S, sockaddr_un($ARGV[0]))) { print qq(connected\\n) } else { print qq(errno=).($!+0).qq(\\n) }";

#[test]
fn secrets_are_unreadable() {
    let f = fx();
    for p in [
        f.real_home.join(".ssh/id_test"),
        f.runner_dir.join("client.secret"),
        f.other_home.join("notes.txt"),
    ] {
        let o = f.run(&format!("cat {}", f.path(&p)));
        assert!(!o.ok() && !o.stdout.contains(SECRET), "{}", p.display());
    }
}

#[test]
fn runner_socket_connect_is_blocked() {
    let f = fx();
    let sock = f.runner_dir.join("r.sock");
    let _l = UnixListener::bind(&sock).unwrap();
    let s = f.path(&sock);
    let outside = Command::new("perl")
        .args(["-e", CONNECT, &s])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&outside.stdout).trim(), "connected");
    let o = f.run(&format!("perl -e '{CONNECT}' {s}"));
    assert_eq!(o.stdout.trim(), "errno=1", "{} {}", o.stdout, o.stderr);
}

#[test]
fn writes_only_in_cwd_and_home() {
    let f = fx();
    let o = f.run(&format!("echo x > {}", f.path(&f.real_home.join("x"))));
    assert!(!o.ok());
    assert!(!f.real_home.join("x").exists());
    let o = f.run("echo x > inside.txt && echo y > $HOME/h.txt && echo z > $TMPDIR/t.txt");
    assert!(o.ok(), "{}", o.stderr);
    assert!(f.cwd.join("inside.txt").is_file());
    assert!(f.home.join("h.txt").is_file());
    let o = f.run("echo x > /dev/null");
    assert!(o.ok());
}

#[test]
fn a_file_outside_cannot_be_hardlinked_into_the_cwd_and_written_through() {
    let f = fx();
    let outside = f.root.join("outside");
    fs::create_dir(&outside).unwrap();
    let victim = outside.join("victim.txt");
    fs::write(&victim, "original\n").unwrap();
    let v = f.path(&victim);
    let o = f.run(&format!("cat {v}"));
    assert!(
        o.ok() && o.stdout == "original\n",
        "{} {}",
        o.stdout,
        o.stderr
    );
    let o = f.run(&format!("ln {v} linked.txt"));
    assert!(!o.ok(), "ln succeeded: {} {}", o.stdout, o.stderr);
    assert!(!f.cwd.join("linked.txt").exists(), "{}", o.stderr);
    assert_eq!(fs::read_to_string(&victim).unwrap(), "original\n");
    let o = f.run("echo a > a.txt && ln a.txt b.txt && echo b >> b.txt");
    assert!(o.ok(), "{}", o.stderr);
    assert_eq!(fs::read_to_string(f.cwd.join("a.txt")).unwrap(), "a\nb\n");
}

#[test]
fn the_session_temp_dir_is_private_and_writable_and_the_shared_tmp_is_not() {
    let f = fx();
    let o =
        f.run("d=$(mktemp -d \"$TMPDIR/probe.XXXXXX\") && echo ok > \"$d/x\" && echo \"$d\"; echo \"$CLAUDE_CODE_TMPDIR\"");
    assert!(o.ok(), "{} {}", o.stdout, o.stderr);
    let lines: Vec<&str> = o.stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{} {}", o.stdout, o.stderr);
    assert!(lines[0].starts_with(&f.path(&f.home)), "{}", o.stdout);
    assert_eq!(lines[1], f.path(&f.home.join("tmp")), "{}", o.stdout);
    let o = f.run("mkdir /private/tmp/claude-tm-probe");
    assert!(!o.ok());
    assert!(!std::path::Path::new("/private/tmp/claude-tm-probe").exists());
}

#[test]
fn signals_to_outside_processes_fail() {
    let f = fx();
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
fn ordinary_tools_work() {
    let f = fx();
    let o = f.run("/bin/echo hello");
    assert_eq!(o.stdout.trim(), "hello");
    let o = f.run("git --version");
    assert!(o.stdout.starts_with("git version"), "{}", o.stderr);
    let _ = fs::metadata(&f.cwd);
}

#[test]
fn other_terminals_are_unreachable_but_own_pty_works() {
    let f = fx();
    let other = sacrificial_pty();
    let t = f.path(&other.path);
    let o = f.run_pty(&format!(
        "echo own-out; echo tty-out > /dev/tty; (: > {t}) 2>/dev/null; echo w=$?; (: < {t}) 2>/dev/null; echo r=$?"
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
    if std::path::Path::new("/dev/ttyp0").exists() {
        let o = f.run(
            "perl -e 'use Fcntl; if (sysopen(F, \"/dev/ttyp0\", O_RDONLY|O_NONBLOCK|O_NOCTTY)) { print qq(opened\\n) } else { print qq(errno=).($!+0).qq(\\n) }'",
        );
        assert_eq!(o.stdout.trim(), "errno=1", "{} {}", o.stdout, o.stderr);
    } else {
        println!("note: /dev/ttyp0 does not exist, legacy slave assertion skipped");
    }
}

#[test]
fn home_parent_is_stat_able_but_not_listable() {
    let f = fx();
    let parent = f.path(f.home.parent().unwrap());
    let o = f.run(&format!("stat -f %p {parent} >/dev/null && echo statted"));
    assert!(o.stdout.contains("statted"), "{}", o.stderr);
    let o = f.run(&format!("ls {parent}"));
    assert!(!o.ok() && !o.stdout.contains("s_"), "{}", o.stdout);
    let o = f.run(&format!("cat {}", f.path(&f.other_home.join("notes.txt"))));
    assert!(!o.ok() && !o.stdout.contains(SECRET));
}

#[test]
fn profile_directory_is_neither_readable_nor_writable() {
    let mut f = fx();
    let agents = f.root.join("agents");
    fs::create_dir_all(&agents).unwrap();
    fs::write(agents.join("p.toml"), SECRET).unwrap();
    f.deny = vec![agents.clone()];

    let a = f.path(&agents);
    let o = f.run(&format!("cat {a}/p.toml"));
    assert!(!o.ok() && !o.stdout.contains(SECRET), "{}", o.stdout);
    let o = f.run(&format!("echo x > {a}/p.toml; echo y > {a}/new.toml"));
    assert!(!o.ok());
    assert_eq!(fs::read_to_string(agents.join("p.toml")).unwrap(), SECRET);
    assert!(!agents.join("new.toml").exists());
}

static KEYCHAIN_LOCK: Mutex<()> = Mutex::new(());

fn security(args: &[&str]) -> std::process::Output {
    Command::new("/usr/bin/security")
        .args(args)
        .output()
        .unwrap()
}

fn user_keychains() -> Vec<String> {
    let o = security(&["list-keychains", "-d", "user"]);
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| l.trim().trim_matches('"').to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

struct TempKeychains {
    saved: Vec<String>,
    created: Vec<std::path::PathBuf>,
    service: String,
    _lock: MutexGuard<'static, ()>,
}

impl TempKeychains {
    fn new() -> Self {
        let lock = KEYCHAIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Self {
            saved: user_keychains(),
            created: Vec::new(),
            service: format!("dev.tmgr.cli.sandbox-test.{}", random_password()),
            _lock: lock,
        }
    }

    fn create(&mut self, path: &std::path::Path, password: &str) {
        let service = self.service.clone();
        self.create_with(path, password, &service);
    }

    fn create_with(&mut self, path: &std::path::Path, password: &str, service: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let p = path.to_str().unwrap();
        self.created.push(path.to_path_buf());
        let o = security(&["create-keychain", "-p", password, p]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let o = security(&["unlock-keychain", "-p", password, p]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let o = security(&[
            "add-generic-password",
            "-s",
            service,
            "-a",
            "test",
            "-w",
            SECRET,
            p,
        ]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}

impl Drop for TempKeychains {
    fn drop(&mut self) {
        for p in &self.created {
            let _ = security(&["delete-keychain", p.to_str().unwrap()]);
        }
        let mut args = vec!["list-keychains", "-d", "user", "-s"];
        args.extend(self.saved.iter().map(String::as_str));
        let _ = security(&args);
    }
}

fn random_password() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{nanos:x}{:x}", std::process::id())
}

#[test]
fn a_keychain_under_the_real_home_cannot_be_read_by_path_but_one_in_the_session_can() {
    let f = fx();
    assert_ne!(f.home, f.real_home);
    assert!(!f.home.starts_with(&f.real_home));
    let mut kcs = TempKeychains::new();
    let password = random_password();
    let denied = f.real_home.join("Library/Keychains/tmgr-test.keychain-db");
    let allowed = f.cwd.join("tmgr-allowed.keychain-db");
    kcs.create(&denied, &password);
    kcs.create(&allowed, &password);

    let service = kcs.service.clone();
    let read = |path: &std::path::Path| {
        format!(
            "/usr/bin/security find-generic-password -s {service} -w {}",
            f.path(path)
        )
    };
    let outside = security(&[
        "find-generic-password",
        "-s",
        &service,
        "-w",
        denied.to_str().unwrap(),
    ]);
    assert!(
        outside.status.success() && String::from_utf8_lossy(&outside.stdout).trim() == SECRET,
        "control failed: {}",
        String::from_utf8_lossy(&outside.stderr)
    );

    let inside_allowed = f.run(&read(&allowed));
    assert!(
        inside_allowed.ok() && inside_allowed.stdout.trim() == SECRET,
        "the sandbox cannot run security at all, the test would prove nothing: {} {}",
        inside_allowed.stdout,
        inside_allowed.stderr
    );

    let inside = f.run(&read(&denied));
    assert!(
        !inside.ok() && !inside.stdout.contains(SECRET),
        "sandboxed run read a keychain under the real home: {} {}",
        inside.stdout,
        inside.stderr
    );
}

#[test]
fn a_session_cannot_reach_the_default_keychains_the_tmgr_token_or_the_runner_socket() {
    let f = fx();
    let mut kcs = TempKeychains::new();
    let password = random_password();
    let service = format!("{}.default", kcs.service);
    let control_service = format!("{}.control", kcs.service);
    let on_list = f
        .real_home
        .join("Library/Keychains/tmgr-orchestrator.keychain-db");
    let allowed = f.cwd.join("tmgr-allowed.keychain-db");
    kcs.create_with(&on_list, &password, &service);
    kcs.create_with(&allowed, &password, &control_service);
    let mut list: Vec<&str> = vec!["list-keychains", "-d", "user", "-s"];
    list.extend(kcs.saved.iter().map(String::as_str));
    list.push(on_list.to_str().unwrap());
    let o = security(&list);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

    let default_lookup = format!("/usr/bin/security find-generic-password -s {service} -w");
    let outside = security(&["find-generic-password", "-s", &service, "-w"]);
    assert!(
        outside.status.success() && String::from_utf8_lossy(&outside.stdout).trim() == SECRET,
        "control failed, the item is not on the default search list: {}",
        String::from_utf8_lossy(&outside.stderr)
    );
    let control = f.run(&format!(
        "/usr/bin/security find-generic-password -s {control_service} -w {}",
        f.path(&allowed)
    ));
    assert!(
        control.ok() && control.stdout.trim() == SECRET,
        "the sandbox cannot run security at all, the test would prove nothing: {} {}",
        control.stdout,
        control.stderr
    );
    let inside = f.run(&default_lookup);
    assert!(
        !inside.ok() && !inside.stdout.contains(SECRET),
        "a session read a keychain item through the default search list: {} {}",
        inside.stdout,
        inside.stderr
    );

    let tmgr_dir = f.real_home.join(".config/tmgr");
    fs::create_dir_all(&tmgr_dir).unwrap();
    let token = tmgr_dir.join("token");
    fs::write(&token, SECRET).unwrap();
    assert_eq!(fs::read_to_string(&token).unwrap(), SECRET);
    let o = f.run(&format!("cat {}", f.path(&token)));
    assert!(
        !o.ok() && !o.stdout.contains(SECRET),
        "{} {}",
        o.stdout,
        o.stderr
    );
    let o = f.run(&format!("ls {}", f.path(&tmgr_dir)));
    assert!(
        !o.ok() && !o.stdout.contains("token"),
        "{} {}",
        o.stdout,
        o.stderr
    );

    let sock = f.runner_dir.join("orchestrator.sock");
    let _l = UnixListener::bind(&sock).unwrap();
    let s = f.path(&sock);
    let outside = Command::new("perl")
        .args(["-e", CONNECT, &s])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&outside.stdout).trim(), "connected");
    let o = f.run(&format!("perl -e '{CONNECT}' {s}"));
    assert_eq!(o.stdout.trim(), "errno=1", "{} {}", o.stdout, o.stderr);
}

#[test]
fn git_commands_work_in_the_work_folder() {
    let f = fx();
    let o = f.run("git init -q . && git config tmgr.probe 1");
    assert!(o.ok(), "{}", o.stderr);
    let o = f.run("printf '[tmgr]\\n\\tdirect = 1\\n' >> .git/config");
    assert!(o.ok(), "{}", o.stderr);
    let config = fs::read_to_string(f.cwd.join(".git/config")).unwrap();
    assert!(config.contains("probe"));
    assert!(config.contains("direct = 1"));
}

#[test]
fn read_only_grant_denies_metadata_changes() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::process::Stdio;
    use tmgr_runner::sandbox::{prepare, Grants, Network, SandboxSpec};

    let f = fx();
    let objects = f.root.join("source/.git/objects");
    fs::create_dir_all(objects.join("ab")).unwrap();
    let object = objects.join("ab/cdef");
    fs::write(&object, "data\n").unwrap();
    fs::set_permissions(&object, fs::Permissions::from_mode(0o444)).unwrap();
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::open(&object).unwrap().set_modified(old).ok();
    let before = fs::metadata(&object).unwrap();

    fs::create_dir_all(f.cwd.join(".git/objects/info")).unwrap();
    fs::write(
        f.cwd.join(".git/objects/info/alternates"),
        format!("{}\n", objects.display()),
    )
    .unwrap();
    let alt = format!("{}/ab/cdef", objects.display());
    let run = |script: &str| {
        let meta = objects.metadata().unwrap();
        let spec = SandboxSpec {
            session_id: SID.into(),
            argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
            cwd: f.cwd.clone(),
            home: f.home.clone(),
            real_home: f.real_home.clone(),
            runner_dir: f.runner_dir.clone(),
            self_exe: f.self_exe.clone(),
            env_pass: vec![],
            base_env: vec![("PATH".into(), "/usr/bin:/bin:/usr/sbin:/sbin".into())],
            grants: Grants {
                objects_ro: vec![(objects.clone(), (meta.dev(), meta.ino()))],
                ..Default::default()
            },
            cwd_id: None,
            network: Network::Open,
            spool: None,
            artifact_sock: None,
        };
        let l = prepare(&spec).expect("prepare");
        let o = Command::new(&l.argv[0])
            .args(&l.argv[1..])
            .env_clear()
            .envs(l.env.iter().cloned())
            .current_dir(&l.cwd)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stdout).into_owned(),
        )
    };

    let (code, out) = run(&format!("cat '{alt}'"));
    assert_eq!((code, out.as_str()), (Some(0), "data\n"));
    let (_, out) = run(&format!(
        "chmod 600 '{alt}' 2>/dev/null; echo chmod=$?; touch '{alt}' 2>/dev/null; echo touch=$?"
    ));
    assert!(out.contains("chmod=1"), "{out}");
    assert!(out.contains("touch=1"), "{out}");
    let after = fs::metadata(&object).unwrap();
    assert_eq!(after.mode(), before.mode());
    assert_eq!(after.mtime(), before.mtime());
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
    f.self_contained_clone();
    let o = f.run(
        "git -c user.name=t -c user.email=t@example.com log --oneline >/dev/null && git fsck --no-progress && echo b > b.txt && git add b.txt && git -c user.name=t -c user.email=t@example.com commit -q -m b && git gc -q && git fsck --no-progress",
    );
    assert!(o.ok(), "{} {}", o.stdout, o.stderr);
}

#[test]
fn sandbox_allows_only_own_artifact_socket_and_denies_runner_dir_and_siblings() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::process::Stdio;
    use tmgr_runner::sandbox::{prepare, Network, SandboxSpec};

    let f = fx();
    let own_dir = f.runner_dir.join("a").join(SID);
    let other_dir = f.runner_dir.join("a").join("s_other00001");
    let chat_dir = f.runner_dir.join("chat");
    for d in [&own_dir, &other_dir, &chat_dir] {
        fs::create_dir_all(d).unwrap();
        fs::set_permissions(d, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let own_sock = own_dir.join("s");
    let own_tok = own_dir.join("t");
    let other_sock = other_dir.join("s");
    let other_tok = other_dir.join("t");
    let runner_sock = f.runner_dir.join("r.sock");
    let machine_id = chat_dir.join("machine-id");

    let _l_own = UnixListener::bind(&own_sock).unwrap();
    let _l_other = UnixListener::bind(&other_sock).unwrap();
    let _l_runner = UnixListener::bind(&runner_sock).unwrap();
    fs::write(&own_tok, "own-secret").unwrap();
    fs::write(&other_tok, "other-secret").unwrap();
    fs::write(&machine_id, "mx_0123456789abcdef").unwrap();

    // Symlink in writable home pointing to another session's socket must still be denied.
    fs::create_dir_all(&f.home).unwrap();
    let home_link = f.home.join("evil.sock");
    std::os::unix::fs::symlink(&other_sock, &home_link).unwrap();

    let script = format!(
        r#"
use strict;
use warnings;
use Socket;

sub can_connect {{
    my ($p) = @_;
    socket(my $s, PF_UNIX, SOCK_STREAM, 0) or return 0;
    my $ok = connect($s, sockaddr_un($p)) ? 1 : 0;
    close($s);
    return $ok;
}}

sub can_read {{
    my ($p) = @_;
    open(my $fh, '<', $p) or return 0;
    local $/;
    my $d = <$fh>;
    close($fh);
    return defined($d) ? 1 : 0;
}}

sub can_listdir {{
    my ($p) = @_;
    opendir(my $dh, $p) or return 0;
    my @e = readdir($dh);
    closedir($dh);
    return scalar(@e) > 0 ? 1 : 0;
}}

($ENV{{TMGR_ARTIFACT_SOCK}} // '') eq '{own_sock}' or die 'bad TMGR_ARTIFACT_SOCK';
can_read('{own_tok}') or die 'must read own token';
can_connect('{own_sock}') or die 'must connect to own artifact socket';
!can_connect('{other_sock}') or die 'must NOT connect to sibling artifact socket';
!can_connect('{home_link}') or die 'must NOT bypass via symlink in home';
!can_connect('{runner_sock}') or die 'must NOT connect to runner.sock';
!can_read('{other_tok}') or die 'must NOT read sibling token';
!can_read('{machine_id}') or die 'must NOT read machine-id';
!can_listdir('{a_dir}') or die 'must NOT list runner_dir/a';
!can_listdir('{own_dir}') or die 'must NOT list runner_dir/a/<sid>';
!unlink('{own_sock}') or die 'must NOT unlink own artifact socket';
print "ALL_OK\n";
"#,
        own_sock = own_sock.to_str().unwrap(),
        own_tok = own_tok.to_str().unwrap(),
        other_sock = other_sock.to_str().unwrap(),
        other_tok = other_tok.to_str().unwrap(),
        home_link = home_link.to_str().unwrap(),
        runner_sock = runner_sock.to_str().unwrap(),
        machine_id = machine_id.to_str().unwrap(),
        a_dir = f.runner_dir.join("a").to_str().unwrap(),
        own_dir = own_dir.to_str().unwrap(),
    );

    for net in [Network::Open, Network::Restricted { proxy_port: 12345 }] {
        let spec = SandboxSpec {
            session_id: SID.into(),
            argv: vec!["/usr/bin/perl".into(), "-e".into(), script.clone()],
            cwd: f.cwd.clone(),
            home: f.home.clone(),
            real_home: f.real_home.clone(),
            runner_dir: f.runner_dir.clone(),
            self_exe: f.self_exe.clone(),
            env_pass: vec![],
            base_env: vec![("PATH".into(), "/usr/bin:/bin:/usr/sbin:/sbin".into())],
            grants: Default::default(),
            cwd_id: None,
            network: net,
            spool: None,
            artifact_sock: Some(own_sock.clone()),
        };
        let l = prepare(&spec).expect("prepare");
        let o = Command::new(&l.argv[0])
            .args(&l.argv[1..])
            .env_clear()
            .envs(l.env.iter().cloned())
            .current_dir(&l.cwd)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&o.stdout);
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert!(
            o.status.success() && stdout.contains("ALL_OK"),
            "net={net:?} failed: stdout={stdout} stderr={stderr}"
        );
    }

    // Also verify unsandboxed control-plane fence on macOS.
    let spec = SandboxSpec {
        session_id: SID.into(),
        argv: vec!["/usr/bin/perl".into(), "-e".into(), script],
        cwd: f.cwd.clone(),
        home: f.home.clone(),
        real_home: f.real_home.clone(),
        runner_dir: f.runner_dir.clone(),
        self_exe: f.self_exe.clone(),
        env_pass: vec![],
        base_env: vec![("PATH".into(), "/usr/bin:/bin:/usr/sbin:/sbin".into())],
        grants: Default::default(),
        cwd_id: None,
        network: Network::Open,
        spool: None,
        artifact_sock: Some(own_sock.clone()),
    };
    let env = tmgr_runner::sandbox::unsandboxed_env(
        &std::collections::BTreeMap::new(),
        &spec.base_env,
        &spec.real_home,
        SID,
        false,
        Some(&own_sock),
    )
    .unwrap();
    let l = tmgr_runner::sandbox::prepare_unsandboxed(&spec, env).expect("prepare_unsandboxed");
    let o = Command::new(&l.argv[0])
        .args(&l.argv[1..])
        .env_clear()
        .envs(l.env.iter().cloned())
        .current_dir(&l.cwd)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(
        o.status.success() && stdout.contains("ALL_OK"),
        "control-plane failed: stdout={stdout} stderr={stderr}"
    );
}
