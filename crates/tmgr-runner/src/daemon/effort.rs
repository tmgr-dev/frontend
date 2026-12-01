use super::*;
use std::io::Read;
use std::sync::OnceLock;
use std::time::SystemTime;

const ACK_WAIT: Duration = Duration::from_secs(2);
const ACK_TICK: Duration = Duration::from_millis(40);
const MAX_CACHE_BYTES: u64 = 2 << 20;
const MAX_CATALOG_ENTRIES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Request<'a> {
    pub model: &'a str,
    pub current: &'a str,
    pub target: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Outcome {
    pub result: Result<(), &'static str>,
    pub observed: Option<String>,
    pub wrote: bool,
}

pub(super) fn is_command(body: &str) -> bool {
    body.split_whitespace().next() == Some("/effort")
}

pub(super) fn parse(body: &str) -> Option<Result<Request<'_>, &'static str>> {
    let mut parts = body.split_whitespace();
    if parts.next()? != "/effort" {
        return None;
    }
    let (Some(model), Some(current), Some(target), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Some(Err(
            "Effort command needs model, current level and target level.",
        ));
    };
    if model.is_empty()
        || model.len() > 128
        || !model.bytes().all(|b| b.is_ascii_graphic())
        || !valid_effort(current)
        || !valid_effort(target)
    {
        return Some(Err("Effort command has an invalid model or level."));
    }
    Some(Ok(Request {
        model,
        current,
        target,
    }))
}

fn valid_effort(s: &str) -> bool {
    matches!(
        s,
        "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
    )
}

#[derive(Debug)]
struct Preset {
    display: String,
    levels: Vec<String>,
    updates: bool,
}

struct CachedCatalog {
    mtime: SystemTime,
    len: u64,
    value: Arc<Value>,
}

fn catalog_cache() -> &'static Mutex<HashMap<PathBuf, CachedCatalog>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedCatalog>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn read_catalog(path: &Path) -> Option<Arc<Value>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CACHE_BYTES {
        return None;
    }
    let mtime = meta.modified().ok()?;
    let len = meta.len();
    {
        let cache = lock(catalog_cache());
        if let Some(entry) = cache.get(path) {
            if entry.mtime == mtime && entry.len == len {
                return Some(entry.value.clone());
            }
        }
    }
    let file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::with_capacity((len as usize).min(64 << 10));
    file.take(MAX_CACHE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_CACHE_BYTES {
        return None;
    }
    let value = Arc::new(serde_json::from_slice::<Value>(&bytes).ok()?);
    let mut cache = lock(catalog_cache());
    if cache.len() >= MAX_CATALOG_ENTRIES && !cache.contains_key(path) {
        cache.clear();
    }
    cache.insert(
        path.to_path_buf(),
        CachedCatalog {
            mtime,
            len,
            value: value.clone(),
        },
    );
    Some(value)
}

fn preset(home: &Path, model: &str) -> Option<Preset> {
    let cache = read_catalog(&home.join(".codex/models_cache.json"))?;
    let mut matches = cache["models"]
        .as_array()?
        .iter()
        .filter(|m| m["slug"].as_str() == Some(model));
    let m = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let display = m["display_name"].as_str()?.trim().to_owned();
    if display.is_empty() {
        return None;
    }
    let raw_levels = m["supported_reasoning_levels"].as_array()?;
    let mut levels = Vec::with_capacity(raw_levels.len());
    for entry in raw_levels {
        let level = entry["effort"].as_str()?;
        if !valid_effort(level) || levels.iter().any(|existing: &String| existing == level) {
            return None;
        }
        levels.push(level.to_owned());
    }
    if levels.is_empty() {
        return None;
    }
    Some(Preset {
        display,
        levels,
        updates: m["supports_reasoning_effort_updates"].as_bool() == Some(true),
    })
}

pub(super) fn options(home: &Path, model: &str, current: Option<&str>) -> Option<Vec<String>> {
    let current = current?;
    let preset = preset(home, model)?;
    if !preset.updates || !preset.levels.iter().any(|level| level == current) {
        return None;
    }
    Some(
        preset
            .levels
            .into_iter()
            .filter(|level| level != "ultra" || current == "ultra")
            .collect(),
    )
}

fn status_line_effort(line: &str, needle: &[u8], levels: &[String]) -> Option<String> {
    let line = line.trim_start();
    let mut matched = 0;
    let mut end = None;
    for (i, b) in line.bytes().enumerate() {
        if !b.is_ascii_alphanumeric() {
            continue;
        }
        if b.to_ascii_lowercase() != needle[matched] {
            return None;
        }
        matched += 1;
        if matched == needle.len() {
            end = Some(i + 1);
            break;
        }
    }
    let suffix = line.get(end?..)?;
    if !suffix.starts_with(char::is_whitespace) {
        return None;
    }
    let (before_dot, after_dot) = suffix.split_once('·')?;
    if after_dot.trim().is_empty() {
        return None;
    }
    let mut tokens = before_dot.split_whitespace();
    let word = tokens.next()?;
    if let Some(extra) = tokens.next() {
        if extra != "fast" || tokens.next().is_some() {
            return None;
        }
    }
    levels.iter().find(|level| level.as_str() == word).cloned()
}

fn screen_effort(lines: &[String], display: &str, levels: &[String]) -> Option<String> {
    let needle: Vec<u8> = display
        .bytes()
        .filter(|b| b.is_ascii_alphanumeric())
        .map(|b| b.to_ascii_lowercase())
        .collect();
    if needle.is_empty() {
        return None;
    }
    let mut found: Option<String> = None;
    for line in lines.iter().rev().take(3) {
        if let Some(level) = status_line_effort(line, &needle, levels) {
            if let Some(prev) = &found {
                if prev != &level {
                    return None;
                }
            } else {
                found = Some(level);
            }
        }
    }
    found
}

fn steps(
    preset: &Preset,
    req: &Request<'_>,
    observed: &str,
) -> Result<Vec<(String, &'static [u8])>, &'static str> {
    if !preset.updates || !preset.levels.iter().any(|x| x == req.target) {
        return Err("This Codex model does not support that effort level.");
    }
    if observed != req.current {
        return Err("Effort changed since this chat was refreshed. Refresh and retry.");
    }
    let Some(from) = preset.levels.iter().position(|x| x == observed) else {
        return Err("Current effort is not supported by this model.");
    };
    let Some(to) = preset.levels.iter().position(|x| x == req.target) else {
        return Err("Target effort is not supported by this model.");
    };
    if to > from && preset.levels[from + 1..=to].iter().any(|x| x == "ultra") {
        return Err("Ultra requires Codex's interactive model picker.");
    }
    Ok((0..from.abs_diff(to))
        .map(|step| {
            if to > from {
                (preset.levels[from + step + 1].clone(), b"\x1b.".as_slice())
            } else {
                (preset.levels[from - step - 1].clone(), b"\x1b,".as_slice())
            }
        })
        .collect())
}

struct EffortGuard<'a>(&'a AtomicBool);

impl<'a> EffortGuard<'a> {
    fn acquire(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for EffortGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn apply_steps<W, V>(
    preset: &Preset,
    req: &Request<'_>,
    ack_wait: Duration,
    ack_tick: Duration,
    mut write_key: W,
    mut visible: V,
) -> Outcome
where
    W: FnMut(&[u8]) -> Result<(), &'static str>,
    V: FnMut() -> Option<String>,
{
    let Some(current) = visible() else {
        return Outcome {
            result: Err("Codex model and effort are not visible in the session status line."),
            observed: None,
            wrote: false,
        };
    };
    let plan = match steps(preset, req, &current) {
        Ok(plan) => plan,
        Err(why) => {
            return Outcome {
                result: Err(why),
                observed: Some(current),
                wrote: false,
            };
        }
    };
    let mut wrote = false;
    for (next, key) in plan {
        if let Err(why) = write_key(key) {
            return Outcome {
                result: Err(why),
                observed: visible(),
                wrote,
            };
        }
        wrote = true;
        let start = Instant::now();
        let mut latest = visible();
        while latest.as_deref() != Some(next.as_str()) && start.elapsed() < ack_wait {
            thread::sleep(ack_tick);
            latest = visible();
        }
        if latest.as_deref() != Some(next.as_str()) {
            return Outcome {
                result: Err("Codex did not confirm the effort change on its status line."),
                observed: latest,
                wrote: true,
            };
        }
    }
    Outcome {
        result: Ok(()),
        observed: visible().or_else(|| Some(req.target.to_owned())),
        wrote,
    }
}

impl Session {
    fn visible_effort(&self, preset: &Preset) -> Option<String> {
        let i = lock(&self.inner);
        screen_effort(
            &i.screen.bottom_text_without_ghosts(6),
            &preset.display,
            &preset.levels,
        )
    }

    pub(super) fn change_effort(self: &Arc<Self>, req: &Request<'_>) -> Outcome {
        let Some(_guard) = EffortGuard::acquire(&self.effort_busy) else {
            return Outcome {
                result: Err("An effort change is already in progress for this session."),
                observed: None,
                wrote: false,
            };
        };
        if self.is_exited() || lock(&self.inner).meta.profile.as_deref() != Some("codex") {
            return Outcome {
                result: Err("Effort changes require a live Codex session."),
                observed: None,
                wrote: false,
            };
        }
        let Some(preset) = preset(&self.home, req.model) else {
            return Outcome {
                result: Err("Codex model catalog is unavailable for this session."),
                observed: None,
                wrote: false,
            };
        };
        apply_steps(
            &preset,
            req,
            ACK_WAIT,
            ACK_TICK,
            |key| {
                self.write_gated(key, Instant::now(), false)
                    .map(|_| ())
                    .map_err(|_| "Codex is busy or a dialog owns input. Retry when it is waiting.")
            },
            || self.visible_effort(&preset),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_requires_explicit_model_and_stale_guard() {
        assert!(!is_command("hello"));
        assert!(is_command("/effort high"));
        assert_eq!(parse("hello"), None);
        assert_eq!(
            parse("/effort gpt-6 high low"),
            Some(Ok(Request {
                model: "gpt-6",
                current: "high",
                target: "low"
            }))
        );
        assert!(parse("/effort high").unwrap().is_err());
        assert!(parse("/effort gpt-6 high bogus").unwrap().is_err());
    }

    #[test]
    fn status_must_name_model_and_supported_level() {
        let levels = vec!["medium".to_owned(), "high".to_owned()];
        assert_eq!(
            screen_effort(
                &["GPT-6.1 Terra medium · /tmp".into()],
                "GPT-6.1-Terra",
                &levels
            )
            .as_deref(),
            Some("medium")
        );
        assert_eq!(
            screen_effort(
                &["GPT-6.1 Terra high · /tmp".into()],
                "GPT-6.1-Terra",
                &levels
            )
            .as_deref(),
            Some("high")
        );
        assert_eq!(
            screen_effort(
                &["GPT-6.2-Astra high fast · cwd".into()],
                "GPT-6.2-Astra",
                &levels
            )
            .as_deref(),
            Some("high")
        );
        assert_eq!(
            screen_effort(
                &["GPT-6.2-Astra high explanation · more".into()],
                "GPT-6.2-Astra",
                &levels
            ),
            None
        );
        assert_eq!(
            screen_effort(
                &["GPT-6.2-Astra high ·   ".into()],
                "GPT-6.2-Astra",
                &levels
            ),
            None
        );
        assert_eq!(
            screen_effort(&["GPT-60 high · /tmp".into()], "GPT-6", &levels),
            None
        );
        assert_eq!(
            screen_effort(
                &[
                    "GPT-6.2-Astra medium · /tmp".into(),
                    "GPT-6.2-Astra high · /tmp".into(),
                ],
                "GPT-6.2-Astra",
                &levels
            ),
            None
        );
        assert_eq!(
            screen_effort(&["other model high fast".into()], "GPT-6.2-Astra", &levels),
            None
        );
        assert_eq!(
            screen_effort(
                &["Agent says GPT-6.2-Astra high".into()],
                "GPT-6.2-Astra",
                &levels
            ),
            None
        );
        assert_eq!(
            screen_effort(
                &["GPT-6.2-Astra ultra fast".into()],
                "GPT-6.2-Astra",
                &levels
            ),
            None
        );
    }

    #[test]
    fn choices_come_from_the_sessions_model_catalog() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join(".codex")).unwrap();
        fs::write(home.path().join(".codex/models_cache.json"), serde_json::json!({"models": [
            {"slug": "gpt-one", "display_name": "GPT One", "supports_reasoning_effort_updates": true,
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "high"}, {"effort": "ultra"}]},
            {"slug": "gpt-two", "display_name": "GPT Two", "supports_reasoning_effort_updates": false,
             "supported_reasoning_levels": [{"effort": "medium"}]},
            {"slug": "gpt-unknown", "display_name": "GPT Unknown", "supports_reasoning_effort_updates": true,
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "turbo"}, {"effort": "high"}]},
            {"slug": "gpt-dup", "display_name": "GPT Dup", "supports_reasoning_effort_updates": true,
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "low"}]},
            {"slug": "gpt-clash", "display_name": "GPT Clash A", "supports_reasoning_effort_updates": true,
             "supported_reasoning_levels": [{"effort": "low"}]},
            {"slug": "gpt-clash", "display_name": "GPT Clash B", "supports_reasoning_effort_updates": true,
             "supported_reasoning_levels": [{"effort": "high"}]}
        ]}).to_string()).unwrap();
        assert_eq!(
            options(home.path(), "gpt-one", Some("high")),
            Some(vec!["low".into(), "high".into()])
        );
        assert_eq!(
            options(home.path(), "gpt-one", Some("ultra")),
            Some(vec!["low".into(), "high".into(), "ultra".into()])
        );
        assert_eq!(options(home.path(), "gpt-one", Some("medium")), None);
        assert_eq!(options(home.path(), "gpt-one", None), None);
        assert_eq!(options(home.path(), "gpt-two", Some("medium")), None);
        assert_eq!(options(home.path(), "gpt-unknown", Some("low")), None);
        assert_eq!(options(home.path(), "gpt-dup", Some("low")), None);
        assert_eq!(options(home.path(), "gpt-clash", Some("low")), None);
        assert_eq!(options(home.path(), "not-there", None), None);
    }

    #[test]
    fn stale_or_unsupported_requests_never_produce_keys() {
        let preset = Preset {
            display: "GPT One".into(),
            levels: vec!["low".into(), "medium".into(), "high".into(), "ultra".into()],
            updates: true,
        };
        let request = Request {
            model: "gpt-one",
            current: "medium",
            target: "high",
        };
        assert_eq!(steps(&preset, &request, "medium").unwrap().len(), 1);
        assert!(steps(&preset, &request, "low").is_err());
        assert!(steps(
            &preset,
            &Request {
                target: "max",
                ..request.clone()
            },
            "medium"
        )
        .is_err());
        assert!(steps(
            &preset,
            &Request {
                target: "ultra",
                ..request
            },
            "medium"
        )
        .is_err());
    }

    #[test]
    fn partial_transition_reconciles_intermediate_effort() {
        let preset = Preset {
            display: "GPT One".into(),
            levels: vec!["low".into(), "medium".into(), "high".into()],
            updates: true,
        };
        let req = Request {
            model: "gpt-one",
            current: "low",
            target: "high",
        };
        let current = std::cell::RefCell::new("low".to_owned());
        let mut writes = 0usize;
        let outcome = apply_steps(
            &preset,
            &req,
            Duration::from_millis(5),
            Duration::from_millis(1),
            |_key| {
                writes += 1;
                if writes == 1 {
                    *current.borrow_mut() = "medium".to_owned();
                    Ok(())
                } else {
                    Err("busy on second step")
                }
            },
            || Some(current.borrow().clone()),
        );
        assert_eq!(outcome.result, Err("busy on second step"));
        assert_eq!(outcome.observed.as_deref(), Some("medium"));
        assert!(outcome.wrote);
    }

    #[test]
    fn effort_guard_rejects_concurrent_acquisition_and_releases_on_drop() {
        let flag = AtomicBool::new(false);
        let g1 = EffortGuard::acquire(&flag).expect("first acquire");
        assert!(EffortGuard::acquire(&flag).is_none());
        drop(g1);
        assert!(EffortGuard::acquire(&flag).is_some());
    }

    #[test]
    fn post_write_timeout_without_visible_status_marks_effort_unknown() {
        let preset = Preset {
            display: "GPT One".into(),
            levels: vec!["medium".into(), "high".into()],
            updates: true,
        };
        let req = Request {
            model: "gpt-one",
            current: "medium",
            target: "high",
        };
        let visible_state = std::cell::RefCell::new(Some("medium".to_owned()));
        let outcome = apply_steps(
            &preset,
            &req,
            Duration::from_millis(5),
            Duration::from_millis(1),
            |_key| {
                *visible_state.borrow_mut() = None;
                Ok(())
            },
            || visible_state.borrow().clone(),
        );
        assert!(outcome.result.is_err());
        assert_eq!(outcome.observed, None);
        assert!(outcome.wrote);
    }
}
