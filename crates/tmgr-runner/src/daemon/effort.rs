use super::*;

const ACK_WAIT: Duration = Duration::from_secs(2);
const ACK_TICK: Duration = Duration::from_millis(40);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Request<'a> {
    pub model: &'a str,
    pub current: &'a str,
    pub target: &'a str,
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

fn preset(home: &Path, model: &str) -> Option<Preset> {
    let bytes = fs::read(home.join(".codex/models_cache.json")).ok()?;
    if bytes.len() > 2 << 20 {
        return None;
    }
    let cache: Value = serde_json::from_slice(&bytes).ok()?;
    let m = cache["models"]
        .as_array()?
        .iter()
        .find(|m| m["slug"] == model)?;
    let display = m["display_name"].as_str()?.to_owned();
    let levels = m["supported_reasoning_levels"]
        .as_array()?
        .iter()
        .filter_map(|x| x["effort"].as_str())
        .filter(|e| valid_effort(e))
        .map(str::to_owned)
        .collect();
    Some(Preset {
        display,
        levels,
        updates: m["supports_reasoning_effort_updates"].as_bool() == Some(true),
    })
}

pub(super) fn options(home: &Path, model: &str, current: Option<&str>) -> Option<Vec<String>> {
    let preset = preset(home, model)?;
    if !preset.updates {
        return None;
    }
    Some(
        preset
            .levels
            .into_iter()
            .filter(|level| level != "ultra" || current == Some("ultra"))
            .collect(),
    )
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
    lines.iter().rev().take(3).find_map(|line| {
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
        if !suffix.contains('·') {
            return None;
        }
        suffix.split_whitespace().next().and_then(|word| {
            let word = word.trim_matches(|c: char| !c.is_ascii_alphabetic());
            levels.iter().find(|level| level.as_str() == word).cloned()
        })
    })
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

impl Session {
    fn visible_effort(&self, preset: &Preset) -> Option<String> {
        let i = lock(&self.inner);
        screen_effort(
            &i.screen.bottom_text_without_ghosts(6),
            &preset.display,
            &preset.levels,
        )
    }

    pub(super) fn change_effort(self: &Arc<Self>, req: &Request<'_>) -> Result<(), &'static str> {
        if self.is_exited() || lock(&self.inner).meta.profile.as_deref() != Some("codex") {
            return Err("Effort changes require a live Codex session.");
        }
        let Some(preset) = preset(&self.home, req.model) else {
            return Err("Codex model catalog is unavailable for this session.");
        };
        let Some(current) = self.visible_effort(&preset) else {
            return Err("Codex model and effort are not visible in the session status line.");
        };
        for (next, key) in steps(&preset, req, &current)? {
            self.write_gated(key, Instant::now(), false)
                .map_err(|_| "Codex is busy or a dialog owns input. Retry when it is waiting.")?;
            let start = Instant::now();
            while start.elapsed() < ACK_WAIT {
                if self.visible_effort(&preset).as_deref() == Some(next.as_str()) {
                    break;
                }
                thread::sleep(ACK_TICK);
            }
            if self.visible_effort(&preset).as_deref() != Some(next.as_str()) {
                return Err("Codex did not confirm the effort change on its status line.");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_requires_explicit_model_and_stale_guard() {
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
             "supported_reasoning_levels": [{"effort": "medium"}]}
        ]}).to_string()).unwrap();
        assert_eq!(
            options(home.path(), "gpt-one", Some("high")),
            Some(vec!["low".into(), "high".into()])
        );
        assert_eq!(
            options(home.path(), "gpt-one", Some("ultra")),
            Some(vec!["low".into(), "high".into(), "ultra".into()])
        );
        assert_eq!(options(home.path(), "gpt-two", Some("medium")), None);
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
}
