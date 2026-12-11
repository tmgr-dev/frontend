use std::collections::BTreeMap;
use std::fs::DirBuilder;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Network {
    #[default]
    Open,
    Restricted {
        proxy_port: u16,
    },
}

pub fn network_restriction_enforced() -> bool {
    cfg!(target_os = "macos")
}

pub struct SandboxSpec {
    pub session_id: String,
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    pub home: PathBuf,
    pub real_home: PathBuf,
    pub runner_dir: PathBuf,
    pub self_exe: PathBuf,
    pub env_pass: Vec<String>,
    pub base_env: Vec<(String, String)>,
    pub grants: Grants,
    pub cwd_id: Option<(u64, u64)>,
    pub network: Network,
    pub spool: Option<PathBuf>,
    pub artifact_sock: Option<PathBuf>,
}

#[derive(Default)]
pub struct Grants {
    pub extra_read: Vec<PathBuf>,
    pub objects_ro: Vec<(PathBuf, (u64, u64))>,
    pub deny: Vec<PathBuf>,
    pub trusted_env_pass: Vec<String>,
    pub env: Vec<(String, String)>,
    pub run_id: bool,
}

pub struct Launch {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub notes: Vec<String>,
}

const ENV_COPY: &[&str] = &[
    "PATH",
    "USER",
    "LOGNAME",
    "LANG",
    "SHELL",
    "TMPDIR",
    "COLORTERM",
    "TERM_PROGRAM",
];

const ENV_BLOCK_EXACT: &[&str] = &[
    "NODE_OPTIONS",
    "NODE_PATH",
    "PYTHONSTARTUP",
    "PYTHONPATH",
    "PYTHONHOME",
    "PERL5OPT",
    "PERL5LIB",
    "RUBYOPT",
    "RUBYLIB",
    "BASH_ENV",
    "ENV",
    "PROMPT_COMMAND",
    "SSH_AUTH_SOCK",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
    "HOME",
    "TERM",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_ASKPASS",
    "GIT_EXEC_PATH",
    "GIT_EXTERNAL_DIFF",
    "GIT_PAGER",
    "GIT_EDITOR",
    "GIT_TEMPLATE_DIR",
    "GIT_PROXY_COMMAND",
];

const ENV_REFUSE_PREFIX: &[&str] = &["LD_", "DYLD_", "TMGR_", "XDG_", "GIT_CONFIG", "GIT_SSH"];

const ENV_OPT_IN_PREFIX: &[&str] = &["AWS_", "GH_", "OPENCODE_"];

const ENV_OPT_IN_CONTAINS: &[&str] = &["TOKEN", "SECRET", "KEY", "PASSWORD"];

const HOME_DENY: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".config/tmgr",
    ".tmgr.dev",
    ".netrc",
    ".docker/config.json",
    ".kube",
    "Library/Keychains",
    "Library/Application Support/dev.tmgr.cli",
    "Library/Application Support/dev.tmgr.desktop/decisions/decisions.db",
    "Library/Application Support/dev.tmgr.desktop/decisions/decisions.db-wal",
    "Library/Application Support/dev.tmgr.desktop/decisions/decisions.db-shm",
    "Library/Application Support/dev.tmgr.desktop/decisions/decisions.db-journal",
    "Library/Application Support/dev.tmgr.desktop/decisions/phone-audit.jsonl",
    "Library/Application Support/dev.tmgr.desktop/decisions/phone-audit.jsonl.1",
    ".local/share/dev.tmgr.desktop/decisions/decisions.db",
    ".local/share/dev.tmgr.desktop/decisions/decisions.db-wal",
    ".local/share/dev.tmgr.desktop/decisions/decisions.db-shm",
    ".local/share/dev.tmgr.desktop/decisions/decisions.db-journal",
    ".local/share/dev.tmgr.desktop/decisions/phone-audit.jsonl",
    ".local/share/dev.tmgr.desktop/decisions/phone-audit.jsonl.1",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Firefox",
    "Library/Safari",
    ".mozilla",
    ".config/google-chrome",
    ".config/chromium",
    ".local/share/keyrings",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".config/gh",
    ".git-credentials",
    ".config/git/credentials",
];

const HOME_READ: &[&str] = &[
    ".cargo/bin",
    ".cargo/registry",
    ".cargo/git",
    ".rustup",
    ".nvm",
    ".volta",
    ".bun",
    ".deno",
    ".local/bin",
    ".local/share/mise",
    ".local/share/pnpm",
    ".sdkman",
    ".pyenv",
    ".rbenv",
    ".npm",
];

pub fn env_name_refused(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    ENV_BLOCK_EXACT.contains(&up.as_str()) || ENV_REFUSE_PREFIX.iter().any(|p| up.starts_with(p))
}

pub fn env_name_blocked(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    env_name_refused(name)
        || ENV_OPT_IN_PREFIX.iter().any(|p| up.starts_with(p))
        || ENV_OPT_IN_CONTAINS.iter().any(|c| up.contains(c))
}

pub fn home_deny_paths(real_home: &Path) -> Vec<PathBuf> {
    let canon = canon_lossy(real_home);
    let mut deny = Vec::new();
    for rel in HOME_DENY {
        push_unique(&mut deny, canon_lossy(&canon.join(rel)));
        push_unique(&mut deny, canon_lossy(&real_home.join(rel)));
    }
    deny
}

pub fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

pub fn drop_overlapping(
    grants: Vec<PathBuf>,
    deny: &[PathBuf],
    notes: &mut Vec<String>,
) -> Vec<PathBuf> {
    grants
        .into_iter()
        .filter(|g| match deny.iter().find(|d| overlaps(g, d)) {
            Some(d) => {
                notes.push(format!(
                    "implicit read grant {} dropped: it overlaps the protected path {}",
                    g.display(),
                    d.display()
                ));
                false
            }
            None => true,
        })
        .collect()
}

const PROXY_ENV: &[&str] = &[
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "https_proxy",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
];

fn env_name_valid(name: &str) -> bool {
    !name.is_empty() && !name.contains(['=', '\0'])
}

fn build_env(spec: &SandboxSpec, home: &Path, tmp: &Path) -> Result<Vec<(String, String)>, String> {
    let mut env = BTreeMap::new();
    for (k, v) in &spec.base_env {
        let copy = ENV_COPY.contains(&k.as_str()) || k.starts_with("LC_");
        if copy && env_name_valid(k) && !v.contains('\0') {
            env.insert(k.clone(), v.clone());
        }
    }
    let passes = spec.env_pass.iter().filter(|n| !env_name_blocked(n)).chain(
        spec.grants
            .trusted_env_pass
            .iter()
            .filter(|n| !env_name_refused(n)),
    );
    for name in passes {
        if !env_name_valid(name) {
            continue;
        }
        if let Some((_, v)) = spec.base_env.iter().find(|(k, _)| k == name) {
            if !v.contains('\0') {
                env.insert(name.clone(), v.clone());
            }
        }
    }
    for (k, v) in &spec.grants.env {
        if env_name_valid(k) && !env_name_refused(k) && !v.contains('\0') {
            env.insert(k.clone(), v.clone());
        }
    }
    let h = path_str(home)?;
    env.insert("HOME".into(), h.clone());
    env.insert("TERM".into(), "xterm-256color".into());
    env.insert("TMGR_SESSION_ID".into(), spec.session_id.clone());
    if let Some(sock) = &spec.artifact_sock {
        env.insert("TMGR_ARTIFACT_SOCK".into(), path_str(sock)?);
    }
    if spec.grants.run_id {
        env.insert("TMGR_RUN_ID".into(), spec.session_id.clone());
    }
    env.insert("XDG_CONFIG_HOME".into(), format!("{h}/.config"));
    env.insert("XDG_CACHE_HOME".into(), format!("{h}/.cache"));
    env.insert("XDG_DATA_HOME".into(), format!("{h}/.local/share"));
    let t = path_str(tmp)?;
    env.insert("CLAUDE_CODE_TMPDIR".into(), t.clone());
    env.insert("TMPDIR".into(), t);
    Ok(env.into_iter().collect())
}

fn path_str(p: &Path) -> Result<String, String> {
    match p.to_str() {
        Some(s) if !s.contains(['\0', '\n', '\r']) => Ok(s.to_string()),
        _ => Err(format!(
            "path is not valid UTF-8 or has control characters: {}",
            p.display()
        )),
    }
}

pub fn protected_forms(d: &Path) -> Vec<PathBuf> {
    let link = std::fs::symlink_metadata(d).is_ok_and(|m| m.file_type().is_symlink());
    let mut out = vec![d.to_path_buf()];
    if !link {
        out.push(canon_lossy(d));
    }
    out
}

pub fn canon_lossy(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(c) = cur.canonicalize() {
            return rest.iter().rev().fold(c, |a, s| a.join(s));
        }
        match (cur.file_name().map(|s| s.to_os_string()), cur.parent()) {
            (Some(n), Some(par)) => {
                rest.push(n);
                cur = par.to_path_buf();
            }
            _ => return p.to_path_buf(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyPaths {
    pub real_home: PathBuf,
    pub runner_dir: PathBuf,
    pub home: PathBuf,
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    pub deny: Vec<PathBuf>,
    pub write_prefixes: Vec<String>,
    pub network: Network,
    pub artifact_sock: Vec<PathBuf>,
    pub artifact_token: Vec<PathBuf>,
    pub artifact_dir: Option<PathBuf>,
}

#[cfg(target_os = "macos")]
fn xcrun_cache_prefix() -> Option<String> {
    let mut buf = vec![0u8; 1024];
    let n = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if n == 0 || n > buf.len() {
        return None;
    }
    buf.truncate(n - 1);
    let dir = PathBuf::from(String::from_utf8(buf).ok()?)
        .canonicalize()
        .ok()?;
    Some(format!("{}/xcrun_db", dir.to_str()?.trim_end_matches('/')))
}

#[cfg(not(target_os = "macos"))]
fn xcrun_cache_prefix() -> Option<String> {
    None
}

struct Plan {
    cwd: PathBuf,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    cwd_id: (u64, u64),
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    read_ids: Vec<(PathBuf, (u64, u64))>,
    notes: Vec<String>,
    paths: PolicyPaths,
    env: Vec<(String, String)>,
}

fn require_abs(what: &str, p: &Path) -> Result<(), String> {
    if p.is_absolute() {
        Ok(())
    } else {
        Err(format!("{what} must be an absolute path: {}", p.display()))
    }
}

fn push_unique(v: &mut Vec<PathBuf>, p: PathBuf) {
    if !v.contains(&p) {
        v.push(p);
    }
}

#[derive(Default)]
struct ArtifactSockForms {
    socks: Vec<PathBuf>,
    tokens: Vec<PathBuf>,
    roots: Vec<PathBuf>,
    canon_dir: Option<PathBuf>,
}

fn artifact_sock_forms(sock: &Path) -> Result<ArtifactSockForms, String> {
    require_abs("artifact socket", sock)?;
    let parent = sock
        .parent()
        .ok_or_else(|| format!("artifact socket has no parent: {}", sock.display()))?;
    let leaf = sock
        .file_name()
        .ok_or_else(|| format!("artifact socket has no filename: {}", sock.display()))?;
    let mut socks = Vec::new();
    let mut tokens = Vec::new();
    let mut roots = Vec::new();
    for dir in [parent.to_path_buf(), canon_lossy(parent)] {
        push_unique(&mut socks, dir.join(leaf));
        push_unique(&mut tokens, dir.join("t"));
        if let Some(root) = dir.parent() {
            push_unique(&mut roots, root.to_path_buf());
        }
    }
    let canon_dir = parent.canonicalize().ok();
    Ok(ArtifactSockForms {
        socks,
        tokens,
        roots,
        canon_dir,
    })
}

fn private_dirs(dirs: &[&Path]) -> Result<(), String> {
    for d in dirs {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(d)
            .map_err(|e| format!("cannot create {}: {e}", d.display()))?;
    }
    Ok(())
}

fn plan(spec: &SandboxSpec) -> Result<Plan, String> {
    if spec.argv.is_empty() {
        return Err("empty command".into());
    }
    require_abs("cwd", &spec.cwd)?;
    require_abs("home", &spec.home)?;
    require_abs("real home", &spec.real_home)?;
    require_abs("runner dir", &spec.runner_dir)?;
    let cwd = spec
        .cwd
        .canonicalize()
        .map_err(|e| format!("cwd {} is not usable: {e}", spec.cwd.display()))?;
    let cwd_meta = cwd
        .metadata()
        .map_err(|e| format!("cwd {} is not usable: {e}", cwd.display()))?;
    if !cwd_meta.is_dir() {
        return Err(format!("cwd {} is not a directory", cwd.display()));
    }
    let cwd_id = (cwd_meta.dev(), cwd_meta.ino());
    if spec.cwd_id.is_some_and(|id| id != cwd_id) {
        return Err(format!(
            "cwd {} changed after validation; the run does not start",
            cwd.display()
        ));
    }
    let real_home = canon_lossy(&spec.real_home);
    let runner_dir = canon_lossy(&spec.runner_dir);
    let home = canon_lossy(&spec.home);
    let homes_dir = home
        .parent()
        .ok_or_else(|| "session home has no parent directory".to_string())?
        .to_path_buf();

    if cwd == Path::new("/") {
        return Err("cwd must not be the filesystem root".into());
    }
    if real_home.starts_with(&cwd) {
        return Err(format!(
            "cwd {} is the home directory or contains it; pick a project directory",
            cwd.display()
        ));
    }
    if home == real_home || home == Path::new("/") {
        return Err("session home must be its own directory, not the real home".into());
    }
    if home.starts_with(&runner_dir) {
        return Err(format!(
            "session home {} must not be inside the runner directory",
            home.display()
        ));
    }

    let mut deny = home_deny_paths(&spec.real_home);
    push_unique(&mut deny, runner_dir.clone());
    push_unique(&mut deny, homes_dir);
    for d in &spec.grants.deny {
        for f in protected_forms(d) {
            push_unique(&mut deny, f);
        }
    }
    for d in &deny {
        if cwd.starts_with(d) || d.starts_with(&cwd) {
            return Err(format!(
                "cwd {} overlaps the protected path {}",
                cwd.display(),
                d.display()
            ));
        }
    }

    let tmp = home.join("tmp");
    let dirs = [
        home.clone(),
        home.join(".config"),
        home.join(".cache"),
        home.join(".local/share"),
        tmp.clone(),
    ];
    private_dirs(&dirs.iter().map(|d| d.as_path()).collect::<Vec<_>>())?;
    let home = home
        .canonicalize()
        .map_err(|e| format!("session home {} is not usable: {e}", home.display()))?;
    let tmp = home.join("tmp");

    let mut read = vec![cwd.clone(), home.clone()];
    let mut notes = Vec::new();
    let toolchains = HOME_READ
        .iter()
        .filter_map(|rel| real_home.join(rel).canonicalize().ok())
        .collect();
    for c in drop_overlapping(toolchains, &deny, &mut notes) {
        push_unique(&mut read, c);
    }
    for extra in &spec.grants.extra_read {
        let c = canon_lossy(extra);
        if !c.starts_with(&real_home) {
            return Err(format!(
                "profile read path {} is outside the home directory",
                c.display()
            ));
        }
        if let Some(d) = deny.iter().find(|d| overlaps(&c, d)) {
            return Err(format!(
                "profile read path {} overlaps the protected path {}",
                c.display(),
                d.display()
            ));
        }
        push_unique(&mut read, c);
    }
    let mut read_ids = Vec::new();
    for (objects, id) in &spec.grants.objects_ro {
        let c = canon_lossy(objects);
        if let Some(d) = deny.iter().find(|d| overlaps(&c, d)) {
            return Err(format!(
                "object directory {} overlaps the protected path {}",
                c.display(),
                d.display()
            ));
        }
        read_ids.push((c.clone(), *id));
        push_unique(&mut read, c);
    }
    let write = vec![cwd.clone(), home.clone()];
    let self_exe = canon_lossy(&spec.self_exe);
    if write
        .iter()
        .any(|w| self_exe.starts_with(w) || spec.self_exe.starts_with(w))
    {
        return Err(format!(
            "the tmgr binary {} is inside the session directory; install tmgr outside the project or run from another directory",
            self_exe.display()
        ));
    }
    let mut env = build_env(spec, &home, &tmp)?;
    if let Network::Restricted { proxy_port } = spec.network {
        if proxy_port == 0 {
            return Err("the egress proxy port is not set".into());
        }
        if !network_restriction_enforced() {
            return Err(
                "network restriction is not enforced on this platform; the run does not start"
                    .into(),
            );
        }
        let proxy = format!("http://127.0.0.1:{proxy_port}");
        env.retain(|(k, _)| !PROXY_ENV.iter().any(|n| n.eq_ignore_ascii_case(k)));
        for n in PROXY_ENV {
            let v = if n.eq_ignore_ascii_case("NO_PROXY") {
                String::new()
            } else {
                proxy.clone()
            };
            env.push((n.to_string(), v));
        }
    }
    let art = match spec.artifact_sock.as_deref() {
        Some(sock) => artifact_sock_forms(sock)?,
        None => ArtifactSockForms::default(),
    };
    for r in &art.roots {
        if !r.starts_with(&runner_dir) {
            push_unique(&mut deny, r.clone());
        }
    }
    Ok(Plan {
        cwd,
        cwd_id,
        read_ids,
        notes,
        paths: PolicyPaths {
            real_home,
            runner_dir,
            home,
            read,
            write,
            deny,
            write_prefixes: xcrun_cache_prefix().into_iter().collect(),
            network: spec.network,
            artifact_sock: art.socks,
            artifact_token: art.tokens,
            artifact_dir: art.canon_dir,
        },
        env,
    })
}

fn sbpl_quote(p: &Path) -> Result<String, String> {
    let s = p
        .to_str()
        .ok_or_else(|| format!("path is not valid UTF-8: {}", p.display()))?;
    if s.contains(['\0', '\n', '\r']) {
        return Err(format!("path contains a control character: {s:?}"));
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    Ok(out)
}

// Path resolvers lstat every component, so allowed roots need their denied ancestors stat-able.
fn denied_ancestors(p: &PolicyPaths) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let roots = p
        .read
        .iter()
        .chain(p.write.iter())
        .chain(std::iter::once(&p.home))
        .chain(p.artifact_sock.iter());
    for root in roots {
        for a in root.ancestors().skip(1) {
            if p.deny.iter().any(|d| a.starts_with(d)) && !out.iter().any(|o| o == a) {
                out.push(a.to_path_buf());
            }
        }
    }
    out
}

pub fn seatbelt_profile(p: &PolicyPaths) -> Result<String, String> {
    let mut s = String::new();
    s.push_str("(version 1)\n(allow default)\n");
    s.push_str(&format!(
        "(deny file-read-data (subpath {}))\n",
        sbpl_quote(&p.real_home)?
    ));
    s.push_str("(deny file-write* (subpath \"/\"))\n");
    for r in &p.read {
        s.push_str(&format!(
            "(allow file-read-data (subpath {}))\n",
            sbpl_quote(r)?
        ));
    }
    for w in &p.write {
        s.push_str(&format!(
            "(allow file-write* (subpath {}))\n",
            sbpl_quote(w)?
        ));
    }
    s.push_str("(allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") (literal \"/dev/ptmx\"))\n");
    s.push_str("(allow file-write* (subpath \"/dev/fd\"))\n");
    for pre in &p.write_prefixes {
        s.push_str(&format!(
            "(allow file-write* file-read-data (prefix {}))\n",
            sbpl_quote(Path::new(pre))?
        ));
    }
    for d in &p.deny {
        s.push_str(&format!(
            "(deny file-read* file-write* (subpath {}))\n",
            sbpl_quote(d)?
        ));
        s.push_str(&format!(
            "(deny network-outbound (remote unix-socket (subpath {})))\n",
            sbpl_quote(d)?
        ));
    }
    s.push_str(&format!(
        "(deny network-outbound (remote unix-socket (subpath {})))\n",
        sbpl_quote(&p.runner_dir)?
    ));
    s.push_str("(deny signal)\n(allow signal (target same-sandbox))\n");
    let home = sbpl_quote(&p.home)?;
    s.push_str(&format!(
        "(allow file-read* file-write* (subpath {home}))\n"
    ));
    s.push_str(&format!(
        "(allow network-outbound (remote unix-socket (subpath {home})))\n"
    ));
    for a in denied_ancestors(p) {
        s.push_str(&format!(
            "(allow file-read-metadata (literal {}))\n",
            sbpl_quote(&a)?
        ));
    }
    s.push_str("(deny file-read-data file-write* (regex #\"^/dev/ttys[0-9]+$\"))\n");
    s.push_str("(deny file-read-data file-write* (regex #\"^/dev/pty[p-w][0-9a-f]$\"))\n");
    s.push_str("(deny file-read-data file-write* (regex #\"^/dev/tty[p-w][0-9a-f]$\"))\n");
    if let Network::Restricted { proxy_port } = p.network {
        s.push_str("(deny network-outbound)\n");
        s.push_str(&format!(
            "(allow network-outbound (remote unix-socket (subpath {home})))\n"
        ));
        s.push_str(&format!(
            "(allow network-outbound (remote tcp \"localhost:{proxy_port}\"))\n"
        ));
        s.push_str("(deny network-inbound)\n");
        s.push_str("(allow network-inbound (local ip \"localhost:*\"))\n");
        s.push_str("(deny appleevent-send)\n");
        s.push_str("(deny lsopen)\n");
        s.push_str("(deny mach-lookup (global-name \"com.apple.coreservices.launchservicesd\") (global-name \"com.apple.nsurlsessiond\"))\n");
    }
    for sock in &p.artifact_sock {
        let q = sbpl_quote(sock)?;
        s.push_str(&format!(
            "(allow network-outbound (remote unix-socket (literal {q})))\n"
        ));
        s.push_str(&format!("(allow file-read-metadata (literal {q}))\n"));
    }
    for tok in &p.artifact_token {
        let q = sbpl_quote(tok)?;
        s.push_str(&format!(
            "(allow file-read-data file-read-metadata (literal {q}))\n"
        ));
    }
    Ok(s)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandlockTier {
    V6,
    V9,
}

pub fn landlock_tier(kernel_abi: i32) -> Result<LandlockTier, String> {
    match kernel_abi {
        9.. => Ok(LandlockTier::V9),
        6..=8 => Ok(LandlockTier::V6),
        n => Err(format!(
            "tmgr: sandbox unavailable: Landlock ABI {} < 6 (kernel too old or Landlock disabled); the run does not start",
            n.max(0)
        )),
    }
}

pub fn unsandboxed_env(
    caller: &BTreeMap<String, String>,
    fallback: &[(String, String)],
    real_home: &Path,
    session_id: &str,
    run_id: bool,
    artifact_sock: Option<&Path>,
) -> Result<Vec<(String, String)>, String> {
    let mut env = BTreeMap::new();
    let source: Vec<(&String, &String)> = if caller.is_empty() {
        fallback.iter().map(|(k, v)| (k, v)).collect()
    } else {
        caller.iter().collect()
    };
    for (k, v) in source {
        let up = k.to_ascii_uppercase();
        if env_name_valid(k)
            && !v.contains('\0')
            && !["TMGR_", "LD_", "DYLD_"].iter().any(|p| up.starts_with(p))
        {
            env.insert(k.clone(), v.clone());
        }
    }
    env.insert("TMGR_SESSION_ID".into(), session_id.to_string());
    if let Some(sock) = artifact_sock {
        env.insert("TMGR_ARTIFACT_SOCK".into(), path_str(sock)?);
    }
    if run_id {
        env.insert("TMGR_RUN_ID".into(), session_id.to_string());
    }
    env.insert("TERM".into(), "xterm-256color".into());
    env.insert("HOME".into(), path_str(real_home)?);
    Ok(env.into_iter().collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ControlPlane {
    pub fenced: Vec<PathBuf>,
    pub hidden: Vec<PathBuf>,
    pub write_protected: Vec<PathBuf>,
    pub allowed: Vec<PathBuf>,
    pub readable: Vec<PathBuf>,
    pub stat_only: Vec<PathBuf>,
    pub artifact_sock: Vec<PathBuf>,
    pub artifact_token: Vec<PathBuf>,
}

pub fn control_plane(spec: &SandboxSpec, env: &[(String, String)]) -> ControlPlane {
    let mut hidden = Vec::new();
    for d in std::iter::once(spec.runner_dir.as_path()).chain(spec.home.parent()) {
        push_unique(&mut hidden, d.to_path_buf());
        push_unique(&mut hidden, canon_lossy(d));
    }
    let mut fenced = hidden.clone();
    let mut add = |p: &Path| {
        push_unique(&mut fenced, p.to_path_buf());
        push_unique(&mut fenced, canon_lossy(p));
    };
    if let Ok(dir) = crate::trust::store_dir() {
        add(&dir);
    }
    if let Some(dir) = crate::profile::user_dir() {
        add(&dir);
    }
    add(&spec.real_home.join(".config").join("tmgr"));
    if let Some((_, x)) = env.iter().find(|(k, _)| k == "XDG_CONFIG_HOME") {
        let x = Path::new(x);
        if x.is_absolute() {
            add(&x.join("tmgr"));
        }
    }
    add(&spec.real_home.join(".tmgr.dev"));
    for d in &spec.grants.deny {
        add(d);
    }
    let mut write_protected = Vec::new();
    push_unique(&mut write_protected, spec.self_exe.clone());
    push_unique(&mut write_protected, canon_lossy(&spec.self_exe));
    let mut allowed = Vec::new();
    if let Some(spool) = &spec.spool {
        push_unique(&mut allowed, spool.clone());
        push_unique(&mut allowed, canon_lossy(spool));
    }
    let mut readable = Vec::new();
    let paste = tmgr_ipc::dirs::PASTE_DIR_NAME;
    let mut leaves = vec![(spec.home.clone(), paste)];
    if tmgr_ipc::proto::valid_session_id(&spec.session_id) {
        let own = tmgr_ipc::dirs::paste_dir(&spec.runner_dir).join(&spec.session_id);
        leaves.push((own.clone(), paste));
        leaves.push((own, crate::chat::attach::DIR_NAME));
    }
    // The leaf itself is never resolved: a symlink planted there must not become an allow rule.
    for (p, leaf) in &leaves {
        for form in [p.clone(), canon_lossy(p)] {
            let dir = form.join(leaf);
            if hidden.iter().any(|h| dir.starts_with(h)) {
                push_unique(&mut readable, dir);
            }
        }
    }
    let art = match spec.artifact_sock.as_deref() {
        Some(sock) => artifact_sock_forms(sock).unwrap_or_default(),
        None => ArtifactSockForms::default(),
    };
    for r in &art.roots {
        if !hidden.iter().any(|h| r.starts_with(h)) {
            push_unique(&mut hidden, r.clone());
            push_unique(&mut fenced, r.clone());
        }
    }
    let artifact_sock = art.socks;
    let artifact_token = art.tokens;
    let mut stat_only = Vec::new();
    for r in readable.iter().chain(artifact_sock.iter()) {
        for a in r.ancestors().skip(1) {
            if hidden.iter().any(|h| a.starts_with(h)) {
                push_unique(&mut stat_only, a.to_path_buf());
            }
        }
    }
    ControlPlane {
        fenced,
        hidden,
        write_protected,
        allowed,
        readable,
        stat_only,
        artifact_sock,
        artifact_token,
    }
}

pub fn control_plane_profile(c: &ControlPlane) -> Result<String, String> {
    let mut s = String::from("(version 1)\n(allow default)\n");
    for d in &c.fenced {
        let q = sbpl_quote(d)?;
        s.push_str(&format!("(deny file-write* (subpath {q}))\n"));
        s.push_str(&format!(
            "(deny network-outbound (remote unix-socket (subpath {q})))\n"
        ));
    }
    for d in &c.hidden {
        s.push_str(&format!("(deny file-read* (subpath {}))\n", sbpl_quote(d)?));
    }
    for f in &c.write_protected {
        s.push_str(&format!(
            "(deny file-write* (literal {}))\n",
            sbpl_quote(f)?
        ));
    }
    for d in &c.allowed {
        s.push_str(&format!(
            "(allow file-read* file-write* (subpath {}))\n",
            sbpl_quote(d)?
        ));
    }
    for d in &c.readable {
        s.push_str(&format!(
            "(allow file-read* (subpath {}))\n",
            sbpl_quote(d)?
        ));
    }
    for d in &c.stat_only {
        s.push_str(&format!(
            "(allow file-read-metadata (literal {}))\n",
            sbpl_quote(d)?
        ));
    }
    for sock in &c.artifact_sock {
        let q = sbpl_quote(sock)?;
        s.push_str(&format!(
            "(allow network-outbound (remote unix-socket (literal {q})))\n"
        ));
        s.push_str(&format!("(allow file-read-metadata (literal {q}))\n"));
    }
    for tok in &c.artifact_token {
        let q = sbpl_quote(tok)?;
        s.push_str(&format!(
            "(allow file-read-data file-read-metadata (literal {q}))\n"
        ));
    }
    Ok(s)
}

pub fn prepare_unsandboxed(
    spec: &SandboxSpec,
    env: Vec<(String, String)>,
) -> Result<Launch, String> {
    if spec.argv.is_empty() {
        return Err("empty command".into());
    }
    require_abs("cwd", &spec.cwd)?;
    let cwd = spec
        .cwd
        .canonicalize()
        .map_err(|e| format!("cwd {} is not usable: {e}", spec.cwd.display()))?;
    let meta = cwd
        .metadata()
        .map_err(|e| format!("cwd {} is not usable: {e}", cwd.display()))?;
    if !meta.is_dir() {
        return Err(format!("cwd {} is not a directory", cwd.display()));
    }
    if spec.cwd_id.is_some_and(|id| id != (meta.dev(), meta.ino())) {
        return Err(format!(
            "cwd {} changed after validation; the run does not start",
            cwd.display()
        ));
    }
    let notes = vec!["running without the sandbox".to_string()];
    #[cfg(target_os = "macos")]
    {
        const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
        if !Path::new(SANDBOX_EXEC).exists() {
            return Err(format!("{SANDBOX_EXEC} is missing; the run does not start"));
        }
        let profile = control_plane_profile(&control_plane(spec, &env))?;
        let mut argv = vec![
            SANDBOX_EXEC.to_string(),
            "-p".to_string(),
            profile,
            "--".to_string(),
        ];
        argv.extend(spec.argv.iter().cloned());
        Ok(Launch {
            argv,
            env,
            cwd,
            notes,
        })
    }
    #[cfg(not(target_os = "macos"))]
    Ok(Launch {
        argv: spec.argv.clone(),
        env,
        cwd,
        notes,
    })
}

#[cfg(target_os = "macos")]
pub fn prepare(spec: &SandboxSpec) -> Result<Launch, String> {
    const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
    if !Path::new(SANDBOX_EXEC).exists() {
        return Err(format!("{SANDBOX_EXEC} is missing; the run does not start"));
    }
    let plan = plan(spec)?;
    let profile = seatbelt_profile(&plan.paths)?;
    let mut argv = vec![
        SANDBOX_EXEC.to_string(),
        "-p".to_string(),
        profile,
        "--".to_string(),
    ];
    argv.extend(spec.argv.iter().cloned());
    Ok(Launch {
        argv,
        env: plan.env,
        cwd: plan.cwd,
        notes: plan.notes,
    })
}

#[cfg(target_os = "linux")]
pub fn prepare(spec: &SandboxSpec) -> Result<Launch, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if !tmgr_ipc::proto::valid_session_id(&spec.session_id) {
        return Err("invalid session id".into());
    }
    let mut plan = plan(spec)?;
    let system_read = drop_overlapping(
        linux::SYSTEM_READ
            .iter()
            .filter_map(|p| Path::new(p).canonicalize().ok())
            .collect(),
        &plan.paths.deny,
        &mut plan.notes,
    );
    let dir = plan
        .paths
        .runner_dir
        .join("sessions")
        .join(&spec.session_id);
    private_dirs(&[&dir])?;
    let policy = dir.join("sandbox.json");
    let mut write_ids = Vec::new();
    for w in &plan.paths.write {
        let id = if *w == plan.cwd {
            plan.cwd_id
        } else {
            let m = w
                .metadata()
                .map_err(|e| format!("{} is not usable: {e}", w.display()))?;
            (m.dev(), m.ino())
        };
        write_ids.push((w, id.0, id.1));
    }
    let body = serde_json::json!({
        "cwd": plan.cwd,
        "cwd_dev": plan.cwd_id.0,
        "cwd_ino": plan.cwd_id.1,
        "read": plan.paths.read,
        "read_ids": plan.read_ids.iter().map(|(p, (d, i))| (p, d, i)).collect::<Vec<_>>(),
        "write": plan.paths.write,
        "write_ids": write_ids,
        "system_read": system_read,
        "deny": plan.paths.deny,
        "artifact_dir": plan.paths.artifact_dir,
    });
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&policy)
        .map_err(|e| format!("cannot write {}: {e}", policy.display()))?;
    f.write_all(body.to_string().as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", policy.display()))?;
    let mut argv = vec![
        path_str(&spec.self_exe)?,
        "__sandbox-exec".to_string(),
        path_str(&policy)?,
        "--".to_string(),
    ];
    argv.extend(spec.argv.iter().cloned());
    Ok(Launch {
        argv,
        env: plan.env,
        cwd: plan.cwd,
        notes: plan.notes,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn prepare(_spec: &SandboxSpec) -> Result<Launch, String> {
    Err("no OS sandbox is available on this platform; the run does not start".into())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{landlock_tier, LandlockTier};
    use landlock::{
        Access, AccessFs, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset, RulesetAttr,
        RulesetCreatedAttr, RulesetStatus, Scope, ABI,
    };
    use serde::Deserialize;
    use std::ffi::{CStr, CString};
    use std::io::Read;
    use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    pub(super) const SYSTEM_READ: &[&str] = &[
        "/usr",
        "/bin",
        "/sbin",
        "/lib",
        "/lib32",
        "/lib64",
        "/libx32",
        "/etc",
        "/opt",
        "/nix",
        "/snap",
        "/proc",
        "/sys",
        "/run/systemd/resolve",
    ];

    const DEV_RW: &[&str] = &[
        "/dev/null",
        "/dev/zero",
        "/dev/urandom",
        "/dev/random",
        "/dev/tty",
        "/dev/ptmx",
        "/dev/full",
    ];

    #[derive(Deserialize)]
    struct Policy {
        cwd: String,
        cwd_dev: u64,
        cwd_ino: u64,
        read: Vec<String>,
        #[serde(default)]
        read_ids: Vec<(String, u64, u64)>,
        write: Vec<String>,
        write_ids: Vec<(String, u64, u64)>,
        system_read: Vec<String>,
        deny: Vec<String>,
        #[serde(default)]
        artifact_dir: Option<String>,
    }

    fn open_exact(p: &Path) -> Result<PathFd, String> {
        let err = |e: &dyn std::fmt::Display| format!("tmgr: sandbox setup failed: {e}");
        let fd = PathFd::new(p).map_err(|e| err(&e))?;
        let got = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_fd().as_raw_fd()))
            .map_err(|e| err(&e))?;
        if got != p {
            return Err(format!(
                "tmgr: sandbox setup failed: {} resolves to {}; the path changed after validation, the run does not start",
                p.display(),
                got.display()
            ));
        }
        Ok(fd)
    }

    fn stat_id(fd: RawFd) -> Option<(u64, u64)> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        (unsafe { libc::fstat(fd, &mut st) } == 0).then_some((st.st_dev, st.st_ino))
    }

    fn same_file(a: RawFd, b: RawFd) -> bool {
        matches!((stat_id(a), stat_id(b)), (Some(x), Some(y)) if x == y)
    }

    fn own_terminal() -> Option<PathFd> {
        let target = std::fs::read_link("/proc/self/fd/0").ok()?;
        if !target.starts_with("/dev/pts/") {
            return None;
        }
        let fd = PathFd::new(&target).ok()?;
        same_file(0, fd.as_fd().as_raw_fd()).then_some(fd)
    }

    fn kernel_abi() -> i32 {
        let v = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                std::ptr::null::<libc::c_void>(),
                0usize,
                1u32,
            )
        };
        v.clamp(0, i32::MAX as libc::c_long) as i32
    }

    fn restrict(policy: &Policy, tier: LandlockTier, cwd_fd: &OwnedFd) -> Result<(), String> {
        let abi = match tier {
            LandlockTier::V6 => ABI::V6,
            LandlockTier::V9 => ABI::V9,
        };
        let all = AccessFs::from_all(abi) & !AccessFs::ResolveUnix;
        let read = AccessFs::from_read(abi);
        let handled = AccessFs::from_all(abi);
        let err = |e: &dyn std::fmt::Display| format!("tmgr: sandbox setup failed: {e}");
        let mut rs = Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(handled)
            .map_err(|e| err(&e))?
            .scope(Scope::AbstractUnixSocket | Scope::Signal)
            .map_err(|e| err(&e))?
            .create()
            .map_err(|e| err(&e))?;
        rs = rs
            .add_rule(PathBeneath::new(cwd_fd, all))
            .map_err(|e| err(&e))?;
        let grants = policy
            .system_read
            .iter()
            .map(|p| (p.clone(), read, false))
            .chain(policy.read.iter().map(|p| (p.clone(), read, true)))
            .chain(policy.write.iter().map(|p| (p.clone(), all, true)))
            .filter(|(p, _, _)| *p != policy.cwd)
            .chain(DEV_RW.iter().map(|p| (p.to_string(), all, false)));
        for (path, rights, exact) in grants {
            let p = Path::new(&path);
            if !p.exists() {
                continue;
            }
            let rights = if p.is_dir() {
                rights
            } else {
                rights & AccessFs::from_file(abi)
            };
            let fd = if exact {
                open_exact(p)?
            } else {
                PathFd::new(p).map_err(|e| err(&e))?
            };
            if let Some((_, dev, ino)) = policy.read_ids.iter().find(|(r, _, _)| *r == path) {
                if stat_id(fd.as_fd().as_raw_fd()) != Some((*dev, *ino)) {
                    return Err(format!(
                        "tmgr: sandbox setup failed: {path} is not the directory that was validated; the run does not start"
                    ));
                }
            }
            rs = rs
                .add_rule(PathBeneath::new(fd, rights))
                .map_err(|e| err(&e))?;
        }
        if let Some(dir) = &policy.artifact_dir {
            let p = Path::new(dir);
            if p.is_dir() {
                let resolve_unix = AccessFs::from_all(abi) & AccessFs::ResolveUnix;
                if !resolve_unix.is_empty() {
                    let fd = open_exact(p)?;
                    rs = rs
                        .add_rule(PathBeneath::new(fd, resolve_unix))
                        .map_err(|e| err(&e))?;
                }
                let tok = p.join("t");
                if tok.is_file() {
                    let fd = open_exact(&tok)?;
                    rs = rs
                        .add_rule(PathBeneath::new(
                            fd,
                            AccessFs::from_file(abi) & AccessFs::ReadFile,
                        ))
                        .map_err(|e| err(&e))?;
                }
            }
        }
        if let Some(fd) = own_terminal() {
            rs = rs
                .add_rule(PathBeneath::new(fd, all & AccessFs::from_file(abi)))
                .map_err(|e| err(&e))?;
        }
        let status = rs.restrict_self().map_err(|e| err(&e))?;
        if status.ruleset != RulesetStatus::FullyEnforced || !status.no_new_privs {
            return Err("tmgr: sandbox setup failed: restrictions are not fully enforced".into());
        }
        Ok(())
    }

    fn open_cwd(policy: &Policy) -> Result<OwnedFd, String> {
        let err = |e: &dyn std::fmt::Display| format!("tmgr: sandbox setup failed: {e}");
        let fd = unsafe {
            libc::open(
                c".".as_ptr(),
                libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(err(&std::io::Error::last_os_error()));
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
            return Err(err(&std::io::Error::last_os_error()));
        }
        if (st.st_dev, st.st_ino) != (policy.cwd_dev, policy.cwd_ino) {
            return Err(format!(
                "tmgr: sandbox setup failed: the working directory is not {}; it changed after validation, the run does not start",
                policy.cwd
            ));
        }
        Ok(fd)
    }

    fn refuse_granted_deny_roots(policy: &Policy) -> Result<(), String> {
        let roots = policy
            .read
            .iter()
            .chain(&policy.write)
            .chain(&policy.system_read);
        for root in roots {
            if let Some(d) = policy.deny.iter().find(|d| Path::new(d).starts_with(root)) {
                return Err(format!(
                    "tmgr: sandbox setup failed: granted root {root} contains the protected path {d}; the run does not start"
                ));
            }
        }
        Ok(())
    }

    const ST_NOSYMFOLLOW: u64 = 0x2000;
    const MS_NOSYMFOLLOW: libc::c_ulong = 0x100;
    const LOCKED_FLAGS: [(u64, libc::c_ulong); 8] = [
        (2, libc::MS_NOSUID),
        (4, libc::MS_NODEV),
        (8, libc::MS_NOEXEC),
        (16, libc::MS_SYNCHRONOUS),
        (64, libc::MS_MANDLOCK),
        (1024, libc::MS_NOATIME),
        (2048, libc::MS_NODIRATIME),
        (4096, libc::MS_RELATIME),
    ];

    fn os_err(what: &str) -> String {
        format!("{what}: {}", std::io::Error::last_os_error())
    }

    fn cpath(p: &Path) -> Result<CString, String> {
        CString::new(p.as_os_str().as_bytes())
            .map_err(|_| format!("{} has a NUL byte", p.display()))
    }

    fn mount_call(
        source: Option<&CString>,
        target: &CString,
        flags: libc::c_ulong,
    ) -> Result<(), String> {
        let rc = unsafe {
            libc::mount(
                source.map_or(std::ptr::null(), |s| s.as_ptr()),
                target.as_ptr(),
                std::ptr::null(),
                flags,
                std::ptr::null(),
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(os_err(&format!("mount {:?} flags {flags:#x}", target)))
        }
    }

    fn mount_flags(path: &CString) -> Result<u64, String> {
        let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(path.as_ptr(), &mut vfs) } != 0 {
            return Err(os_err("statvfs"));
        }
        Ok(vfs.f_flag as u64)
    }

    fn remount_bits(st: u64) -> libc::c_ulong {
        let mut bits = LOCKED_FLAGS
            .iter()
            .filter(|(s, _)| st & s != 0)
            .fold(0, |acc, (_, m)| acc | m);
        if st & ST_NOSYMFOLLOW != 0 {
            bits |= MS_NOSYMFOLLOW;
        }
        if st & (1024 | 4096) == 0 {
            bits |= libc::MS_STRICTATIME;
        }
        bits
    }

    fn path_id(p: &Path) -> Option<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()))
    }

    const MOUNT_ATTR_RDONLY: u64 = 1;

    #[repr(C)]
    struct MountAttr {
        attr_set: u64,
        attr_clr: u64,
        propagation: u64,
        userns_fd: u64,
    }

    fn tree_read_only() -> libc::c_long {
        let attr = MountAttr {
            attr_set: MOUNT_ATTR_RDONLY,
            attr_clr: 0,
            propagation: 0,
            userns_fd: 0,
        };
        unsafe {
            libc::syscall(
                libc::SYS_mount_setattr,
                libc::AT_FDCWD,
                c"/".as_ptr(),
                libc::AT_RECURSIVE as libc::c_uint,
                &attr as *const MountAttr,
                std::mem::size_of::<MountAttr>(),
            )
        }
    }

    const OPEN_TREE_CLONE: libc::c_uint = 1;
    const MOVE_MOUNT_F_EMPTY_PATH: libc::c_uint = 0x04;
    const MOVE_MOUNT_T_EMPTY_PATH: libc::c_uint = 0x40;

    fn open_dir(path: &CStr) -> Result<OwnedFd, String> {
        let fd = unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(os_err(&format!("open {path:?}")));
        }
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn fd_id(fd: &OwnedFd) -> Result<(u64, u64), String> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
            return Err(os_err("fstat"));
        }
        Ok((st.st_dev, st.st_ino))
    }

    fn fd_read_only(fd: &OwnedFd) -> Result<bool, String> {
        let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstatvfs(fd.as_raw_fd(), &mut vfs) } != 0 {
            return Err(os_err("fstatvfs"));
        }
        Ok(vfs.f_flag as u64 & 1 != 0)
    }

    fn mount_id(fd: &OwnedFd) -> Result<u64, String> {
        let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd()))
            .map_err(|e| format!("fdinfo: {e}"))?;
        info.lines()
            .find_map(|l| l.strip_prefix("mnt_id:"))
            .and_then(|v| v.trim().parse().ok())
            .ok_or_else(|| "fdinfo has no mnt_id".to_string())
    }

    fn writable_clone(base: &OwnedFd) -> Result<OwnedFd, String> {
        let fd = unsafe {
            libc::syscall(
                libc::SYS_open_tree,
                base.as_raw_fd(),
                c"".as_ptr(),
                OPEN_TREE_CLONE
                    | libc::O_CLOEXEC as libc::c_uint
                    | libc::AT_RECURSIVE as libc::c_uint
                    | libc::AT_EMPTY_PATH as libc::c_uint,
            )
        };
        if fd < 0 {
            return Err(os_err("open_tree"));
        }
        let tree = unsafe { OwnedFd::from_raw_fd(fd as RawFd) };
        let attr = MountAttr {
            attr_set: 0,
            attr_clr: MOUNT_ATTR_RDONLY,
            propagation: 0,
            userns_fd: 0,
        };
        let rc = unsafe {
            libc::syscall(
                libc::SYS_mount_setattr,
                tree.as_raw_fd(),
                c"".as_ptr(),
                libc::AT_EMPTY_PATH as libc::c_uint,
                &attr as *const MountAttr,
                std::mem::size_of::<MountAttr>(),
            )
        };
        if rc != 0 {
            return Err(os_err("mount_setattr"));
        }
        let rc = unsafe {
            libc::syscall(
                libc::SYS_move_mount,
                tree.as_raw_fd(),
                c"".as_ptr(),
                base.as_raw_fd(),
                c"".as_ptr(),
                MOVE_MOUNT_F_EMPTY_PATH | MOVE_MOUNT_T_EMPTY_PATH,
            )
        };
        if rc != 0 {
            return Err(os_err("move_mount"));
        }
        Ok(tree)
    }

    fn enter_cwd(policy: &Policy) -> Result<Option<u64>, String> {
        let id = (policy.cwd_dev, policy.cwd_ino);
        let at_path = cpath(Path::new(&policy.cwd))
            .and_then(|p| open_dir(&p))
            .ok()
            .filter(|fd| fd_id(fd).ok() == Some(id));
        let writable = policy.write_ids.iter().any(|w| is_cwd(policy, w));
        let (dir, mnt) = if writable {
            let base = match at_path {
                Some(fd) => fd,
                None => open_dir(c".")?,
            };
            let tree = writable_clone(&base)?;
            if fd_read_only(&tree)? {
                return Err(format!("{} is still read-only after the mount", policy.cwd));
            }
            let mnt = mount_id(&tree)?;
            (tree, Some(mnt))
        } else {
            let dir = at_path.ok_or_else(|| format!("{} changed after validation", policy.cwd))?;
            (dir, None)
        };
        if fd_id(&dir)? != id {
            return Err(format!("{} changed after validation", policy.cwd));
        }
        if unsafe { libc::fchdir(dir.as_raw_fd()) } != 0 {
            return Err(os_err("fchdir"));
        }
        Ok(mnt)
    }

    fn is_cwd(policy: &Policy, (root, dev, ino): &(String, u64, u64)) -> bool {
        *root == policy.cwd && (*dev, *ino) == (policy.cwd_dev, policy.cwd_ino)
    }

    fn validated(root: &str, dev: u64, ino: u64) -> Result<CString, String> {
        let p = Path::new(root);
        if std::fs::canonicalize(p).ok().as_deref() != Some(p) || path_id(p) != Some((dev, ino)) {
            return Err(format!("{root} is not the directory that was validated"));
        }
        cpath(p)
    }

    fn unescape(field: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(field.len());
        let mut i = 0;
        while i < field.len() {
            let oct = field
                .get(i + 1..i + 4)
                .filter(|d| field[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
            match oct {
                Some(d) => {
                    out.push(d.iter().fold(0u8, |a, c| a.wrapping_mul(8) + (c - b'0')));
                    i += 4;
                }
                None => {
                    out.push(field[i]);
                    i += 1;
                }
            }
        }
        out
    }

    pub(super) fn writable_mounts_outside(
        mountinfo: &[u8],
        roots: &[&str],
        mount_ids: &[u64],
    ) -> Vec<String> {
        let mut bad = Vec::new();
        for line in mountinfo.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let f: Vec<&[u8]> = line.split(|b| *b == b' ').collect();
            let (Some(mp), Some(opts)) = (f.get(4), f.get(5)) else {
                bad.push(String::from_utf8_lossy(line).into_owned());
                continue;
            };
            if opts.split(|b| *b == b',').any(|o| o == b"ro") {
                continue;
            }
            let id = std::str::from_utf8(f[0]).ok().and_then(|v| v.parse().ok());
            if id.is_some_and(|id| mount_ids.contains(&id)) {
                continue;
            }
            let mp = unescape(mp);
            if !roots.iter().any(|r| r.as_bytes() == mp.as_slice()) {
                bad.push(String::from_utf8_lossy(&mp).into_owned());
            }
        }
        bad
    }

    enum Setup {
        Unavailable(String),
        Failed(String),
    }

    fn enter_read_only_namespace(policy: &Policy) -> Result<(), Setup> {
        isolate()?;
        remount_roots(policy).map_err(Setup::Failed)
    }

    fn refused(what: &str, e: std::io::Error) -> Setup {
        let unavailable = match e.raw_os_error() {
            Some(libc::EPERM | libc::EACCES | libc::EINVAL | libc::ENOSYS) => true,
            Some(libc::ENOSPC) => std::fs::read_to_string("/proc/sys/user/max_user_namespaces")
                .is_ok_and(|v| v.trim() == "0"),
            _ => false,
        };
        let m = format!("{what}: {e}");
        if unavailable {
            Setup::Unavailable(m)
        } else {
            Setup::Failed(m)
        }
    }

    fn isolate() -> Result<(), Setup> {
        let check = |rc: libc::c_long, what: &str| match rc {
            0 => Ok(()),
            _ => Err(refused(what, std::io::Error::last_os_error())),
        };
        let uid = unsafe { libc::geteuid() };
        let gid = unsafe { libc::getegid() };
        check(
            unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS) }.into(),
            "unshare",
        )?;
        for (file, text) in [
            ("/proc/self/setgroups", "deny".to_string()),
            ("/proc/self/uid_map", format!("{uid} {uid} 1")),
            ("/proc/self/gid_map", format!("{gid} {gid} 1")),
        ] {
            std::fs::write(file, text).map_err(|e| refused(file, e))?;
        }
        check(
            unsafe {
                libc::mount(
                    std::ptr::null(),
                    c"/".as_ptr(),
                    std::ptr::null(),
                    libc::MS_REC | libc::MS_PRIVATE,
                    std::ptr::null(),
                )
            }
            .into(),
            "private mount of /",
        )?;
        check(tree_read_only(), "read-only mount of /")
    }

    fn remount_roots(policy: &Policy) -> Result<(), String> {
        for (root, dev, ino) in policy.write_ids.iter().filter(|w| !is_cwd(policy, w)) {
            let c = validated(root, *dev, *ino)?;
            mount_call(Some(&c), &c, libc::MS_BIND | libc::MS_REC)?;
            if path_id(Path::new(root)) != Some((*dev, *ino)) {
                return Err(format!("{root} changed while it was being mounted"));
            }
            let flags = remount_bits(mount_flags(&c)?);
            mount_call(None, &c, libc::MS_REMOUNT | libc::MS_BIND | flags)?;
            if mount_flags(&c)? & 1 != 0 {
                return Err(format!("{root} is still read-only after the remount"));
            }
        }
        for (root, dev, ino) in &policy.read_ids {
            let c = validated(root, *dev, *ino)?;
            mount_call(Some(&c), &c, libc::MS_BIND)?;
            if path_id(Path::new(root)) != Some((*dev, *ino)) {
                return Err(format!("{root} changed while it was being mounted"));
            }
            let flags = remount_bits(mount_flags(&c)?);
            mount_call(
                None,
                &c,
                libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY | flags,
            )?;
            if mount_flags(&c)? & 1 == 0 {
                return Err(format!("{root} is still writable after the remount"));
            }
        }
        let cwd_mount = enter_cwd(policy)?;
        let info = std::fs::read("/proc/self/mountinfo").map_err(|e| format!("mountinfo: {e}"))?;
        let roots: Vec<&str> = policy
            .write_ids
            .iter()
            .filter(|w| !is_cwd(policy, w))
            .map(|(r, _, _)| r.as_str())
            .collect();
        let ids: Vec<u64> = cwd_mount.into_iter().collect();
        match writable_mounts_outside(&info, &roots, &ids).first() {
            Some(m) => Err(format!("{m} is still writable")),
            None => Ok(()),
        }
    }

    fn probe_read_only_namespace(policy: &Policy) -> Result<(), Setup> {
        let mut fds = [0 as RawFd; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Err(Setup::Failed(os_err("pipe")));
        }
        let (rd, wr) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        match unsafe { libc::fork() } {
            -1 => Err(Setup::Failed(os_err("fork"))),
            0 => {
                drop(rd);
                let (code, m) = match enter_read_only_namespace(policy) {
                    Ok(()) => (0, String::new()),
                    Err(Setup::Unavailable(m)) => (2, m),
                    Err(Setup::Failed(m)) => (1, m),
                };
                let _ = std::io::Write::write_all(&mut std::fs::File::from(wr), m.as_bytes());
                unsafe { libc::_exit(code) }
            }
            pid => {
                drop(wr);
                let mut msg = String::new();
                let _ = std::fs::File::from(rd).read_to_string(&mut msg);
                let mut status = 0;
                unsafe { libc::waitpid(pid, &mut status, 0) };
                match (libc::WIFEXITED(status), libc::WEXITSTATUS(status)) {
                    (true, 0) => Ok(()),
                    (true, 2) => Err(Setup::Unavailable(msg)),
                    (true, 1) => Err(Setup::Failed(msg)),
                    _ => Err(Setup::Failed("the probe process ended abnormally".into())),
                }
            }
        }
    }

    fn mount_read_only(
        policy: &Policy,
        policy_path: &str,
        force_fallback: bool,
    ) -> Result<(), String> {
        open_cwd(policy)?;
        for (root, dev, ino) in policy
            .write_ids
            .iter()
            .chain(&policy.read_ids)
            .filter(|w| !is_cwd(policy, w))
        {
            validated(root, *dev, *ino)
                .map_err(|e| format!("tmgr: sandbox setup failed: {e}; the run does not start"))?;
        }
        let mut record = Path::new(policy_path)
            .parent()
            .and_then(|d| std::fs::File::create(d.join(crate::objectmodes::RO_RECORD)).ok());
        let threads = std::fs::read_dir("/proc/self/task").map(|d| d.count());
        let probed = if force_fallback {
            Err(Setup::Unavailable(
                "the namespace was disabled for a test".into(),
            ))
        } else {
            match threads {
                Ok(1) => probe_read_only_namespace(policy),
                Ok(_) => Err(Setup::Unavailable(
                    "the helper process has several threads".into(),
                )),
                Err(e) => Err(Setup::Failed(format!("/proc/self/task: {e}"))),
            }
        };
        let entered = probed.and_then(|()| {
            enter_read_only_namespace(policy).map_err(|e| match e {
                Setup::Unavailable(m) | Setup::Failed(m) => Setup::Failed(m),
            })
        });
        let result = match entered {
            Ok(()) => Ok("namespace".to_string()),
            Err(Setup::Unavailable(why)) => Ok(format!("fallback: {why}")),
            Err(Setup::Failed(e)) => Err(e),
        };
        let note = match &result {
            Ok(n) => n.clone(),
            Err(e) => format!("failed: {e}"),
        };
        if let Some(f) = record.as_mut() {
            let _ = std::io::Write::write_all(f, note.as_bytes());
        }
        result.map(|_| ()).map_err(|e| {
            format!("tmgr: sandbox setup failed: read-only mount: {e}; the run does not start")
        })
    }

    pub fn run(policy_path: &str, argv: &[String], force_fallback: bool) -> i32 {
        let tier = match landlock_tier(kernel_abi()) {
            Ok(t) => t,
            Err(m) => {
                eprintln!("{m}");
                return 78;
            }
        };
        let policy: Policy = match std::fs::read(policy_path)
            .map_err(|e| e.to_string())
            .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
        {
            Ok(p) => p,
            Err(e) => {
                eprintln!("tmgr: cannot read sandbox policy: {e}");
                return 78;
            }
        };
        let cwd_fd = match mount_read_only(&policy, policy_path, force_fallback)
            .and_then(|()| open_cwd(&policy))
            .and_then(|fd| {
                refuse_granted_deny_roots(&policy)?;
                Ok(fd)
            }) {
            Ok(fd) => fd,
            Err(m) => {
                eprintln!("{m}");
                return 78;
            }
        };
        if let Err(m) = restrict(&policy, tier, &cwd_fd) {
            eprintln!("{m}");
            return 78;
        }
        let e = Command::new(&argv[0]).args(&argv[1..]).exec();
        eprintln!("tmgr: cannot run {}: {e}", argv[0]);
        127
    }
}

pub fn parse_helper_args(args: &[String]) -> Result<(&str, &[String]), String> {
    match args {
        [policy, sep, argv @ ..] if sep == "--" && !argv.is_empty() => Ok((policy, argv)),
        _ => Err("usage: __sandbox-exec <policy.json> -- <command> [args...]".into()),
    }
}

pub fn exec_helper(args: &[String]) -> i32 {
    exec_helper_with(args, false)
}

pub fn exec_helper_with(args: &[String], force_fallback: bool) -> i32 {
    let (policy, argv) = match parse_helper_args(args) {
        Ok(v) => v,
        Err(m) => {
            eprintln!("tmgr: {m}");
            return 2;
        }
    };
    #[cfg(target_os = "linux")]
    {
        linux::run(policy, argv, force_fallback)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (policy, argv, force_fallback);
        eprintln!("tmgr: sandbox helper is only used on Linux");
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    struct Fx {
        _t: tempfile::TempDir,
        spec: SandboxSpec,
    }

    fn fx() -> Fx {
        let t = tempfile::Builder::new()
            .prefix("sb")
            .tempdir_in("/tmp")
            .unwrap();
        let root = t.path().canonicalize().unwrap();
        let real_home = root.join("fakehome");
        let runner_dir = root.join("runner");
        let cwd = root.join("proj");
        for d in [&real_home, &runner_dir, &cwd, &real_home.join(".ssh")] {
            fs::create_dir_all(d).unwrap();
        }
        let spec = SandboxSpec {
            session_id: "s_abcdefghij".into(),
            argv: vec!["/bin/echo".into(), "hi".into()],
            cwd,
            home: root.join("homes/s_abcdefghij"),
            real_home,
            runner_dir,
            self_exe: PathBuf::from("/usr/bin/tmgr"),
            env_pass: vec![],
            base_env: vec![],
            grants: Default::default(),
            cwd_id: None,
            network: Network::Open,
            spool: None,
            artifact_sock: None,
        };
        Fx { _t: t, spec }
    }

    fn env_of(spec: &SandboxSpec) -> BTreeMap<String, String> {
        plan(spec).unwrap().env.into_iter().collect()
    }

    fn kv(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn env_keeps_allowlist_and_replaces_home() {
        let mut f = fx();
        f.spec.base_env = vec![
            kv("PATH", "/usr/bin"),
            kv("HOME", "/real"),
            kv("LC_ALL", "C"),
            kv("USER", "u"),
            kv("OTHER", "x"),
            kv("TERM", "dumb"),
            kv("TMPDIR", "/var/folders/zz"),
        ];
        let e = env_of(&f.spec);
        assert_eq!(e["PATH"], "/usr/bin");
        assert_eq!(e["LC_ALL"], "C");
        assert_eq!(e["USER"], "u");
        assert!(!e.contains_key("OTHER"));
        assert_eq!(e["TERM"], "xterm-256color");
        let home = e["HOME"].clone();
        assert!(home.ends_with("homes/s_abcdefghij"));
        assert_eq!(e["TMPDIR"], format!("{home}/tmp"));
        assert_eq!(e["CLAUDE_CODE_TMPDIR"], format!("{home}/tmp"));
        assert_eq!(e["XDG_CONFIG_HOME"], format!("{home}/.config"));
        assert_eq!(e["TMGR_SESSION_ID"], "s_abcdefghij");
        assert_eq!(fs::metadata(&home).unwrap().mode() & 0o777, 0o700);
        assert!(Path::new(&home).join("tmp").is_dir());
        assert!(Path::new(&home).join(".local/share").is_dir());
    }

    #[test]
    fn unsandboxed_env_uses_the_callers_env_and_the_real_home() {
        let caller: BTreeMap<String, String> = [
            kv("PATH", "/opt/bin"),
            kv("GITHUB_TOKEN", "t"),
            kv("TMGR_RUN_TOKEN", "x"),
            kv("tmgr_other", "y"),
            kv("DYLD_INSERT_LIBRARIES", "/x.dylib"),
            kv("LD_PRELOAD", "/x.so"),
            kv("HOME", "/elsewhere"),
            kv("TERM", "dumb"),
        ]
        .into_iter()
        .collect();
        let fallback = vec![kv("PATH", "/usr/bin")];
        let e: BTreeMap<_, _> = unsandboxed_env(
            &caller,
            &fallback,
            Path::new("/home/u"),
            "s_abcdefghij",
            false,
            None,
        )
        .unwrap()
        .into_iter()
        .collect();
        assert_eq!(e["PATH"], "/opt/bin");
        assert_eq!(e["GITHUB_TOKEN"], "t");
        assert_eq!(e["HOME"], "/home/u");
        assert_eq!(e["TERM"], "xterm-256color");
        assert_eq!(e["TMGR_SESSION_ID"], "s_abcdefghij");
        assert!(!e.contains_key("TMGR_RUN_TOKEN"));
        assert!(!e.contains_key("tmgr_other"));
        assert!(!e.contains_key("DYLD_INSERT_LIBRARIES") && !e.contains_key("LD_PRELOAD"));
        assert!(!e.contains_key("TMGR_RUN_ID"));
        assert!(!e.contains_key("XDG_CONFIG_HOME") && !e.contains_key("TMPDIR"));
        let empty = unsandboxed_env(
            &BTreeMap::new(),
            &fallback,
            Path::new("/home/u"),
            "s_abcdefghij",
            true,
            None,
        )
        .unwrap();
        let e: BTreeMap<_, _> = empty.into_iter().collect();
        assert_eq!(e["PATH"], "/usr/bin");
        assert_eq!(e["TMGR_RUN_ID"], "s_abcdefghij");
    }

    #[test]
    fn the_unsandboxed_profile_fences_only_the_control_plane() {
        let mut f = fx();
        f.spec.self_exe = f.spec.runner_dir.join("tmgr");
        f.spec.grants.deny = vec![f.spec.real_home.join(".config/tmgr/secrets.toml")];
        let env = vec![kv("XDG_CONFIG_HOME", "/xdg/cfg")];
        let c = control_plane(&f.spec, &env);
        let profile = control_plane_profile(&c).unwrap();
        assert!(profile.starts_with("(version 1)\n(allow default)\n"));
        let q = |p: &Path| sbpl_quote(p).unwrap();
        let fenced = [
            f.spec.runner_dir.clone(),
            f.spec.home.parent().unwrap().to_path_buf(),
            f.spec.real_home.join(".config/tmgr"),
            PathBuf::from("/xdg/cfg/tmgr"),
            f.spec.real_home.join(".tmgr.dev"),
            f.spec.real_home.join(".config/tmgr/secrets.toml"),
        ];
        for d in &fenced {
            assert!(
                profile.contains(&format!("(deny file-write* (subpath {}))", q(d))),
                "{}",
                d.display()
            );
            assert!(profile.contains(&format!(
                "(deny network-outbound (remote unix-socket (subpath {})))",
                q(d)
            )));
        }
        assert!(profile.contains(&format!(
            "(deny file-write* (literal {}))",
            q(&f.spec.self_exe)
        )));
        assert!(!profile.contains("(deny network-outbound)"));
        assert!(!profile.contains("deny signal"));
        for d in [
            &f.spec.runner_dir,
            &f.spec.home.parent().unwrap().to_path_buf(),
        ] {
            assert!(profile.contains(&format!("(deny file-read* (subpath {}))", q(d))));
        }
        let paste = tmgr_ipc::dirs::PASTE_DIR_NAME;
        let own = tmgr_ipc::dirs::paste_dir(&f.spec.runner_dir).join(&f.spec.session_id);
        assert_eq!(
            c.readable,
            vec![
                f.spec.home.join(paste),
                own.join(paste),
                own.join(crate::chat::attach::DIR_NAME),
            ]
        );
        assert_eq!(
            profile.matches("file-read").count(),
            c.hidden.len() + c.readable.len() + c.stat_only.len()
        );
        assert_eq!(profile.matches("(allow file-read* (subpath").count(), 3);
        assert!(!profile.contains("(allow file-write"));
        assert!(!profile.contains("/dev/tty"));
    }

    const WRITE_OPS: [&str; 3] = ["file-write-data", "file-write-create", "file-write-unlink"];

    fn permit_write_denied(profile: &str, path: &Path) -> bool {
        WRITE_OPS.iter().all(|op| !verdict(profile, op, path))
    }

    fn permit_forms(f: &Fx) -> Vec<PathBuf> {
        let plain = f.spec.runner_dir.join("permit.toml");
        let canon = canon_lossy(&f.spec.runner_dir).join("permit.toml");
        let mut forms = vec![plain];
        push_unique(&mut forms, canon);
        forms
    }

    #[test]
    fn the_control_plane_profile_keeps_a_session_from_writing_permit_toml() {
        let mut f = fx();
        f.spec.spool = Some(f.spec.runner_dir.join("spool"));
        for spool in [None, f.spec.spool.clone()] {
            f.spec.spool = spool;
            let profile = control_plane_profile(&control_plane(&f.spec, &[])).unwrap();
            for dir in [f.spec.runner_dir.clone(), canon_lossy(&f.spec.runner_dir)] {
                assert!(profile.contains(&format!(
                    "(deny file-write* (subpath {}))",
                    sbpl_quote(&dir).unwrap()
                )));
            }
            for p in permit_forms(&f) {
                assert!(permit_write_denied(&profile, &p), "{}", p.display());
            }
            assert!(!permit_write_denied(
                &profile,
                &f.spec.cwd.join("permit.toml")
            ));
        }
    }

    #[test]
    fn the_seatbelt_profile_keeps_a_session_from_writing_permit_toml() {
        let f = fx();
        let mut paths = plan(&f.spec).unwrap().paths;
        for extra in [
            paths.runner_dir.join("spool"),
            paths.runner_dir.clone(),
            paths.runner_dir.join("permit.toml"),
        ] {
            let mut p = paths.clone();
            p.write.push(extra);
            let profile = seatbelt_profile(&p).unwrap();
            for form in permit_forms(&f) {
                assert!(permit_write_denied(&profile, &form), "{}", form.display());
            }
        }
        paths
            .write_prefixes
            .push(paths.runner_dir.to_string_lossy().into_owned());
        let profile = seatbelt_profile(&paths).unwrap();
        for form in permit_forms(&f) {
            assert!(permit_write_denied(&profile, &form));
        }
        assert!(!permit_write_denied(
            &profile,
            &f.spec.cwd.join("permit.toml")
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_real_fence_denies_writing_permit_toml_under_both_profiles() {
        let f = fx();
        let permit = f.spec.runner_dir.join("permit.toml");
        fs::write(&permit, b"desktop_may_answer = \"safe\"\n").unwrap();
        let sbox = plan(&f.spec).unwrap().paths;
        let profiles = [
            control_plane_profile(&control_plane(&f.spec, &[])).unwrap(),
            seatbelt_profile(&sbox).unwrap(),
        ];
        for profile in &profiles {
            let run = |script: String| {
                std::process::Command::new("/usr/bin/sandbox-exec")
                    .args(["-p", profile, "--", "/bin/sh", "-c", &script])
                    .status()
                    .unwrap()
                    .success()
            };
            let probe = std::process::Command::new("/usr/bin/sandbox-exec")
                .args(["-p", profile, "--", "/bin/sh", "-c", "echo started"])
                .output()
                .unwrap();
            if !String::from_utf8_lossy(&probe.stdout).contains("started") {
                let why = String::from_utf8_lossy(&probe.stderr);
                assert!(
                    why.contains("sandbox_apply"),
                    "the profile was rejected: {why}"
                );
                assert!(
                    std::env::var_os("CI").is_none(),
                    "sandbox-exec did not apply the profile in CI: {why}"
                );
                eprintln!("SKIPPED a_real_fence_denies_writing_permit_toml_under_both_profiles: sandbox-exec cannot apply a profile here ({why})");
                return;
            }
            let ok = f.spec.cwd.join("ok");
            assert!(run(format!("touch '{}'", ok.display())));
            assert!(ok.exists());
            assert!(!run(format!("touch '{}'", permit.display())));
            assert!(!run(format!("echo all > '{}'", permit.display())));
            assert!(!run(format!("rm '{}'", permit.display())));
            assert!(!run(format!(
                "mv '{}' '{}.bak'",
                permit.display(),
                permit.display()
            )));
            assert_eq!(
                fs::read(&permit).unwrap(),
                b"desktop_may_answer = \"safe\"\n"
            );
            fs::remove_file(&ok).unwrap();
        }
    }

    #[test]
    fn the_spool_is_allowed_after_every_deny_and_only_with_a_spool() {
        let mut f = fx();
        let plain = control_plane_profile(&control_plane(&f.spec, &[])).unwrap();
        assert!(!plain.contains("(allow file-read* file-write*"));
        let spool = f.spec.home.join(".cache/tmgr-manager");
        f.spec.spool = Some(spool.clone());
        let profile = control_plane_profile(&control_plane(&f.spec, &[])).unwrap();
        let allow = format!(
            "(allow file-read* file-write* (subpath {}))",
            sbpl_quote(&spool).unwrap()
        );
        let at = profile.find(&allow).expect("allow rule");
        assert_eq!(profile.matches("(allow file-read* file-write*").count(), 1);
        assert!(profile.rfind("(deny ").unwrap() < at);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_real_fence_lets_the_spool_through_and_nothing_else_under_homes() {
        let mut f = fx();
        let home = f.spec.home.clone();
        fs::create_dir_all(&home).unwrap();
        let spool = crate::manager::prepare_spool(&home).unwrap();
        f.spec.spool = Some(spool.clone());
        let profile = control_plane_profile(&control_plane(&f.spec, &[])).unwrap();
        let run = |script: String| {
            std::process::Command::new("/usr/bin/sandbox-exec")
                .args(["-p", &profile, "--", "/bin/sh", "-c", &script])
                .status()
                .unwrap()
                .success()
        };
        if !run("exit 0".into()) {
            return;
        }
        let req = spool.join("req");
        assert!(run(format!(
            "echo x > '{0}/t' && cat '{0}/t' > /dev/null",
            req.display()
        )));
        assert!(!run(format!("echo x > '{}/other'", home.display())));
        assert!(!run(format!("ls '{}' > /dev/null", home.display())));
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage";

    fn verdict(profile: &str, op: &str, path: &Path) -> bool {
        let filter = regex::Regex::new(r#"\((subpath|literal) "((?:[^"\\]|\\.)*)"\)"#).unwrap();
        let mut allowed = true;
        for line in profile.lines() {
            let Some(rest) = line.strip_prefix('(') else {
                continue;
            };
            let Some((act, rest)) = rest.split_once(' ') else {
                continue;
            };
            let allow = match act {
                "allow" => true,
                "deny" => false,
                _ => continue,
            };
            if rest.contains("(remote ") {
                continue;
            }
            let ops = rest.split('(').next().unwrap_or("");
            let op_hit = ops.split_whitespace().any(|o| match o.strip_suffix('*') {
                Some(pre) => op.starts_with(pre),
                None => o == op,
            });
            if !op_hit {
                continue;
            }
            let path_hit = filter.captures_iter(rest).any(|c| {
                let mut p = String::new();
                let mut esc = false;
                for ch in c[2].chars() {
                    esc = !esc && ch == '\\';
                    if !esc {
                        p.push(ch);
                    }
                }
                let p = PathBuf::from(p);
                match &c[1] {
                    "subpath" => path.starts_with(&p),
                    _ => path == p,
                }
            });
            if path_hit {
                allowed = allow;
            }
        }
        allowed
    }

    fn readable(profile: &str, path: &Path) -> bool {
        verdict(profile, "file-read-data", path) && verdict(profile, "file-read-metadata", path)
    }

    fn plant(dir: &Path) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let path = dir.join("0123456789abcdef.png");
        fs::write(&path, PNG).unwrap();
        path
    }

    fn own_paste_dirs(f: &Fx) -> [PathBuf; 2] {
        let paste = tmgr_ipc::dirs::PASTE_DIR_NAME;
        [
            f.spec.home.join(paste),
            tmgr_ipc::dirs::paste_dir(&f.spec.runner_dir)
                .join(&f.spec.session_id)
                .join(paste),
        ]
    }

    fn session_profile(f: &Fx) -> String {
        control_plane_profile(&control_plane(&f.spec, &[])).unwrap()
    }

    fn agents() -> [Vec<String>; 2] {
        [
            vec![
                "claude".into(),
                "--permission-mode".into(),
                "acceptEdits".into(),
            ],
            vec!["codex".into(), "--sandbox".into(), "workspace-write".into()],
        ]
    }

    #[test]
    fn control_plane_lets_the_session_read_its_pasted_image_for_claude_and_codex() {
        for argv in agents() {
            let mut f = fx();
            f.spec.argv = argv;
            let path = plant(&own_paste_dirs(&f)[0]);
            let profile = session_profile(&f);
            assert!(readable(&profile, &path), "{}", path.display());
            for a in [
                path.parent().unwrap(),
                &f.spec.home,
                f.spec.home.parent().unwrap(),
            ] {
                assert!(
                    verdict(&profile, "file-read-metadata", a),
                    "{}",
                    a.display()
                );
            }
        }
    }

    #[test]
    fn control_plane_lets_the_session_read_a_paste_stored_beside_the_runner() {
        for argv in agents() {
            let mut f = fx();
            f.spec.argv = argv;
            let path = plant(&own_paste_dirs(&f)[1]);
            let profile = session_profile(&f);
            assert!(readable(&profile, &path), "{}", path.display());
        }
    }

    #[test]
    fn control_plane_keeps_other_sessions_the_runner_and_the_rest_of_the_home_hidden() {
        let f = fx();
        let profile = session_profile(&f);
        let homes = f.spec.home.parent().unwrap();
        let other = homes.join("s_otherother");
        let pastes = tmgr_ipc::dirs::paste_dir(&f.spec.runner_dir);
        let paste = tmgr_ipc::dirs::PASTE_DIR_NAME;
        for p in [
            other.clone(),
            other.join(paste).join("ab.png"),
            other.join(".claude.json"),
            pastes.join("s_otherother").join(paste).join("ab.png"),
            f.spec.runner_dir.join("token"),
            f.spec.runner_dir.join("config.toml"),
            f.spec.runner_dir.join("runner.sock"),
            f.spec.home.join(".claude.json"),
            f.spec.home.join(".codex/auth.json"),
            f.spec.home.join(format!("{paste}-x/ab.png")),
            f.spec.home.join(format!("{paste}x")),
        ] {
            assert!(!verdict(&profile, "file-read-data", &p), "{}", p.display());
        }
        for dir in [
            homes,
            f.spec.home.as_path(),
            f.spec.runner_dir.as_path(),
            pastes.as_path(),
        ] {
            assert!(
                !verdict(&profile, "file-read-data", dir),
                "{}",
                dir.display()
            );
        }
        for p in [other.as_path(), &f.spec.runner_dir.join("token")] {
            assert!(
                !verdict(&profile, "file-read-metadata", p),
                "{}",
                p.display()
            );
        }
    }

    #[test]
    fn control_plane_never_lets_the_session_write_into_its_paste_dirs() {
        let f = fx();
        let profile = session_profile(&f);
        let paste = tmgr_ipc::dirs::PASTE_DIR_NAME;
        let own = tmgr_ipc::dirs::paste_dir(&f.spec.runner_dir).join(&f.spec.session_id);
        for dir in [
            f.spec.home.join(paste),
            own.join(paste),
            own.join(crate::chat::attach::DIR_NAME),
        ] {
            for op in ["file-write-create", "file-write-data", "file-write-unlink"] {
                assert!(!verdict(&profile, op, &dir.join("planted.png")), "{op}");
                assert!(!verdict(&profile, op, &dir), "{op}");
            }
        }
    }

    fn attachments_dir(f: &Fx, id: &str) -> PathBuf {
        tmgr_ipc::dirs::paste_dir(&f.spec.runner_dir)
            .join(id)
            .join(crate::chat::attach::DIR_NAME)
    }

    #[test]
    fn control_plane_lets_an_unsandboxed_session_read_its_chat_attachments_for_claude_and_codex() {
        use sha2::Digest;
        for argv in agents() {
            let mut f = fx();
            f.spec.argv = argv;
            for d in [f.spec.runner_dir.parent().unwrap(), &f.spec.runner_dir] {
                fs::set_permissions(d, std::os::unix::fs::PermissionsExt::from_mode(0o700))
                    .unwrap();
            }
            let store = crate::chat::blobs::BlobStore::open(&f.spec.runner_dir).unwrap();
            let bytes = b"report bytes";
            let sha: String = sha2::Sha256::digest(bytes)
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect();
            store.put_bytes(&sha, bytes).unwrap();
            let target = crate::chat::attach::resolve(
                f.spec.home.parent().unwrap(),
                &tmgr_ipc::dirs::paste_dir(&f.spec.runner_dir),
                &f.spec.session_id,
                true,
            );
            let att = tmgr_ipc::chat::Attachment {
                name: "report.txt".into(),
                mime: "text/plain".into(),
                size: bytes.len() as u64,
                sha256: sha.clone(),
            };
            let text = crate::chat::attach::turn_text("", &[att], Some(&store), Some(&target));
            let path = PathBuf::from(text.rsplit_once(": ").unwrap().1);
            assert_eq!(
                path.parent().unwrap(),
                attachments_dir(&f, &f.spec.session_id)
            );
            assert_eq!(fs::read(&path).unwrap(), bytes);
            let profile = session_profile(&f);
            assert!(readable(&profile, &path), "{}", path.display());
            assert!(!verdict(&profile, "file-write-data", &path));
        }
    }

    #[test]
    fn control_plane_keeps_other_sessions_chat_attachments_hidden() {
        let f = fx();
        let profile = session_profile(&f);
        let own = attachments_dir(&f, &f.spec.session_id);
        let name = crate::chat::attach::DIR_NAME;
        for p in [
            attachments_dir(&f, "s_otherother").join("f.txt"),
            attachments_dir(&f, "s_otherother"),
            own.with_file_name(format!("{name}-x")).join("f.txt"),
            own.with_file_name("other.txt"),
            f.spec.home.join(name).join("f.txt"),
            f.spec
                .home
                .parent()
                .unwrap()
                .join("s_otherother")
                .join(name)
                .join("f.txt"),
        ] {
            assert!(!verdict(&profile, "file-read-data", &p), "{}", p.display());
        }
    }

    #[test]
    fn a_chat_attachments_dir_planted_as_a_symlink_never_widens_the_profile() {
        let f = fx();
        let token = f.spec.runner_dir.join("token");
        fs::write(&token, b"secret").unwrap();
        let other = attachments_dir(&f, "s_otherother");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("f.txt"), b"x").unwrap();
        let own = attachments_dir(&f, &f.spec.session_id);
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&other, &own).unwrap();
        let c = control_plane(&f.spec, &[]);
        let profile = control_plane_profile(&c).unwrap();
        let [home_paste, beside_paste] = own_paste_dirs(&f);
        assert_eq!(c.readable, vec![home_paste, beside_paste, own]);
        for p in [token, other.join("f.txt"), other] {
            assert!(!verdict(&profile, "file-read-data", &p), "{}", p.display());
        }
    }

    #[test]
    fn a_symlink_out_of_the_paste_dir_resolves_to_a_hidden_path() {
        let f = fx();
        let stored = plant(&own_paste_dirs(&f)[0]);
        let dir = stored.parent().unwrap();
        let token = f.spec.runner_dir.join("token");
        fs::write(&token, b"secret").unwrap();
        let other = f.spec.home.parent().unwrap().join("s_otherother");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("note"), b"x").unwrap();
        let profile = session_profile(&f);
        for (name, target) in [("t.png", token), ("o.png", other.join("note"))] {
            let link = dir.join(name);
            std::os::unix::fs::symlink(&target, &link).unwrap();
            let resolved = link.canonicalize().unwrap();
            assert!(!verdict(&profile, "file-read-data", &resolved), "{name}");
        }
    }

    #[test]
    fn a_paste_dir_planted_as_a_symlink_never_widens_the_profile() {
        let f = fx();
        fs::create_dir_all(&f.spec.home).unwrap();
        let token = f.spec.runner_dir.join("token");
        fs::write(&token, b"secret").unwrap();
        let other = f.spec.home.parent().unwrap().join("s_otherother");
        fs::create_dir_all(&other).unwrap();
        let paste = tmgr_ipc::dirs::PASTE_DIR_NAME;
        let own = tmgr_ipc::dirs::paste_dir(&f.spec.runner_dir).join(&f.spec.session_id);
        fs::create_dir_all(&own).unwrap();
        std::os::unix::fs::symlink(&f.spec.runner_dir, f.spec.home.join(paste)).unwrap();
        std::os::unix::fs::symlink(&other, own.join(paste)).unwrap();
        let c = control_plane(&f.spec, &[]);
        let profile = control_plane_profile(&c).unwrap();
        for r in &c.readable {
            assert!(
                r.ends_with(paste) || r.ends_with(crate::chat::attach::DIR_NAME),
                "{}",
                r.display()
            );
            assert!(!r.starts_with(&other) && !f.spec.runner_dir.starts_with(r));
        }
        for p in [token, other.join("note"), f.spec.runner_dir.clone(), other] {
            assert!(!verdict(&profile, "file-read-data", &p), "{}", p.display());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_real_fence_lets_a_pasted_image_through_and_nothing_else() {
        let f = fx();
        let [own, beside] = own_paste_dirs(&f);
        let stored = plant(&own);
        let fallback = plant(&beside);
        let token = f.spec.runner_dir.join("token");
        fs::write(&token, b"secret").unwrap();
        fs::write(f.spec.home.join(".claude.json"), b"{}").unwrap();
        let other = f.spec.home.parent().unwrap().join("s_otherother");
        fs::create_dir_all(other.join(tmgr_ipc::dirs::PASTE_DIR_NAME)).unwrap();
        fs::write(
            other.join(tmgr_ipc::dirs::PASTE_DIR_NAME).join("ab.png"),
            PNG,
        )
        .unwrap();
        std::os::unix::fs::symlink(&token, stored.parent().unwrap().join("t.png")).unwrap();
        let attached = plant(&attachments_dir(&f, &f.spec.session_id));
        let profile = session_profile(&f);
        let run = |script: String| {
            std::process::Command::new("/usr/bin/sandbox-exec")
                .args(["-p", &profile, "--", "/bin/sh", "-c", &script])
                .status()
                .unwrap()
                .success()
        };
        assert_eq!(fs::read(&token).unwrap(), b"secret");
        let probe = std::process::Command::new("/usr/bin/sandbox-exec")
            .args(["-p", &profile, "--", "/bin/sh", "-c"])
            .arg(format!("echo started; cat '{}'", token.display()))
            .output()
            .unwrap();
        if !String::from_utf8_lossy(&probe.stdout).contains("started") {
            let why = String::from_utf8_lossy(&probe.stderr);
            assert!(
                why.contains("sandbox_apply"),
                "the profile was rejected: {why}"
            );
            assert!(
                std::env::var_os("CI").is_none(),
                "sandbox-exec did not apply the profile in CI: {why}"
            );
            eprintln!("SKIPPED a_real_fence_lets_a_pasted_image_through_and_nothing_else: sandbox-exec cannot apply a profile here ({why})");
            return;
        }
        assert!(!probe.status.success());
        assert!(
            String::from_utf8_lossy(&probe.stderr).contains("Operation not permitted"),
            "{}",
            String::from_utf8_lossy(&probe.stderr)
        );
        for p in [&stored, &fallback, &attached] {
            let p = p.display();
            assert!(run(format!(
                "cat '{p}' > /dev/null && stat '{p}' > /dev/null && realpath '{p}' > /dev/null"
            )));
            assert!(!run(format!("echo x > '{p}'")));
        }
        let dir = stored.parent().unwrap();
        assert!(!run(format!("echo x > '{}/planted.png'", dir.display())));
        assert!(!run(format!("cat '{}/t.png'", dir.display())));
        assert!(!run(format!("cat '{}'", token.display())));
        assert!(!run(format!(
            "cat '{}/.claude.json'",
            f.spec.home.display()
        )));
        assert!(!run(format!(
            "cat '{}/{}/ab.png'",
            other.display(),
            tmgr_ipc::dirs::PASTE_DIR_NAME
        )));
        for d in [f.spec.home.parent().unwrap(), f.spec.home.as_path()] {
            assert!(!run(format!("ls '{}' > /dev/null", d.display())));
        }
        let others = plant(&attachments_dir(&f, "s_otherother"));
        assert!(!run(format!("cat '{}'", others.display())));
        let own = attachments_dir(&f, &f.spec.session_id);
        fs::remove_file(&attached).unwrap();
        fs::remove_dir(&own).unwrap();
        std::os::unix::fs::symlink(others.parent().unwrap(), &own).unwrap();
        assert!(!run(format!(
            "cat '{}'",
            own.join(others.file_name().unwrap()).display()
        )));
    }

    #[test]
    fn the_unsandboxed_fence_covers_a_symlinked_config_dir_in_both_forms() {
        let f = fx();
        let real = f.spec.real_home.join("dotfiles/config");
        fs::create_dir_all(real.join("tmgr")).unwrap();
        std::os::unix::fs::symlink(&real, f.spec.real_home.join(".config")).unwrap();
        let c = control_plane(&f.spec, &[]);
        assert!(c.fenced.contains(&f.spec.real_home.join(".config/tmgr")));
        assert!(c.fenced.contains(&real.join("tmgr")));
    }

    #[test]
    fn prepare_unsandboxed_keeps_the_given_env_and_command() {
        let f = fx();
        let env = vec![kv("HOME", "/h")];
        let l = prepare_unsandboxed(&f.spec, env.clone()).unwrap();
        assert_eq!(l.env, env);
        assert!(l.argv.ends_with(&f.spec.argv));
        #[cfg(target_os = "macos")]
        {
            assert_eq!(l.argv[0], "/usr/bin/sandbox-exec");
            assert!(l.argv[2].starts_with("(version 1)"));
        }
        #[cfg(not(target_os = "macos"))]
        assert_eq!(l.argv, f.spec.argv);
    }

    #[test]
    fn env_pass_drops_dangerous_names() {
        let mut f = fx();
        let bad = [
            "GITHUB_TOKEN",
            "MY_SECRET",
            "API_KEY",
            "db_password",
            "AWS_PROFILE",
            "GH_HOST",
            "LD_PRELOAD",
            "DYLD_INSERT_LIBRARIES",
            "NODE_OPTIONS",
            "PYTHONSTARTUP",
            "PYTHONPATH",
            "PERL5OPT",
            "RUBYOPT",
            "BASH_ENV",
            "ENV",
            "PROMPT_COMMAND",
            "GIT_CONFIG_COUNT",
            "GIT_SSH_COMMAND",
            "TMGR_RUN_TOKEN",
            "TMGR_OTHER",
            "SSH_AUTH_SOCK",
            "DBUS_SESSION_BUS_ADDRESS",
            "XDG_RUNTIME_DIR",
        ];
        let mut base: Vec<_> = bad.iter().map(|n| kv(n, "v")).collect();
        base.push(kv("EDITOR", "vi"));
        base.push(kv("GIT_AUTHOR_NAME", "n"));
        f.spec.base_env = base;
        f.spec.env_pass = bad.iter().map(|s| s.to_string()).collect();
        f.spec.env_pass.push("EDITOR".into());
        f.spec.env_pass.push("GIT_AUTHOR_NAME".into());
        let e = env_of(&f.spec);
        for n in bad {
            assert!(!e.contains_key(n), "{n} leaked");
        }
        assert_eq!(e["EDITOR"], "vi");
        assert_eq!(e["GIT_AUTHOR_NAME"], "n");
    }

    #[test]
    fn agent_permission_config_comes_only_from_the_profile() {
        let mut f = fx();
        f.spec.base_env = vec![
            kv("OPENCODE_PERMISSION", "{}"),
            kv("OPENCODE_CONFIG", "/x.json"),
            kv("OPENCODE_CONFIG_CONTENT", "{}"),
        ];
        f.spec.env_pass = vec![
            "OPENCODE_PERMISSION".into(),
            "OPENCODE_CONFIG".into(),
            "OPENCODE_CONFIG_CONTENT".into(),
        ];
        f.spec.grants.env = vec![kv("OPENCODE_CONFIG_CONTENT", "{\"p\":1}")];
        let e = env_of(&f.spec);
        assert!(!e.contains_key("OPENCODE_PERMISSION"));
        assert!(!e.contains_key("OPENCODE_CONFIG"));
        assert_eq!(e["OPENCODE_CONFIG_CONTENT"], "{\"p\":1}");
    }

    #[test]
    fn env_pass_only_passes_listed_names() {
        let mut f = fx();
        f.spec.base_env = vec![kv("EDITOR", "vi"), kv("PAGER", "less")];
        f.spec.env_pass = vec!["EDITOR".into()];
        let e = env_of(&f.spec);
        assert!(e.contains_key("EDITOR"));
        assert!(!e.contains_key("PAGER"));
    }

    #[test]
    fn trusted_env_pass_opts_in_secret_names_but_never_loader_vars() {
        let mut f = fx();
        f.spec.base_env = vec![
            kv("A_TOKEN", "t"),
            kv("B_TOKEN", "u"),
            kv("AWS_REGION", "r"),
            kv("LD_PRELOAD", "x"),
            kv("NODE_OPTIONS", "y"),
        ];
        f.spec.env_pass = vec!["B_TOKEN".into()];
        f.spec.grants.trusted_env_pass = vec![
            "A_TOKEN".into(),
            "AWS_REGION".into(),
            "LD_PRELOAD".into(),
            "NODE_OPTIONS".into(),
        ];
        f.spec.grants.env = vec![kv("DISABLE_X", "1"), kv("DYLD_INSERT_LIBRARIES", "z")];
        let e = env_of(&f.spec);
        assert_eq!(e.get("A_TOKEN").map(String::as_str), Some("t"));
        assert!(e.contains_key("AWS_REGION"));
        assert!(!e.contains_key("B_TOKEN"));
        assert!(!e.contains_key("LD_PRELOAD") && !e.contains_key("NODE_OPTIONS"));
        assert_eq!(e.get("DISABLE_X").map(String::as_str), Some("1"));
        assert!(!e.contains_key("DYLD_INSERT_LIBRARIES"));
    }

    #[test]
    fn extra_read_roots_become_read_only_and_cannot_touch_the_deny_list() {
        let mut f = fx();
        let tool = f.spec.real_home.join(".local/share/tool");
        fs::create_dir_all(&tool).unwrap();
        f.spec.grants.extra_read = vec![tool.clone()];
        let pl = plan(&f.spec).unwrap();
        assert!(pl.paths.read.contains(&tool));
        assert!(!pl.paths.write.contains(&tool));

        let mut f = fx();
        f.spec.grants.extra_read = vec![f.spec.real_home.join(".ssh/x")];
        assert!(refusal(&f).contains("protected"));
    }

    #[test]
    fn object_directories_become_read_only_roots_and_cannot_touch_the_deny_list() {
        let mut f = fx();
        let objects = f.spec.real_home.join("repo/.git/objects");
        fs::create_dir_all(&objects).unwrap();
        let meta = objects.metadata().unwrap();
        f.spec.grants.objects_ro = vec![(objects.clone(), (meta.dev(), meta.ino()))];
        let pl = plan(&f.spec).unwrap();
        let objects = objects.canonicalize().unwrap();
        assert!(pl.paths.read.contains(&objects));
        assert!(!pl.paths.write.contains(&objects));
        assert!(!pl
            .paths
            .read
            .contains(&objects.parent().unwrap().to_path_buf()));

        let mut f = fx();
        f.spec.grants.objects_ro = vec![(f.spec.real_home.join(".ssh"), (0, 0))];
        assert!(refusal(&f).contains("protected"));
    }

    #[test]
    fn overlapping_implicit_grants_are_dropped_and_reported() {
        let mut notes = Vec::new();
        let grants = vec![
            PathBuf::from("/h/.local/share/mise"),
            PathBuf::from("/h/.cargo/bin"),
            PathBuf::from("/h/.rustup"),
        ];
        let deny = vec![
            PathBuf::from("/h/.local/share/mise/private"),
            PathBuf::from("/h"),
            PathBuf::from("/other"),
        ];
        let kept = drop_overlapping(grants, &deny[..1], &mut notes);
        assert_eq!(
            kept,
            vec![PathBuf::from("/h/.cargo/bin"), PathBuf::from("/h/.rustup")]
        );
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("/h/.local/share/mise"), "{notes:?}");
        assert!(drop_overlapping(vec![PathBuf::from("/h/.rustup")], &deny, &mut notes).is_empty());
    }

    #[test]
    fn a_secrets_directory_inside_a_toolchain_root_drops_that_grant() {
        let mut f = fx();
        let home = f.spec.real_home.clone();
        let mise = home.join(".local/share/mise");
        let cargo = home.join(".cargo/bin");
        fs::create_dir_all(mise.join("private")).unwrap();
        fs::create_dir_all(&cargo).unwrap();
        f.spec.grants.deny = vec![mise.join("private")];
        let pl = plan(&f.spec).unwrap();
        assert!(!pl.paths.read.contains(&mise.canonicalize().unwrap()));
        assert!(pl.paths.read.contains(&cargo.canonicalize().unwrap()));
        assert!(
            pl.notes.iter().any(|n| n.contains("mise")),
            "{:?}",
            pl.notes
        );
    }

    #[test]
    fn read_roots_outside_the_home_are_refused() {
        let mut f = fx();
        let elsewhere = f.spec.cwd.parent().unwrap().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        f.spec.grants.extra_read = vec![elsewhere];
        assert!(refusal(&f).contains("outside the home"));
    }

    #[test]
    fn granted_deny_paths_protect_like_the_builtin_list() {
        let mut f = fx();
        let agents = f.spec.cwd.join("agents");
        fs::create_dir_all(&agents).unwrap();
        f.spec.grants.deny = vec![agents.clone()];
        assert!(refusal(&f).contains("protected"));

        let mut f = fx();
        let agents = f.spec.cwd.parent().unwrap().join("agents");
        f.spec.grants.deny = vec![agents.clone()];
        let pl = plan(&f.spec).unwrap();
        assert!(pl.paths.deny.contains(&agents));
    }

    fn refusal(f: &Fx) -> String {
        plan(&f.spec).err().expect("must refuse")
    }

    #[test]
    fn cwd_refusals() {
        let mut f = fx();
        f.spec.cwd = PathBuf::from("/");
        assert!(refusal(&f).contains("root"));

        let mut f = fx();
        f.spec.cwd = f.spec.real_home.clone();
        assert!(refusal(&f).contains("home"));

        let mut f = fx();
        f.spec.cwd = f.spec.real_home.parent().unwrap().to_path_buf();
        assert!(refusal(&f).contains("contains it"));

        let mut f = fx();
        f.spec.cwd = f.spec.real_home.join(".ssh");
        assert!(refusal(&f).contains("protected"));

        let mut f = fx();
        let inner = f.spec.real_home.join(".ssh/keys");
        fs::create_dir_all(&inner).unwrap();
        f.spec.cwd = inner;
        assert!(refusal(&f).contains("protected"));

        let mut f = fx();
        let inner = f.spec.runner_dir.join("sessions");
        fs::create_dir_all(&inner).unwrap();
        f.spec.cwd = inner;
        assert!(refusal(&f).contains("protected"));

        let mut f = fx();
        f.spec.cwd = PathBuf::from("relative/dir");
        assert!(refusal(&f).contains("absolute"));

        let mut f = fx();
        f.spec.cwd = f.spec.cwd.join("missing");
        assert!(refusal(&f).contains("not usable"));
    }

    #[test]
    fn cwd_containing_deny_path_is_refused() {
        let mut f = fx();
        f.spec.real_home = f.spec.cwd.join("h");
        fs::create_dir_all(f.spec.real_home.join(".ssh")).unwrap();
        assert!(!refusal(&f).is_empty());
    }

    #[test]
    fn runner_binary_inside_writable_roots_is_refused() {
        let mut f = fx();
        let inside_cwd = f.spec.cwd.join("target/tmgr");
        fs::create_dir_all(inside_cwd.parent().unwrap()).unwrap();
        fs::write(&inside_cwd, "").unwrap();
        f.spec.self_exe = inside_cwd;
        let e = refusal(&f);
        assert!(e.contains("is inside the session directory"), "{e}");

        let mut f = fx();
        f.spec.self_exe = f.spec.home.join("bin/tmgr");
        assert!(refusal(&f).contains("is inside the session directory"));

        let mut f = fx();
        let link = f.spec.cwd.join("link");
        std::os::unix::fs::symlink("/usr/bin", &link).unwrap();
        f.spec.self_exe = link.join("tmgr");
        assert!(refusal(&f).contains("is inside the session directory"));

        let mut f = fx();
        f.spec.self_exe = f.spec.runner_dir.join("tmgr");
        assert!(plan(&f.spec).is_ok());
    }

    #[test]
    fn home_inside_runner_dir_is_refused() {
        let mut f = fx();
        f.spec.home = f.spec.runner_dir.join("homes/s_abcdefghij");
        assert!(refusal(&f).contains("runner directory"));
    }

    #[test]
    fn checkpoint_store_in_the_runner_dir_is_denied() {
        let f = fx();
        let p = plan(&f.spec).unwrap().paths;
        let store = p.runner_dir.join("sessions/s_abcdefghij/checkpoints.git");
        assert!(p.deny.iter().any(|d| store.starts_with(d)));
        assert!(!p.write.iter().any(|w| store.starts_with(w)));
    }

    #[test]
    fn plan_lists_deny_and_allow_roots() {
        let f = fx();
        fs::create_dir_all(f.spec.real_home.join(".cargo/registry")).unwrap();
        let p = plan(&f.spec).unwrap().paths;
        assert!(p.deny.contains(&p.real_home.join(".ssh")));
        assert!(p.deny.contains(&p.runner_dir));
        assert!(p.deny.contains(&p.home.parent().unwrap().to_path_buf()));
        assert!(p.read.contains(&p.real_home.join(".cargo/registry")));
        assert!(!p.read.contains(&p.real_home.join(".cargo")));
        assert!(!p.read.contains(&p.real_home.join(".nvm")));
        assert_eq!(p.write.len(), 2);
    }

    fn team_member_fx(member: &str) -> (Fx, PathBuf, PathBuf) {
        let mut f = fx();
        let root = f.spec.cwd.parent().unwrap().to_path_buf();
        let repo = root.join("repo");
        let pickup = root.join("repo-worktrees/queue/p_1");
        for d in ["lead", "w1", "w2"] {
            fs::create_dir_all(pickup.join(d)).unwrap();
        }
        fs::create_dir_all(&repo).unwrap();
        f.spec.cwd = pickup.join(member);
        f.spec.cwd_id = None;
        (f, repo, pickup)
    }

    fn quoted(p: &Path) -> String {
        sbpl_quote(p).unwrap()
    }

    #[test]
    fn a_team_worker_can_write_only_its_own_folder_and_home() {
        let (f, repo, pickup) = team_member_fx("w1");
        let p = plan(&f.spec).unwrap().paths;
        let own = pickup.join("w1");
        assert_eq!(p.write, vec![own.clone(), p.home.clone()]);
        for sibling in [pickup.join("w2"), pickup.join("lead"), repo] {
            assert!(
                !p.write.iter().any(|w| w.starts_with(&sibling)),
                "{sibling:?}"
            );
        }
        for ancestor in [pickup.clone(), pickup.parent().unwrap().to_path_buf()] {
            assert!(!p.write.contains(&ancestor), "{ancestor:?}");
        }
        let profile = seatbelt_profile(&p).unwrap();
        let allowed: Vec<&str> = profile
            .lines()
            .filter(|l| l.starts_with("(allow file-write* (subpath ") && !l.contains("\"/dev/fd\""))
            .collect();
        assert_eq!(
            allowed,
            vec![
                format!("(allow file-write* (subpath {}))", quoted(&own)),
                format!("(allow file-write* (subpath {}))", quoted(&p.home)),
            ]
        );
        for other in ["w2", "lead"] {
            assert!(!profile.contains(&quoted(&pickup.join(other))), "{other}");
        }
        assert!(!profile.contains(&quoted(&pickup)));
    }

    #[test]
    fn a_team_member_is_built_exactly_like_a_single_run() {
        let (w, _, _) = team_member_fx("w1");
        let (l, _, _) = team_member_fx("lead");
        let pw = plan(&w.spec).unwrap().paths;
        let pl = plan(&l.spec).unwrap().paths;
        assert_eq!(pw.write.len(), pl.write.len());
        assert_eq!(pw.deny.len(), pl.deny.len());
        assert_eq!(pw.read.len(), pl.read.len());
        assert!(pl.write.contains(&l.spec.cwd.canonicalize().unwrap()));
        assert!(!pl.write.contains(&w.spec.cwd.canonicalize().unwrap()));
    }

    #[test]
    fn sbpl_escapes_quotes_and_backslashes() {
        assert_eq!(
            sbpl_quote(Path::new("/a\"b\\c")).unwrap(),
            "\"/a\\\"b\\\\c\""
        );
        assert!(sbpl_quote(Path::new("/a\nb")).is_err());
        assert!(sbpl_quote(Path::new("/a\0b")).is_err());
    }

    #[test]
    fn profile_puts_denies_after_allows() {
        let f = fx();
        let p = plan(&f.spec).unwrap().paths;
        let s = seatbelt_profile(&p).unwrap();
        let last_allow = s.rfind("(allow file-read-data").unwrap();
        let last_write_allow = s.rfind("(allow file-write* (subpath").unwrap();
        let first_deny = s.find("(deny file-read* file-write*").unwrap();
        assert!(first_deny > last_allow && first_deny > last_write_allow);
        assert!(s.starts_with("(version 1)\n(allow default)\n"));
        assert!(s.contains(&format!(
            "(deny file-read* file-write* (subpath {}))",
            sbpl_quote(&p.real_home.join(".ssh")).unwrap()
        )));
        assert!(s.contains(&format!(
            "(deny network-outbound (remote unix-socket (subpath {})))",
            sbpl_quote(&p.runner_dir).unwrap()
        )));
        let deny_sig = s.find("(deny signal)").unwrap();
        let allow_sig = s.find("(allow signal (target same-sandbox))").unwrap();
        assert!(deny_sig < allow_sig);
        let reallow_home = s.rfind("(allow file-read* file-write* (subpath").unwrap();
        assert!(reallow_home > first_deny);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_homes_deny_follows_every_write_allow_and_only_the_session_home_is_allowed_again() {
        let f = fx();
        let p = plan(&f.spec).unwrap().paths;
        let s = seatbelt_profile(&p).unwrap();
        let homes = p.home.parent().unwrap();
        let deny = format!(
            "(deny file-read* file-write* (subpath {}))",
            sbpl_quote(homes).unwrap()
        );
        let lines: Vec<&str> = s.lines().collect();
        let at = lines
            .iter()
            .position(|l| *l == deny)
            .expect("homes deny line");
        let last_write_allow = lines
            .iter()
            .rposition(|l| l.starts_with("(allow file-write*"))
            .unwrap();
        assert!(at > last_write_allow, "{s}");
        let home = format!("(subpath {})", sbpl_quote(&p.home).unwrap());
        let tree = homes.to_str().unwrap();
        for l in &lines[at..] {
            if l.starts_with("(allow")
                && l.contains(tree)
                && !l.starts_with("(allow file-read-metadata")
            {
                assert!(l.contains(&home), "{l}");
            }
        }
        assert!(lines[at..].contains(&format!("(allow file-read* file-write* {home})").as_str()));
        for l in &lines[at + 1..] {
            if !l.starts_with("(allow ") || l.starts_with("(allow file-read-metadata (literal ") {
                continue;
            }
            for quoted in l.split('"').skip(1).step_by(2) {
                assert!(
                    !homes.starts_with(std::path::Path::new(quoted)),
                    "an allow after the homes deny names {quoted}: {l}"
                );
            }
        }
    }

    #[test]
    fn open_network_adds_no_network_rules() {
        let f = fx();
        let s = seatbelt_profile(&plan(&f.spec).unwrap().paths).unwrap();
        assert!(!s.contains("(deny network-outbound)\n"));
        assert!(!s.contains("network-inbound"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn restricted_network_rules_come_last_and_name_the_proxy_port() {
        let mut f = fx();
        f.spec.network = Network::Restricted { proxy_port: 18999 };
        let p = plan(&f.spec).unwrap().paths;
        let s = seatbelt_profile(&p).unwrap();
        let deny = s.find("(deny network-outbound)\n").unwrap();
        let home = sbpl_quote(&p.home).unwrap();
        let unix = s
            .rfind(&format!(
                "(allow network-outbound (remote unix-socket (subpath {home})))\n"
            ))
            .unwrap();
        let tcp = s
            .find("(allow network-outbound (remote tcp \"localhost:18999\"))\n")
            .unwrap();
        let inbound_deny = s.find("(deny network-inbound)\n").unwrap();
        let inbound_allow = s
            .find("(allow network-inbound (local ip \"localhost:*\"))\n")
            .unwrap();
        assert!(deny < unix && deny < tcp && inbound_deny < inbound_allow);
        assert!(s.rfind("(deny file-read-data").unwrap() < deny);
        assert_eq!(s.matches("remote tcp").count(), 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn restricted_network_sets_proxy_variables_and_empty_no_proxy() {
        let mut f = fx();
        f.spec.network = Network::Restricted { proxy_port: 4321 };
        f.spec.base_env = vec![kv("HTTPS_PROXY", "http://evil:1")];
        f.spec.env_pass = vec!["HTTPS_PROXY".into()];
        let env = env_of(&f.spec);
        for n in [
            "HTTPS_PROXY",
            "HTTP_PROXY",
            "https_proxy",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ] {
            assert_eq!(env[n], "http://127.0.0.1:4321", "{n}");
        }
        assert_eq!(env["NO_PROXY"], "");
        assert_eq!(env["no_proxy"], "");
    }

    #[test]
    fn restricted_network_needs_a_port() {
        let mut f = fx();
        f.spec.network = Network::Restricted { proxy_port: 0 };
        assert!(plan(&f.spec).is_err());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn restricted_network_is_refused_where_it_is_not_enforced() {
        let mut f = fx();
        f.spec.network = Network::Restricted { proxy_port: 4321 };
        let e = plan(&f.spec).err().unwrap();
        assert!(e.contains("network restriction is not enforced"), "{e}");
    }

    #[test]
    fn network_restriction_is_enforced_only_on_macos() {
        assert_eq!(network_restriction_enforced(), cfg!(target_os = "macos"));
    }

    #[test]
    fn home_deny_list_covers_git_and_gh_credentials() {
        let f = fx();
        let deny = home_deny_paths(&f.spec.real_home);
        for rel in [".config/gh", ".git-credentials", ".config/git/credentials"] {
            assert!(
                deny.contains(&canon_lossy(&f.spec.real_home).join(rel)),
                "{rel}"
            );
        }
    }

    #[test]
    fn home_deny_list_covers_the_desktop_app_data() {
        let f = fx();
        let deny = home_deny_paths(&f.spec.real_home);
        let home = canon_lossy(&f.spec.real_home);
        for base in ["Library/Application Support", ".local/share"] {
            let dir = home.join(base).join("dev.tmgr.desktop/decisions");
            for file in [
                "decisions.db",
                "decisions.db-wal",
                "decisions.db-shm",
                "phone-audit.jsonl",
                "phone-audit.jsonl.1",
            ] {
                assert!(deny.contains(&dir.join(file)), "{base} {file}");
            }
            for file in ["decisions.sock", "decisions.token", "inbox"] {
                assert!(
                    !deny.iter().any(|d| dir.join(file).starts_with(d)),
                    "{base} {file}"
                );
            }
        }
    }

    #[test]
    fn profile_denies_terminal_devices_last() {
        let f = fx();
        let p = plan(&f.spec).unwrap().paths;
        let s = seatbelt_profile(&p).unwrap();
        assert!(!s.contains("(allow file-write* (regex"));
        let tty = s
            .find("(deny file-read-data file-write* (regex #\"^/dev/ttys")
            .unwrap();
        let pty = s
            .find("(deny file-read-data file-write* (regex #\"^/dev/pty[p-w]")
            .unwrap();
        let legacy = s
            .find("(deny file-read-data file-write* (regex #\"^/dev/tty[p-w]")
            .unwrap();
        let last_allow = s.rfind("(allow ").unwrap();
        assert!(tty > last_allow && pty > last_allow && legacy > last_allow);
        assert!(s.contains("(literal \"/dev/tty\")"));
    }

    #[test]
    fn profile_refuses_control_characters() {
        let f = fx();
        let mut p = plan(&f.spec).unwrap().paths;
        p.read.push(PathBuf::from("/x\ny"));
        assert!(seatbelt_profile(&p).is_err());
    }

    #[test]
    fn landlock_tier_requires_abi_6() {
        for n in [-1, 0, 1, 5] {
            let e = landlock_tier(n).unwrap_err();
            assert!(e.contains("sandbox unavailable"));
            assert!(e.contains("< 6"));
        }
        assert_eq!(landlock_tier(6), Ok(LandlockTier::V6));
        assert_eq!(landlock_tier(8), Ok(LandlockTier::V6));
        assert_eq!(landlock_tier(9), Ok(LandlockTier::V9));
        assert_eq!(landlock_tier(12), Ok(LandlockTier::V9));
    }

    #[test]
    fn helper_args_parse() {
        let a: Vec<String> = ["p.json", "--", "ls", "-l"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (p, argv) = parse_helper_args(&a).unwrap();
        assert_eq!(p, "p.json");
        assert_eq!(argv, &a[2..]);
        assert!(parse_helper_args(&a[..2]).is_err());
        assert!(parse_helper_args(&a[..1]).is_err());
        assert_eq!(exec_helper(&a[..1]), 2);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_prepare_writes_private_policy_outside_home() {
        let f = fx();
        let l = prepare(&f.spec).unwrap();
        assert_eq!(l.argv[0], "/usr/bin/tmgr");
        assert_eq!(l.argv[1], "__sandbox-exec");
        assert_eq!(l.argv[3], "--");
        assert_eq!(&l.argv[4..], &f.spec.argv[..]);
        let pol = Path::new(&l.argv[2]);
        assert!(pol.starts_with(f.spec.runner_dir.canonicalize().unwrap()));
        assert_eq!(fs::metadata(pol).unwrap().mode() & 0o777, 0o600);
        let v: serde_json::Value = serde_json::from_slice(&fs::read(pol).unwrap()).unwrap();
        assert_eq!(v["write"].as_array().unwrap().len(), 2);
        assert!(v["deny"].as_array().unwrap().len() >= 2);
        assert!(v["cwd_ino"].as_u64().unwrap() > 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_team_worker_policy_writes_only_its_folder_and_home() {
        let (f, _, pickup) = team_member_fx("w1");
        let l = prepare(&f.spec).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&fs::read(&l.argv[2]).unwrap()).unwrap();
        let write: Vec<&str> = v["write"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect();
        let own = pickup.join("w1");
        assert_eq!(write.len(), 2);
        assert!(write.contains(&own.to_str().unwrap()));
        assert!(write.contains(
            &f.spec
                .home
                .canonicalize()
                .unwrap_or(f.spec.home.clone())
                .to_str()
                .unwrap()
        ));
        for other in ["w2", "lead"] {
            assert!(!write.iter().any(|w| w.contains(other)), "{other}");
        }
        assert!(!write.contains(&pickup.to_str().unwrap()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_writable_roots_may_stay_writable_mounts() {
        let info = b"22 1 8:1 / / ro,relatime shared:1 - ext4 /dev/sda1 rw\n\
30 22 8:1 /p /work/my\\040proj rw,nosuid - ext4 /dev/sda1 rw\n\
31 22 0:5 / /dev rw - devtmpfs udev rw\n\
32 22 0:6 / /work/my\\040proj/sub ro - tmpfs tmpfs rw\n";
        assert_eq!(
            linux::writable_mounts_outside(info, &["/work/my proj"], &[]),
            ["/dev"]
        );
        assert!(linux::writable_mounts_outside(info, &["/work/my proj", "/dev"], &[]).is_empty());
        assert_eq!(
            linux::writable_mounts_outside(info, &["/work/my"], &[]),
            ["/work/my proj", "/dev"]
        );
        assert_eq!(
            linux::writable_mounts_outside(info, &["/work/my"], &[31]),
            ["/work/my proj"]
        );
        assert!(linux::writable_mounts_outside(info, &[], &[30, 31]).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_policy_drops_system_roots_that_contain_a_protected_path() {
        let mut f = fx();
        f.spec.grants.deny = vec![PathBuf::from("/usr/share/tmgr-protected")];
        let l = prepare(&f.spec).unwrap();
        assert!(l.notes.iter().any(|n| n.contains("/usr")), "{:?}", l.notes);
        let v: serde_json::Value = serde_json::from_slice(&fs::read(&l.argv[2]).unwrap()).unwrap();
        let sys = v["system_read"].as_array().unwrap();
        assert!(!sys.iter().any(|p| p == "/usr"), "{sys:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_prepare_rejects_bad_session_id() {
        let mut f = fx();
        f.spec.session_id = "../x".into();
        assert!(prepare(&f.spec).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn artifact_socket_sbpl_and_control_plane_rules_are_strictly_literal_and_after_denies() {
        let mut f = fx();
        let sock_dir = f.spec.runner_dir.join("a").join(&f.spec.session_id);
        fs::create_dir_all(&sock_dir).unwrap();
        let sock = sock_dir.join("s");
        let tok = sock_dir.join("t");
        f.spec.artifact_sock = Some(sock.clone());
        f.spec.network = Network::Restricted { proxy_port: 12345 };

        let p = plan(&f.spec).unwrap();
        let env: BTreeMap<_, _> = p.env.iter().cloned().collect();
        assert_eq!(env["TMGR_ARTIFACT_SOCK"], sock.to_str().unwrap());

        let sbpl = seatbelt_profile(&p.paths).unwrap();
        let deny_net = sbpl
            .find("(deny network-outbound)\n")
            .expect("restricted network deny");
        let allow_sock = format!(
            "(allow network-outbound (remote unix-socket (literal {})))\n",
            sbpl_quote(&sock).unwrap()
        );
        let allow_sock_pos = sbpl.find(&allow_sock).expect("literal sock allow");
        assert!(
            allow_sock_pos > deny_net,
            "artifact socket allow must appear after (deny network-outbound)"
        );
        let allow_tok = format!(
            "(allow file-read-data file-read-metadata (literal {}))\n",
            sbpl_quote(&tok).unwrap()
        );
        assert!(sbpl.contains(&allow_tok));
        assert!(sbpl.contains(&format!(
            "(allow file-read-metadata (literal {}))\n",
            sbpl_quote(&sock_dir).unwrap()
        )));
        assert!(!sbpl.contains(&format!(
            "(allow file-write* (subpath {}))",
            sbpl_quote(&sock_dir).unwrap()
        )));

        let cp = control_plane(&f.spec, &p.env);
        let cp_sbpl = control_plane_profile(&cp).unwrap();
        let deny_runner_sock = cp_sbpl
            .find(&format!(
                "(deny network-outbound (remote unix-socket (subpath {})))\n",
                sbpl_quote(&f.spec.runner_dir).unwrap()
            ))
            .expect("fenced runner_dir socket deny");
        let cp_allow_pos = cp_sbpl.find(&allow_sock).expect("cp literal sock allow");
        assert!(cp_allow_pos > deny_runner_sock);
        assert!(cp_sbpl.contains(&allow_tok));
    }

    #[test]
    fn fallback_artifact_socket_root_outside_runner_dir_is_fenced_in_both_profiles() {
        let mut f = fx();
        let fb_root = f
            .spec
            .home
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("fb-art");
        let fb_dir = fb_root.join(&f.spec.session_id);
        fs::create_dir_all(&fb_dir).unwrap();
        let sock = fb_dir.join("s");
        let tok = fb_dir.join("t");
        f.spec.artifact_sock = Some(sock.clone());

        let p = plan(&f.spec).unwrap();
        let sbpl = seatbelt_profile(&p.paths).unwrap();
        let deny_fb_file = format!(
            "(deny file-read* file-write* (subpath {}))\n",
            sbpl_quote(&fb_root).unwrap()
        );
        let deny_fb_sock = format!(
            "(deny network-outbound (remote unix-socket (subpath {})))\n",
            sbpl_quote(&fb_root).unwrap()
        );
        let allow_sock = format!(
            "(allow network-outbound (remote unix-socket (literal {})))\n",
            sbpl_quote(&sock).unwrap()
        );
        let allow_tok = format!(
            "(allow file-read-data file-read-metadata (literal {}))\n",
            sbpl_quote(&tok).unwrap()
        );
        assert!(sbpl.contains(&deny_fb_file));
        assert!(sbpl.find(&allow_sock).unwrap() > sbpl.find(&deny_fb_sock).unwrap());
        assert!(sbpl.contains(&allow_tok));

        let cp = control_plane(&f.spec, &p.env);
        let cp_sbpl = control_plane_profile(&cp).unwrap();
        assert!(cp_sbpl.contains(&format!(
            "(deny file-read* (subpath {}))\n",
            sbpl_quote(&fb_root).unwrap()
        )));
        assert!(cp_sbpl.find(&allow_sock).unwrap() > cp_sbpl.find(&deny_fb_sock).unwrap());
        assert!(cp_sbpl.contains(&allow_tok));
    }

    #[test]
    fn macos_default_manager_dir_passes_sandbox_plan() {
        let mut f = fx();
        let cli_dir = f
            .spec
            .real_home
            .join("Library/Application Support/dev.tmgr.cli");
        let run = cli_dir.join("run");
        let homes = cli_dir.join("homes");
        fs::create_dir_all(&run).unwrap();
        fs::create_dir_all(&homes).unwrap();

        let mgr_dir = tmgr_ipc::dirs::manager_dir(&run);
        tmgr_ipc::dirs::ensure_private_leaf(&mgr_dir).unwrap();

        f.spec.runner_dir = run;
        f.spec.home = homes.join(&f.spec.session_id);
        f.spec.cwd = mgr_dir.clone();

        let p = plan(&f.spec).expect("macOS default manager_dir must pass sandbox::plan");
        assert_eq!(p.cwd, mgr_dir.canonicalize().unwrap());
        assert!(!overlaps(&p.cwd, &cli_dir));
        assert!(p.paths.deny.iter().any(|d| d == &cli_dir));
        assert!(seatbelt_profile(&p.paths).is_ok());

        let custom_run = cli_dir.join("dev-run");
        fs::create_dir_all(&custom_run).unwrap();
        let custom_mgr = tmgr_ipc::dirs::manager_dir(&custom_run);
        tmgr_ipc::dirs::ensure_private_leaf(&custom_mgr).unwrap();
        f.spec.runner_dir = custom_run;
        f.spec.cwd = custom_mgr;
        assert!(plan(&f.spec).is_ok());
    }
}
