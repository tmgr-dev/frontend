use crate::redact::looks_secret;
use crate::sanitize::{is_hidden, is_unsafe};
use crate::shell_history::{Entry, ShellHistory};
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tmgr_ipc::api::SuggestSource;

pub const MAX_COMPLETION: usize = 256;
const MAX_LINE: usize = 1024;
const MAX_DIR_ENTRIES: usize = 200;
const MAX_REFS: usize = 500;
const MAX_FILE: u64 = 1 << 20;
const MAX_GIT_DEPTH: usize = 8;
const MAX_ASCEND: usize = 24;
const GIT_REF_COMMANDS: [&str; 6] = [
    "checkout",
    "switch",
    "merge",
    "branch",
    "rebase",
    "cherry-pick",
];
const MAKEFILES: [&str; 3] = ["GNUmakefile", "makefile", "Makefile"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub completion: String,
    pub source: SuggestSource,
}

pub fn safe_completion(c: &str) -> bool {
    !c.is_empty()
        && c.len() <= MAX_COMPLETION
        && !c
            .chars()
            .any(|ch| ch.is_control() || is_unsafe(ch) || is_hidden(ch))
}

fn safe_name(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with('-')
        && n.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'@' | b'+' | b':' | b'-')
        })
}

fn finish(line: &str, completion: String, source: SuggestSource) -> Option<Suggestion> {
    (safe_completion(&completion) && !looks_secret(&format!("{line}{completion}")))
        .then_some(Suggestion { completion, source })
}

pub fn suggest(line: &str, cwd: Option<&str>, history: &ShellHistory) -> Option<Suggestion> {
    if line.is_empty()
        || line.len() > MAX_LINE
        || line.chars().any(char::is_control)
        || looks_secret(line)
    {
        return None;
    }
    from_history(line, cwd, history)
        .or_else(|| from_context(line, cwd))
        .or_else(|| from_path(line, cwd))
}

fn from_history(line: &str, cwd: Option<&str>, history: &ShellHistory) -> Option<Suggestion> {
    let rest = history.with_entries(|entries| rank_history(entries, line, cwd))?;
    finish(line, rest, SuggestSource::History)
}

fn rank_history(entries: &[Entry], line: &str, cwd: Option<&str>) -> Option<String> {
    let mut hits: Vec<(bool, bool, usize)> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.command.len() > line.len() && e.command.starts_with(line))
        .map(|(i, e)| {
            (
                cwd.is_some() && e.cwd.as_deref() == cwd,
                e.exit == Some(0),
                i,
            )
        })
        .collect();
    hits.sort_unstable_by(|a, b| b.cmp(a));
    hits.into_iter().find_map(|(_, _, i)| {
        let rest = &entries[i].command[line.len()..];
        (safe_completion(rest) && !looks_secret(&entries[i].command)).then(|| rest.to_string())
    })
}

fn words(line: &str) -> Option<Vec<&str>> {
    if line.ends_with(char::is_whitespace) || line.contains(['\'', '"', '\\']) {
        return None;
    }
    Some(line.split_whitespace().collect())
}

fn from_context(line: &str, cwd: Option<&str>) -> Option<Suggestion> {
    let w = words(line)?;
    let cur = *w.last()?;
    if w.len() < 2 || cur.starts_with('-') {
        return None;
    }
    let cwd = Path::new(cwd?);
    let (names, source) = match (w[0], w.get(1).copied()) {
        ("git", Some(sub)) if w.len() >= 3 && GIT_REF_COMMANDS.contains(&sub) => {
            (git_branches(cwd), SuggestSource::Git)
        }
        ("npm" | "pnpm" | "bun", Some("run")) if w.len() == 3 => {
            (npm_scripts(cwd), SuggestSource::Npm)
        }
        ("yarn", Some("run")) if w.len() == 3 => (npm_scripts(cwd), SuggestSource::Npm),
        ("yarn", _) if w.len() == 2 => (npm_scripts(cwd), SuggestSource::Npm),
        ("make", _) => (make_targets(cwd), SuggestSource::Make),
        _ => return None,
    };
    let name = names
        .into_iter()
        .find(|n| n.len() > cur.len() && n.starts_with(cur) && safe_name(n))?;
    finish(line, name[cur.len()..].to_string(), source)
}

fn read_small(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn npm_scripts(cwd: &Path) -> Vec<String> {
    let Some(text) = read_small(&cwd.join("package.json")) else {
        return Vec::new();
    };
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| {
            v.get("scripts")?
                .as_object()
                .map(|o| o.keys().cloned().collect())
        })
        .unwrap_or_default()
}

fn make_targets(cwd: &Path) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^([A-Za-z0-9_][A-Za-z0-9._/@+-]*)\s*:(?:[^=]|$)").expect("static pattern")
    });
    let Some(text) = MAKEFILES.iter().find_map(|f| read_small(&cwd.join(f))) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        if let Some(c) = re.captures(l) {
            let t = c[1].to_string();
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

fn git_dir(cwd: &Path) -> Option<PathBuf> {
    let mut dir = cwd.to_path_buf();
    for _ in 0..MAX_ASCEND {
        let dot = dir.join(".git");
        match fs::symlink_metadata(&dot) {
            Ok(m) if m.is_dir() => return Some(dot),
            Ok(m) if m.is_file() => {
                let text = read_small(&dot)?;
                let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
                let p = Path::new(target);
                return Some(if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    dir.join(p)
                });
            }
            _ => {}
        }
        if !dir.pop() {
            return None;
        }
    }
    None
}

fn common_dir(git: &Path) -> PathBuf {
    match read_small(&git.join("commondir")) {
        Some(t) => {
            let p = Path::new(t.trim());
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                git.join(p)
            }
        }
        None => git.to_path_buf(),
    }
}

fn walk_refs(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<String>) {
    if depth > MAX_GIT_DEPTH || out.len() >= MAX_REFS {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten().take(MAX_REFS) {
        let Ok(ft) = e.file_type() else { continue };
        let Some(name) = e.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let full = format!("{prefix}{name}");
        if ft.is_dir() {
            walk_refs(&e.path(), &format!("{full}/"), depth + 1, out);
        } else if ft.is_file() {
            out.push(full);
        }
        if out.len() >= MAX_REFS {
            return;
        }
    }
}

fn git_branches(cwd: &Path) -> Vec<String> {
    let Some(git) = git_dir(cwd) else {
        return Vec::new();
    };
    let common = common_dir(&git);
    let mut out = Vec::new();
    walk_refs(&common.join("refs").join("heads"), "", 0, &mut out);
    if let Some(packed) = read_small(&common.join("packed-refs")) {
        for l in packed.lines() {
            if let Some(name) = l
                .split_once(' ')
                .and_then(|(_, r)| r.strip_prefix("refs/heads/"))
            {
                if out.len() < MAX_REFS * 2 {
                    out.push(name.trim().to_string());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn from_path(line: &str, cwd: Option<&str>) -> Option<Suggestion> {
    let w = words(line)?;
    let cur = *w.last()?;
    let rooted = cur.starts_with("./") || cur.starts_with("../") || cur.starts_with('/');
    if (w.len() < 2 && !rooted) || cur.starts_with('-') || !cur.bytes().all(safe_path_byte) {
        return None;
    }
    let (dir_part, base) = match cur.rfind('/') {
        Some(i) => (&cur[..=i], &cur[i + 1..]),
        None => ("", cur),
    };
    if base.is_empty() {
        return None;
    }
    let dir = if dir_part.starts_with('/') {
        PathBuf::from(dir_part)
    } else {
        Path::new(cwd?).join(dir_part)
    };
    if !path_in_scope(&dir, cwd) {
        return None;
    }
    let show_hidden = base.starts_with('.');
    let mut best: Option<(String, bool)> = None;
    for e in fs::read_dir(&dir).ok()?.flatten().take(MAX_DIR_ENTRIES) {
        let Some(name) = e.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !name.starts_with(base)
            || (name.starts_with('.') && !show_hidden)
            || !safe_name(&name)
            || best.as_ref().is_some_and(|(b, _)| *b <= name)
        {
            continue;
        }
        let is_dir = e.path().is_dir();
        best = Some((name, is_dir));
    }
    let (name, is_dir) = best?;
    let mut completion = name[base.len()..].to_string();
    if is_dir {
        completion.push('/');
    }
    finish(line, completion, SuggestSource::Path)
}

fn lexical(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

fn path_in_scope(dir: &Path, cwd: Option<&str>) -> bool {
    let dir = lexical(dir);
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty());
    cwd.into_iter()
        .map(PathBuf::from)
        .chain(home.map(PathBuf::from))
        .any(|root| root.is_absolute() && dir.starts_with(lexical(&root)))
}

fn safe_path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'@' | b'+' | b':' | b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn entry(cmd: &str, cwd: &str, exit: i32, ts: u64) -> Entry {
        Entry {
            command: cmd.into(),
            cwd: Some(cwd.into()),
            exit: Some(exit),
            started_ms: ts,
            duration_ms: 1,
            session: "s".into(),
        }
    }

    fn store(entries: &[Entry]) -> (tempfile::TempDir, ShellHistory) {
        let d = tempfile::tempdir().unwrap();
        let h = ShellHistory::new(d.path());
        for e in entries {
            h.append(e.clone()).unwrap();
        }
        (d, h)
    }

    fn empty() -> (tempfile::TempDir, ShellHistory) {
        store(&[])
    }

    fn sug(line: &str, cwd: &Path, h: &ShellHistory) -> Option<(String, SuggestSource)> {
        suggest(line, cwd.to_str(), h).map(|s| (s.completion, s.source))
    }

    #[test]
    fn history_prefix_match_returns_the_suffix() {
        let (_d, h) = store(&[entry("git status --short", "/w", 0, 1)]);
        let got = suggest("git st", Some("/w"), &h).unwrap();
        assert_eq!(got.completion, "atus --short");
        assert_eq!(got.source, SuggestSource::History);
        assert_eq!(suggest("git status --short", Some("/w"), &h), None);
        assert_eq!(suggest("git x", Some("/w"), &h), None);
        assert_eq!(suggest("", Some("/w"), &h), None);
    }

    #[test]
    fn history_ranks_cwd_then_success_then_recency() {
        let (_d, h) = store(&[
            entry("make build-here", "/w", 1, 1),
            entry("make build-ok", "/w", 0, 2),
            entry("make build-other", "/x", 0, 3),
            entry("make build-new", "/x", 0, 4),
        ]);
        let first = |cwd| suggest("make b", Some(cwd), &h).unwrap().completion;
        assert_eq!(first("/w"), "uild-ok");
        assert_eq!(first("/x"), "uild-new");
        assert_eq!(first("/nowhere"), "uild-new");
    }

    #[test]
    fn history_skips_unsafe_and_secret_entries() {
        let (d, h) = empty();
        let mut blob = String::new();
        for c in [
            "echo ok",
            "echo bad\u{202e}rtl",
            "echo \u{1b}[31mred",
            "export API_KEY=abc",
        ] {
            blob.push_str(&serde_json::to_string(&entry(c, "/w", 0, 1)).unwrap());
            blob.push('\n');
        }
        std::fs::create_dir_all(h.path().parent().unwrap()).unwrap();
        std::fs::write(h.path(), blob).unwrap();
        let fresh = ShellHistory::new(d.path());
        fresh.with_entries(|e| assert!(e.iter().all(|x| !x.command.contains("API_KEY"))));
        assert_eq!(suggest("echo b", Some("/w"), &fresh), None);
        assert_eq!(suggest("echo \u{1b}", Some("/w"), &fresh), None);
        assert_eq!(suggest("export A", Some("/w"), &fresh), None);
        assert_eq!(
            suggest("echo o", Some("/w"), &fresh).unwrap().completion,
            "k"
        );
    }

    #[test]
    fn secret_in_typed_line_gives_no_suggestion() {
        let (_d, h) = store(&[entry("export PATH=/a:/b", "/w", 0, 1)]);
        assert!(suggest("export PA", Some("/w"), &h).is_some());
        assert_eq!(suggest("export API_KEY=abc", Some("/w"), &h), None);
    }

    #[test]
    fn history_cache_sees_appends() {
        let (_d, h) = empty();
        assert_eq!(suggest("deploy", Some("/w"), &h), None);
        h.append(entry("deploy prod", "/w", 0, 1)).unwrap();
        assert_eq!(
            suggest("deploy", Some("/w"), &h).unwrap().completion,
            " prod"
        );
        h.clear().unwrap();
        assert_eq!(suggest("deploy", Some("/w"), &h), None);
    }

    #[test]
    fn path_source_completes_the_last_word() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("src")).unwrap();
        std::fs::write(d.path().join("readme.md"), "").unwrap();
        std::fs::write(d.path().join(".hidden"), "").unwrap();
        std::fs::create_dir(d.path().join("src/components")).unwrap();
        let (_h, h) = empty();
        assert_eq!(
            sug("cat rea", d.path(), &h),
            Some(("dme.md".into(), SuggestSource::Path))
        );
        assert_eq!(
            sug("cd sr", d.path(), &h),
            Some(("c/".into(), SuggestSource::Path))
        );
        assert_eq!(
            sug("cd src/co", d.path(), &h),
            Some(("mponents/".into(), SuggestSource::Path))
        );
        assert_eq!(
            sug("cat .hid", d.path(), &h),
            Some(("den".into(), SuggestSource::Path))
        );
        assert_eq!(sug("cat h", d.path(), &h), None);
        assert_eq!(sug("cat ", d.path(), &h), None);
        assert_eq!(sug("cat src/", d.path(), &h), None);
        assert_eq!(sug("cat ~/sr", d.path(), &h), None);
        assert_eq!(sug("cat 'rea", d.path(), &h), None);
        assert_eq!(sug("rea", d.path(), &h), None);
        let abs = format!("ls {}/rea", d.path().display());
        assert_eq!(sug(&abs, d.path(), &h).unwrap().0, "dme.md");
    }

    #[test]
    fn path_source_ignores_directories_outside_cwd_and_home() {
        let d = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("readme.md"), "").unwrap();
        let (_h, h) = empty();
        let abs = format!("ls {}/rea", other.path().display());
        assert_eq!(sug(&abs, d.path(), &h), None);
        let up = format!(
            "ls {}/../{}/rea",
            d.path().display(),
            other.path().file_name().unwrap().to_str().unwrap()
        );
        assert_eq!(sug(&up, d.path(), &h), None);
        let sub = d.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("readme.md"), "").unwrap();
        let inside = format!("ls {}/sub/../sub/rea", d.path().display());
        assert!(sug(&inside, d.path(), &h).is_some());
    }

    #[test]
    fn path_source_skips_unsafe_and_spaced_names_and_caps_the_scan() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a b"), "").unwrap();
        std::fs::write(d.path().join("a$x"), "").unwrap();
        std::fs::write(d.path().join("a;rm"), "").unwrap();
        std::fs::write(d.path().join("a\u{202e}x"), "").unwrap();
        let (_h, h) = empty();
        assert_eq!(sug("cat a", d.path(), &h), None);
        std::fs::write(d.path().join("a-ok"), "").unwrap();
        assert_eq!(sug("cat a", d.path(), &h).unwrap().0, "-ok");
        let big = tempfile::tempdir().unwrap();
        for i in 0..400 {
            std::fs::write(big.path().join(format!("f{i:03}")), "").unwrap();
        }
        let t = Instant::now();
        assert!(sug("cat f", big.path(), &h).is_some());
        assert!(t.elapsed().as_millis() < 100);
    }

    fn git_repo(d: &Path) {
        let heads = d.join(".git/refs/heads");
        std::fs::create_dir_all(heads.join("feature")).unwrap();
        std::fs::write(d.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(heads.join("main"), "0\n").unwrap();
        std::fs::write(heads.join("feature/login"), "0\n").unwrap();
        std::fs::write(
            d.join(".git/packed-refs"),
            "# pack-refs\n1111111111111111111111111111111111111111 refs/heads/release-1\n1111111111111111111111111111111111111111 refs/tags/v1\n",
        )
        .unwrap();
    }

    #[test]
    fn git_source_reads_refs_without_spawning() {
        let d = tempfile::tempdir().unwrap();
        git_repo(d.path());
        let (_h, h) = empty();
        assert_eq!(
            sug("git checkout fea", d.path(), &h),
            Some(("ture/login".into(), SuggestSource::Git))
        );
        assert_eq!(
            sug("git switch rel", d.path(), &h),
            Some(("ease-1".into(), SuggestSource::Git))
        );
        assert_eq!(
            sug("git merge ma", d.path(), &h),
            Some(("in".into(), SuggestSource::Git))
        );
        assert_eq!(
            sug("git rebase m", d.path(), &h),
            Some(("ain".into(), SuggestSource::Git))
        );
        assert_eq!(
            sug("git branch -d ma", d.path(), &h),
            Some(("in".into(), SuggestSource::Git))
        );
        assert_eq!(
            sug("git cherry-pick ma", d.path(), &h).unwrap().1,
            SuggestSource::Git
        );
        assert_eq!(sug("git checkout v", d.path(), &h), None);
        assert_eq!(sug("git status ma", d.path(), &h), None);
        assert_eq!(sug("git checkout -", d.path(), &h), None);
        let sub = d.path().join("a/b");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(sug("git checkout ma", &sub, &h).unwrap().0, "in");
    }

    #[test]
    fn git_worktree_reads_the_common_refs() {
        let main = tempfile::tempdir().unwrap();
        git_repo(main.path());
        let wt = tempfile::tempdir().unwrap();
        let gd = main.path().join(".git/worktrees/wt");
        std::fs::create_dir_all(&gd).unwrap();
        std::fs::write(gd.join("commondir"), "../..\n").unwrap();
        std::fs::write(
            wt.path().join(".git"),
            format!("gitdir: {}\n", gd.display()),
        )
        .unwrap();
        let (_h, h) = empty();
        assert_eq!(
            sug("git checkout fea", wt.path(), &h).unwrap().0,
            "ture/login"
        );
    }

    #[test]
    fn npm_source_reads_package_scripts() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("package.json"),
            r#"{"scripts":{"build":"x","test:unit":"y","bad name":"z"}}"#,
        )
        .unwrap();
        let (_h, h) = empty();
        for line in [
            "npm run bu",
            "pnpm run bu",
            "bun run bu",
            "yarn bu",
            "yarn run bu",
        ] {
            assert_eq!(
                sug(line, d.path(), &h),
                Some(("ild".into(), SuggestSource::Npm)),
                "{line}"
            );
        }
        assert_eq!(sug("npm run te", d.path(), &h).unwrap().0, "st:unit");
        assert_eq!(sug("npm run ba", d.path(), &h), None);
        assert_eq!(sug("npm bu", d.path(), &h), None);
        assert_eq!(sug("npm run build -- ", d.path(), &h), None);
        let none = tempfile::tempdir().unwrap();
        assert_eq!(sug("npm run bu", none.path(), &h), None);
    }

    #[test]
    fn make_source_reads_targets() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("Makefile"),
            "CC := gcc\n.PHONY: all\nall: build\nbuild-app: dep\n\tcc x\n%.o: %.c\n\ttrue\nbad target:\n",
        )
        .unwrap();
        let (_h, h) = empty();
        assert_eq!(
            sug("make bui", d.path(), &h),
            Some(("ld-app".into(), SuggestSource::Make))
        );
        assert_eq!(
            sug("make al", d.path(), &h),
            Some(("l".into(), SuggestSource::Make))
        );
        assert_eq!(sug("make C", d.path(), &h), None);
        assert_eq!(sug("make .P", d.path(), &h), None);
        assert_eq!(sug("make -j", d.path(), &h), None);
    }

    #[test]
    fn accept_safety_rejects_controls_bidi_and_oversize() {
        for bad in [
            "a\u{1b}[31m",
            "a\u{7}",
            "a\tb",
            "a\nb",
            "a\u{7f}",
            "a\u{85}",
            "a\u{2028}",
            "a\u{2029}",
            "a\u{202e}",
            "a\u{2066}",
            "a\u{200b}",
            "a\u{200d}",
            "a\u{feff}",
            "a\u{61c}",
            "",
        ] {
            assert!(!safe_completion(bad), "{bad:?}");
        }
        assert!(safe_completion("status --short é"));
        assert!(safe_completion(&"a".repeat(256)));
        assert!(!safe_completion(&"a".repeat(257)));
    }

    #[test]
    fn names_with_metacharacters_are_not_names() {
        for bad in [
            "",
            "-rf",
            "a b",
            "a$b",
            "a;b",
            "a`b",
            "a|b",
            "a&b",
            "a>b",
            "a*b",
            "a\\b",
            "a'b",
            "a\"b",
            "a(b",
            "~x",
            "a\u{202e}",
        ] {
            assert!(!safe_name(bad), "{bad:?}");
        }
        for ok in ["main", "feature/x-1", "a.b_c@d+e:f"] {
            assert!(safe_name(ok), "{ok:?}");
        }
    }

    #[test]
    fn history_suggestion_for_ten_thousand_entries_is_fast() {
        let d = tempfile::tempdir().unwrap();
        let h = ShellHistory::new(d.path());
        let mut blob = String::new();
        for i in 0..10_000u64 {
            let e = entry(
                &format!("git commit -m message number {i} --signoff"),
                if i % 3 == 0 { "/w" } else { "/o" },
                (i % 2) as i32,
                i,
            );
            blob.push_str(&serde_json::to_string(&e).unwrap());
            blob.push('\n');
        }
        std::fs::create_dir_all(h.path().parent().unwrap()).unwrap();
        std::fs::write(h.path(), blob).unwrap();
        assert!(suggest("git c", Some("/w"), &h).is_some());
        let t = Instant::now();
        for line in [
            "git c",
            "git commit -m message number 99",
            "git commit -m message number 9999 --s",
        ] {
            assert!(suggest(line, Some("/w"), &h).is_some(), "{line}");
        }
        let per = t.elapsed() / 3;
        assert!(per.as_millis() < 30, "{per:?}");
    }
}
