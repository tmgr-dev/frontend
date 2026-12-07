#[cfg(test)]
use std::cell::RefCell;
#[cfg(test)]
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CACHE_TTL: Duration = Duration::from_secs(1);

fn base(p: &str) -> &str {
    Path::new(p)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
}

fn by_name(name: &str) -> Option<&'static str> {
    match name {
        "claude" => Some("claude-code"),
        "codex" | "codex.js" => Some("codex"),
        "agy" => Some("agy"),
        "opencode" => Some("opencode"),
        _ => None,
    }
}

fn by_script(path: &str) -> Option<&'static str> {
    if path.contains("@anthropic-ai/claude-code") {
        Some("claude-code")
    } else if path.contains("@openai/codex") {
        Some("codex")
    } else if path.contains("opencode-ai") {
        Some("opencode")
    } else {
        by_name(base(path))
    }
}

pub fn profile_of(exe: &str, argv: &[String]) -> Option<&'static str> {
    let argv0 = argv.first().map_or("", String::as_str);
    if let Some(p) = by_name(base(exe)).or_else(|| by_name(base(argv0))) {
        return Some(p);
    }
    let comps: Vec<_> = Path::new(exe).components().collect();
    let in_versions = comps
        .windows(2)
        .any(|w| w[0].as_os_str() == "claude" && w[1].as_os_str() == "versions");
    if in_versions {
        return Some("claude-code");
    }
    if matches!(base(exe), "node" | "nodejs" | "bun") {
        return argv.get(1).and_then(|a| by_script(a));
    }
    None
}

#[derive(Default)]
pub struct LeaderCache(Mutex<Option<(i32, Instant, Option<&'static str>)>>);

impl LeaderCache {
    pub fn profile(&self, pgid: i32) -> Option<&'static str> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((pg, at, p)) = *g {
            if pg == pgid && at.elapsed() < CACHE_TTL {
                return p;
            }
        }
        let p = leader_profile(pgid);
        *g = Some((pgid, Instant::now(), p));
        p
    }
}

pub fn leader_profile(pid: i32) -> Option<&'static str> {
    let (exe, argv) = process_identity(pid)?;
    profile_of(&exe, &argv)
}

#[cfg(test)]
thread_local! {
    static FAKE: RefCell<HashMap<i32, (String, Vec<String>)>> = RefCell::new(HashMap::new());
}

#[cfg(test)]
pub fn fake_process(pid: i32, exe: &str, argv: &[&str]) {
    FAKE.with(|f| {
        f.borrow_mut().insert(
            pid,
            (
                exe.to_string(),
                argv.iter().map(|s| s.to_string()).collect(),
            ),
        );
    });
}

#[cfg(test)]
fn process_identity(pid: i32) -> Option<(String, Vec<String>)> {
    FAKE.with(|f| f.borrow().get(&pid).cloned())
}

#[cfg(all(not(test), target_os = "linux"))]
fn process_identity(pid: i32) -> Option<(String, Vec<String>)> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let argv = raw
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    Some((exe.to_string_lossy().into_owned(), argv))
}

#[cfg(all(not(test), target_os = "macos"))]
fn process_identity(pid: i32) -> Option<(String, Vec<String>)> {
    process_identity_macos(pid)
}

#[cfg(all(not(test), not(any(target_os = "linux", target_os = "macos"))))]
fn process_identity(_pid: i32) -> Option<(String, Vec<String>)> {
    None
}

#[cfg(target_os = "macos")]
fn process_identity_macos(pid: i32) -> Option<(String, Vec<String>)> {
    let mut path = vec![0u8; 4096];
    let n = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    if n <= 0 {
        return None;
    }
    let exe = String::from_utf8_lossy(&path[..n as usize]).into_owned();
    Some((exe, macos_argv(pid).unwrap_or_default()))
}

#[cfg(target_os = "macos")]
fn macos_argv(pid: i32) -> Option<Vec<String>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut len = 0usize;
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len < 4 {
        return None;
    }
    let mut buf = vec![0u8; len];
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len < 4 {
        return None;
    }
    buf.truncate(len);
    let argc = i32::from_ne_bytes(buf[..4].try_into().ok()?).max(0) as usize;
    let mut rest = buf[4..].split(|b| *b == 0);
    rest.next()?;
    Some(
        rest.skip_while(|a| a.is_empty())
            .take(argc)
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn matcher_table() {
        let cases: &[(&str, &[&str], Option<&str>)] = &[
            (
                "/h/.local/share/claude/versions/2.1.336",
                &["claude"],
                Some("claude-code"),
            ),
            (
                "/h/.local/share/claude/versions/2.1.336",
                &["2.1.336"],
                Some("claude-code"),
            ),
            (
                "/h/.codex/packages/standalone/releases/0.172.0-aarch64-apple-darwin/bin/codex",
                &["codex"],
                Some("codex"),
            ),
            ("/h/.local/bin/agy", &["agy"], Some("agy")),
            ("/h/.opencode/bin/opencode", &["opencode"], Some("opencode")),
            (
                "/usr/local/bin/node",
                &[
                    "node",
                    "/u/lib/node_modules/@anthropic-ai/claude-code/cli.js",
                ],
                Some("claude-code"),
            ),
            (
                "/usr/local/bin/node",
                &["node", "/u/bin/claude"],
                Some("claude-code"),
            ),
            (
                "/usr/local/bin/node",
                &["node", "/u/lib/node_modules/@openai/codex/bin/codex.js"],
                Some("codex"),
            ),
            (
                "/usr/local/bin/node",
                &["node", "/u/lib/node_modules/opencode-ai/bin/opencode"],
                Some("opencode"),
            ),
            ("/bin/zsh", &["-zsh"], None),
            ("/bin/bash", &["bash"], None),
            ("/usr/local/bin/node", &["node", "/srv/app/server.js"], None),
            ("/usr/bin/vim", &["vim", "claude"], None),
        ];
        for (exe, a, want) in cases {
            assert_eq!(profile_of(exe, &argv(a)), *want, "{exe} {a:?}");
        }
    }

    #[test]
    fn leader_cache_identifies_via_the_seam() {
        fake_process(41, "/h/.local/share/claude/versions/2.1.336", &["claude"]);
        fake_process(42, "/bin/zsh", &["-zsh"]);
        let c = LeaderCache::default();
        assert_eq!(c.profile(41), Some("claude-code"));
        assert_eq!(c.profile(42), None);
        assert_eq!(c.profile(43), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_macos_syscalls_read_this_process() {
        let (exe, argv) = process_identity_macos(std::process::id() as i32).unwrap();
        assert!(!exe.is_empty());
        assert!(!argv.is_empty());
    }
}
