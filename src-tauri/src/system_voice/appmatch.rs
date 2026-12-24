use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct AppEntry {
  pub name: String,
  pub names: Vec<String>,
  pub bundle_id: String,
  pub path: String,
  pub running: bool,
  pub pid: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MatchOutcome {
  Matched(AppEntry),
  Ambiguous(Vec<AppEntry>),
  NoMatch,
}

const BUILTIN_ALIASES: &[(&str, &[&str])] = &[
  ("Telegram", &["телеграм", "телеграмм", "телега", "телеграма", "telegram"]),
  ("Google Chrome", &["хром", "гугл хром", "гугл хроме", "google chrome", "chrome"]),
  ("Safari", &["сафари"]),
  (
    "Visual Studio Code",
    &[
      "вскод",
      "вс код",
      "вэс код",
      "в эс код",
      "визуал студио код",
      "visual studio code",
      "vs code",
      "vscode",
    ],
  ),
  ("Terminal", &["терминал"]),
  ("iTerm", &["айтерм", "ай терм", "итерм", "iterm"]),
  ("Slack", &["слак", "слэк"]),
  ("zoom.us", &["зум", "zoom"]),
  ("Notion", &["нотион", "ношен"]),
  ("Obsidian", &["обсидиан"]),
  ("Finder", &["финдер"]),
  ("Mail", &["почта", "майл"]),
  ("Notes", &["заметки"]),
  ("System Settings", &["настройки", "системные настройки", "system preferences"]),
  ("Calendar", &["календарь"]),
  ("Music", &["музыка"]),
  ("Cursor", &["курсор", "cursor"]),
  ("Warp", &["warp", "варп"]),
  ("TMGR", &["тмгр", "ти эм джи ар", "тиэмджиар", "tmgr"]),
  ("WhatsApp", &["ватсап", "вотсап", "ватсапп", "whatsapp"]),
  ("Discord", &["дискорд"]),
  ("Figma", &["фигма"]),
];

const MAX_USER_ALIASES_CHARS: usize = 4000;
const THRESHOLD: f32 = 42.0;
const AMBIGUITY_MARGIN: f32 = 6.0;
const RUNNING_BONUS: f32 = 8.0;
const ALIAS_SCORE: f32 = 100.0;
const EXACT_SCORE: f32 = 90.0;
const TRANSLIT_EXACT_SCORE: f32 = 88.0;
const WORD_SCORE: f32 = 65.0;
const PREFIX_SCORE: f32 = 60.0;

fn normalize(s: &str) -> String {
  let lowered: String = s
    .to_lowercase()
    .chars()
    .map(|c| if c == 'ё' { 'е' } else { c })
    .map(|c| if c.is_alphanumeric() { c } else { ' ' })
    .collect();
  let mut words: Vec<&str> = lowered.split_whitespace().collect();
  if words.len() > 1 && matches!(words.last(), Some(&"app") | Some(&"приложение")) {
    words.pop();
  }
  words.join(" ")
}

fn compact(s: &str) -> String {
  s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn translit(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  for c in s.chars() {
    match c {
      'а' => out.push('a'),
      'б' => out.push('b'),
      'в' => out.push('v'),
      'г' => out.push('g'),
      'д' => out.push('d'),
      'е' | 'э' => out.push('e'),
      'ж' => out.push_str("zh"),
      'з' => out.push('z'),
      'и' | 'ы' => out.push('i'),
      'й' => out.push('y'),
      'к' => out.push('k'),
      'л' => out.push('l'),
      'м' => out.push('m'),
      'н' => out.push('n'),
      'о' => out.push('o'),
      'п' => out.push('p'),
      'р' => out.push('r'),
      'с' => out.push('s'),
      'т' => out.push('t'),
      'у' => out.push('u'),
      'ф' => out.push('f'),
      'х' => out.push('h'),
      'ц' => out.push_str("ts"),
      'ч' => out.push_str("ch"),
      'ш' => out.push_str("sh"),
      'щ' => out.push_str("sch"),
      'ю' => out.push_str("yu"),
      'я' => out.push_str("ya"),
      'ъ' | 'ь' => {}
      other => out.push(other),
    }
  }
  out
}

fn phonetic(s: &str) -> String {
  let s = s.replace("ck", "k").replace("ph", "f").replace("ee", "i").replace("oo", "u");
  let chars: Vec<char> = s.chars().collect();
  let mut out = String::with_capacity(s.len());
  for (i, &c) in chars.iter().enumerate() {
    let mapped = match c {
      'c' if matches!(chars.get(i + 1), Some('e' | 'i' | 'y')) => 's',
      'c' | 'q' => 'k',
      'w' => 'v',
      'y' => 'i',
      'x' => 'k',
      other => other,
    };
    if !out.ends_with(mapped) {
      out.push(mapped);
    }
  }
  out
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
  let mut prev: Vec<usize> = (0..=b.len()).collect();
  for (i, ca) in a.iter().enumerate() {
    let mut cur = vec![i + 1];
    for (j, cb) in b.iter().enumerate() {
      let cost = usize::from(ca != cb);
      cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
    }
    prev = cur;
  }
  prev[b.len()]
}

fn similarity(a: &str, b: &str) -> f32 {
  let a: Vec<char> = a.chars().collect();
  let b: Vec<char> = b.chars().collect();
  let longest = a.len().max(b.len());
  if longest == 0 {
    return 0.0;
  }
  1.0 - levenshtein(&a, &b) as f32 / longest as f32
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
  let mut it = hay.chars();
  needle.chars().all(|c| it.any(|h| h == c))
}

fn builtin_aliases() -> HashMap<String, Vec<String>> {
  let mut map: HashMap<String, Vec<String>> = HashMap::new();
  for (canonical, aliases) in BUILTIN_ALIASES {
    for alias in *aliases {
      map.entry(compact(&normalize(alias))).or_default().push((*canonical).to_string());
    }
  }
  map
}

fn merge_user_aliases(map: &mut HashMap<String, Vec<String>>, text: &str) {
  let text: String = text.chars().take(MAX_USER_ALIASES_CHARS).collect();
  for line in text.lines() {
    let Some((canonical, aliases)) = line.split_once('=') else {
      continue;
    };
    let canonical = canonical.trim();
    if canonical.is_empty() {
      continue;
    }
    for alias in aliases.split(',') {
      let key = compact(&normalize(alias));
      if !key.is_empty() {
        map.entry(key).or_default().insert(0, canonical.to_string());
      }
    }
  }
}

fn name_matches_canonical(name_key: &str, canonical_key: &str) -> bool {
  match name_key.strip_prefix(canonical_key) {
    Some(rest) => rest.chars().all(|c| c.is_ascii_digit()),
    None => false,
  }
}

fn score_name(query: &str, translit_query: &str, name: &str) -> f32 {
  let name_norm = normalize(name);
  let name_key = compact(&name_norm);
  if name_key.is_empty() {
    return 0.0;
  }
  let words: Vec<&str> = name_norm.split(' ').collect();
  let qlen = query.chars().count();
  let tlen = translit_query.chars().count();
  if query == name_key {
    return EXACT_SCORE;
  }
  if translit_query == name_key {
    return TRANSLIT_EXACT_SCORE;
  }
  let mut best = 0.0f32;
  for (q, len) in [(query, qlen), (translit_query, tlen)] {
    if len < 3 {
      continue;
    }
    if words.len() > 1 && words.contains(&q) {
      best = best.max(WORD_SCORE);
    }
    if name_key.starts_with(q) {
      best = best.max(PREFIX_SCORE + 10.0 * len as f32 / name_key.chars().count() as f32);
    } else if words.iter().any(|w| w.starts_with(q)) {
      best = best.max(PREFIX_SCORE - 5.0);
    }
  }
  if best > 0.0 {
    return best;
  }
  let pq = phonetic(translit_query);
  if pq.chars().count() < 3 {
    return 0.0;
  }
  let candidates = std::iter::once(name_key.clone()).chain(words.iter().map(|w| w.to_string()));
  for cand in candidates {
    let pn = phonetic(&cand);
    let sim = similarity(&pq, &pn);
    if sim >= 0.7 {
      best = best.max(20.0 + 30.0 * sim);
    }
    let (ql, nl) = (pq.chars().count(), pn.chars().count());
    if ql >= 4 && ql * 3 >= nl * 2 && is_subsequence(&pq, &pn) && sim >= 0.6 {
      best = best.max(THRESHOLD + 4.0 * ql as f32 / nl as f32);
    }
  }
  best
}

fn score_app(query: &str, translit_query: &str, canonicals: &[String], app: &AppEntry) -> f32 {
  let all_names = || std::iter::once(&app.name).chain(app.names.iter());
  let mut best = 0.0f32;
  for canonical in canonicals {
    let canonical_key = compact(&normalize(canonical));
    if all_names().any(|n| name_matches_canonical(&compact(&normalize(n)), &canonical_key)) {
      best = ALIAS_SCORE;
    }
  }
  if best == 0.0 {
    for name in all_names() {
      best = best.max(score_name(query, translit_query, name));
    }
  }
  if best >= THRESHOLD && app.running {
    best += RUNNING_BONUS;
  }
  best
}

fn app_identity(app: &AppEntry) -> String {
  if app.bundle_id.is_empty() {
    app.name.to_lowercase()
  } else {
    app.bundle_id.to_lowercase()
  }
}

pub fn resolve(query: &str, user_aliases: &str, apps: &[AppEntry]) -> MatchOutcome {
  let query_norm = normalize(query);
  let query_key = compact(&query_norm);
  if query_key.is_empty() {
    return MatchOutcome::NoMatch;
  }
  let translit_key = translit(&query_key);
  let mut aliases = builtin_aliases();
  merge_user_aliases(&mut aliases, user_aliases);
  let canonicals = aliases.get(&query_key).cloned().unwrap_or_default();

  let mut seen = std::collections::HashSet::new();
  let mut scored: Vec<(f32, &AppEntry)> = apps
    .iter()
    .filter(|app| seen.insert(app_identity(app)))
    .map(|app| (score_app(&query_key, &translit_key, &canonicals, app), app))
    .filter(|(score, _)| *score >= THRESHOLD)
    .collect();
  scored.sort_by(|a, b| b.0.total_cmp(&a.0));

  match scored.as_slice() {
    [] => MatchOutcome::NoMatch,
    [(_, only)] => MatchOutcome::Matched((*only).clone()),
    [(s1, a1), (s2, a2), ..] if s1 - s2 < AMBIGUITY_MARGIN => MatchOutcome::Ambiguous(vec![(*a1).clone(), (*a2).clone()]),
    [(_, top), ..] => MatchOutcome::Matched((*top).clone()),
  }
}

#[cfg(target_os = "macos")]
mod macos {
  use super::AppEntry;
  use objc2::rc::Retained;
  use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration,
  };
  use objc2_foundation::{NSString, NSURL};
  use std::path::{Path, PathBuf};
  use std::sync::Mutex;
  use std::time::{Duration, Instant};

  const SELF_BUNDLE_ID: &str = "dev.tmgr.desktop";
  const CACHE_TTL: Duration = Duration::from_secs(60);

  static CACHE: Mutex<Option<(Instant, Vec<AppEntry>)>> = Mutex::new(None);

  fn scan_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["/Applications", "/System/Applications", "/System/Applications/Utilities"]
      .iter()
      .map(PathBuf::from)
      .collect();
    if let Some(home) = std::env::var_os("HOME") {
      dirs.push(Path::new(&home).join("Applications"));
    }
    dirs
  }

  fn read_bundle(path: &Path) -> Option<AppEntry> {
    let plist = plist::Value::from_file(path.join("Contents/Info.plist")).ok()?;
    let dict = plist.as_dictionary()?;
    let get = |key: &str| dict.get(key).and_then(|v| v.as_string()).map(str::to_string);
    let file_stem = path.file_stem()?.to_string_lossy().to_string();
    let display = get("CFBundleDisplayName");
    let bundle_name = get("CFBundleName");
    let bundle_id = get("CFBundleIdentifier").unwrap_or_default();
    let name = display.clone().or_else(|| bundle_name.clone()).unwrap_or_else(|| file_stem.clone());
    let mut names = vec![file_stem];
    names.extend(display);
    names.extend(bundle_name);
    if let Some(last) = bundle_id.rsplit('.').next().filter(|s| !s.is_empty()) {
      names.push(last.to_string());
    }
    names.dedup();
    Some(AppEntry {
      name,
      names,
      bundle_id,
      path: path.to_string_lossy().to_string(),
      running: false,
      pid: None,
    })
  }

  fn installed_apps() -> Vec<AppEntry> {
    let mut out = Vec::new();
    for dir in scan_dirs() {
      let Ok(entries) = std::fs::read_dir(dir) else { continue };
      for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("app") {
          out.extend(read_bundle(&path));
        }
      }
    }
    out
  }

  struct Running {
    name: String,
    bundle_id: String,
    pid: i32,
    path: String,
  }

  fn running_apps() -> Vec<Running> {
    let workspace = NSWorkspace::sharedWorkspace();
    workspace
      .runningApplications()
      .iter()
      .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
      .map(|app| Running {
        name: app.localizedName().map(|n| n.to_string()).unwrap_or_default(),
        bundle_id: app.bundleIdentifier().map(|b| b.to_string()).unwrap_or_default(),
        pid: app.processIdentifier(),
        path: app.bundleURL().and_then(|u| u.path()).map(|p| p.to_string()).unwrap_or_default(),
      })
      .collect()
  }

  fn merge_running(installed: &[AppEntry], running: Vec<Running>) -> Vec<AppEntry> {
    let mut apps: Vec<AppEntry> = installed
      .iter()
      .cloned()
      .map(|mut a| {
        a.running = false;
        a.pid = None;
        a
      })
      .collect();
    for r in running {
      let slot = apps
        .iter_mut()
        .find(|a| (!r.bundle_id.is_empty() && a.bundle_id == r.bundle_id) || (!r.path.is_empty() && a.path == r.path));
      match slot {
        Some(app) => {
          app.running = true;
          app.pid = Some(r.pid);
          if !r.name.is_empty() && !app.names.contains(&r.name) {
            app.names.push(r.name);
          }
        }
        None if !r.name.is_empty() => apps.push(AppEntry {
          names: vec![r.name.clone()],
          name: r.name,
          bundle_id: r.bundle_id,
          path: r.path,
          running: true,
          pid: Some(r.pid),
        }),
        None => {}
      }
    }
    apps.retain(|a| a.bundle_id != SELF_BUNDLE_ID);
    apps
  }

  pub fn list_apps() -> Vec<AppEntry> {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let fresh = matches!(&*cache, Some((at, _)) if at.elapsed() < CACHE_TTL);
    if !fresh {
      *cache = Some((Instant::now(), installed_apps()));
    }
    let installed = &cache.as_ref().map(|(_, apps)| apps.as_slice()).unwrap_or_default();
    merge_running(installed, running_apps())
  }

  fn running_application(app: &super::AppEntry) -> Option<Retained<NSRunningApplication>> {
    let pid = app.pid?;
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
  }

  #[allow(deprecated)]
  pub fn activate_pid(pid: i32) -> Result<(), String> {
    let Some(running) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else {
      return Err(format!("process {pid} is no longer running"));
    };
    if running.isTerminated() {
      return Err(format!("process {pid} has terminated"));
    }
    let options = NSApplicationActivationOptions::ActivateAllWindows | NSApplicationActivationOptions::ActivateIgnoringOtherApps;
    if running.activateWithOptions(options) {
      Ok(())
    } else {
      Err(format!("failed to activate process {pid}"))
    }
  }

  #[allow(deprecated)]
  pub fn activate(app: &super::AppEntry) -> Result<(), String> {
    if let Some(running) = running_application(app) {
      let options = NSApplicationActivationOptions::ActivateAllWindows | NSApplicationActivationOptions::ActivateIgnoringOtherApps;
      if running.activateWithOptions(options) {
        return Ok(());
      }
    }
    if app.path.is_empty() {
      return Err(format!("cannot launch {}: no bundle path", app.name));
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(&app.path));
    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setActivates(true);
    NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(&url, &config, None);
    Ok(())
  }
}

#[cfg(target_os = "macos")]
pub fn list_apps() -> Vec<AppEntry> {
  macos::list_apps()
}

#[cfg(target_os = "macos")]
pub fn activate(app: &AppEntry) -> Result<(), String> {
  macos::activate(app)
}

#[cfg(target_os = "macos")]
pub fn activate_pid(pid: i32) -> Result<(), String> {
  macos::activate_pid(pid)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde::Deserialize;

  #[derive(Deserialize)]
  struct FixtureApp {
    name: String,
    #[serde(default)]
    names: Vec<String>,
    bundle_id: String,
    #[serde(default)]
    running: bool,
  }

  #[derive(Deserialize)]
  struct Case {
    query: String,
    expect: Option<String>,
    #[serde(default)]
    must: bool,
    #[serde(default)]
    aliases: String,
  }

  #[derive(Deserialize)]
  struct Fixture {
    apps: Vec<FixtureApp>,
    cases: Vec<Case>,
  }

  fn entries(fixture: &Fixture) -> Vec<AppEntry> {
    fixture
      .apps
      .iter()
      .map(|a| AppEntry {
        name: a.name.clone(),
        names: a.names.clone(),
        bundle_id: a.bundle_id.clone(),
        path: format!("/Applications/{}.app", a.name),
        running: a.running,
        pid: a.running.then_some(100),
      })
      .collect()
  }

  fn outcome_name(outcome: &MatchOutcome) -> Option<String> {
    match outcome {
      MatchOutcome::Matched(a) => Some(a.name.clone()),
      _ => None,
    }
  }

  #[test]
  fn fixture_cases_resolve() {
    let fixture: Fixture = serde_json::from_str(include_str!("../../tests/fixtures/app-match.json")).unwrap();
    let apps = entries(&fixture);
    assert!(fixture.cases.len() >= 60);
    let mut failed = Vec::new();
    let mut must_failed = Vec::new();
    for case in &fixture.cases {
      let got = outcome_name(&resolve(&case.query, &case.aliases, &apps));
      if got != case.expect {
        let line = format!("{:?}: expected {:?}, got {:?}", case.query, case.expect, got);
        if case.must {
          must_failed.push(line.clone());
        }
        failed.push(line);
      }
    }
    assert!(must_failed.is_empty(), "must-pass cases failed: {must_failed:#?}");
    let pass_rate = 1.0 - failed.len() as f32 / fixture.cases.len() as f32;
    assert!(pass_rate >= 0.95, "pass rate {pass_rate}: {failed:#?}");
  }

  fn app(name: &str, bundle_id: &str, running: bool) -> AppEntry {
    AppEntry {
      name: name.into(),
      names: vec![],
      bundle_id: bundle_id.into(),
      path: String::new(),
      running,
      pid: None,
    }
  }

  #[test]
  fn shared_prefix_is_ambiguous() {
    let apps = [
      app("Google Chrome", "com.google.Chrome", false),
      app("Google Drive", "com.google.drive", false),
    ];
    match resolve("google", "", &apps) {
      MatchOutcome::Ambiguous(top) => assert_eq!(top.len(), 2),
      other => panic!("{other:?}"),
    }
  }

  #[test]
  fn user_alias_wins_and_malformed_lines_are_ignored() {
    let apps = [
      app("Telegram", "ru.keepcoder.Telegram", false),
      app("Notes", "com.apple.Notes", false),
    ];
    let aliases = "garbage line\n= nothing\nNotes = блокнот, нотс\nTelegram =\n";
    assert_eq!(outcome_name(&resolve("блокнот", aliases, &apps)).as_deref(), Some("Notes"));
    assert_eq!(outcome_name(&resolve("блокнот", "", &apps)), None);
  }

  #[test]
  fn running_bonus_breaks_close_ties() {
    let apps = [app("Zoom Notes", "a.b.zoomnotes", true), app("Zoom Rooms", "a.b.zoomrooms", false)];
    assert!(matches!(resolve("zoom", "", &apps), MatchOutcome::Matched(a) if a.name == "Zoom Notes"));
  }

  #[test]
  fn empty_query_is_no_match() {
    assert_eq!(
      resolve("  ... ", "", &[app("Safari", "com.apple.Safari", true)]),
      MatchOutcome::NoMatch
    );
  }
}
