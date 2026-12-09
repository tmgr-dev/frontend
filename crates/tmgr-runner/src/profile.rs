use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const MAX_PROFILE_BYTES: u64 = 64 * 1024;
const MAX_PROFILE_FILES: usize = 100;
const REGEX_LIMIT: usize = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Builtin,
    User(PathBuf),
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct StatusRules {
    #[serde(default)]
    pub blocked: Vec<String>,
    #[serde(default)]
    pub idle: Vec<String>,
    #[serde(default)]
    pub draft: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Fresh {
    pub json_key: String,
    pub max_age_days: u32,
}

fn write_back_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Flag {
        Bool(bool),
        Text(String),
    }
    match Flag::deserialize(d)? {
        Flag::Bool(b) => Ok(b),
        Flag::Text(t) if t == "confirm" => Ok(true),
        Flag::Text(_) => Err(serde::de::Error::custom(
            "write_back must be true, false or \"confirm\"",
        )),
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Seed {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub json_keys: Option<Vec<String>>,
    #[serde(default)]
    pub fresh: Option<Fresh>,
    #[serde(default, deserialize_with = "write_back_flag")]
    pub write_back: bool,
    #[serde(default)]
    pub same: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct SandboxDecl {
    #[serde(default)]
    pub read: Vec<String>,
    #[serde(default)]
    pub seed: Vec<Seed>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct SecretFile {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub token_prefix: Option<String>,
    #[serde(default)]
    pub template: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct SecretsDecl {
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub files: Vec<SecretFile>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResumeAt {
    #[default]
    End,
    AfterCommand,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct ResumeDecl {
    pub args: Vec<String>,
    #[serde(default)]
    pub at: ResumeAt,
    #[serde(default)]
    pub by_id: Option<Vec<String>>,
    #[serde(default)]
    pub fork_by_id: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PromptMode {
    Arg,
    Stdin,
    File,
    #[default]
    None,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MidTurnSubmit {
    #[default]
    Enter,
    Tab,
    #[serde(rename = "alt-m")]
    AltM,
}

impl MidTurnSubmit {
    pub fn bytes(self) -> &'static [u8] {
        match self {
            MidTurnSubmit::Enter => b"\r",
            MidTurnSubmit::Tab => b"\t",
            MidTurnSubmit::AltM => b"\x1bm",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ClearKey {
    CtrlA,
    CtrlE,
    CtrlK,
    CtrlU,
    CtrlW,
    Esc,
}

impl ClearKey {
    pub fn bytes(self) -> &'static [u8] {
        match self {
            ClearKey::CtrlA => b"\x01",
            ClearKey::CtrlE => b"\x05",
            ClearKey::CtrlK => b"\x0b",
            ClearKey::CtrlU => b"\x15",
            ClearKey::CtrlW => b"\x17",
            ClearKey::Esc => b"\x1b",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum InterruptKey {
    Esc,
    CtrlC,
}

impl InterruptKey {
    pub fn bytes(self) -> &'static [u8] {
        match self {
            InterruptKey::Esc => b"\x1b",
            InterruptKey::CtrlC => b"\x03",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct PromptDecl {
    #[serde(default)]
    pub mode: PromptMode,
    #[serde(default)]
    pub mid_turn_submit: MidTurnSubmit,
    #[serde(default = "mid_turn_default")]
    pub mid_turn: bool,
    #[serde(default)]
    pub clear_draft: Vec<ClearKey>,
    #[serde(default)]
    pub interrupt: Option<InterruptKey>,
    #[serde(default)]
    pub args: Vec<String>,
}

fn mid_turn_default() -> bool {
    true
}

impl Default for PromptDecl {
    fn default() -> Self {
        PromptDecl {
            mode: PromptMode::default(),
            mid_turn_submit: MidTurnSubmit::default(),
            mid_turn: true,
            clear_draft: Vec::new(),
            interrupt: None,
            args: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    #[default]
    T0,
    T1,
    T2,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HooksKind {
    #[default]
    None,
    SettingsFile,
    ConfigOverride,
    ProjectFile,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct HooksDecl {
    #[serde(default)]
    pub kind: HooksKind,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct TrustDecl {
    pub file: String,
    pub path: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct NetworkDecl {
    #[serde(default)]
    pub allow: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct HeadlessDecl {
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub model_arg: Vec<String>,
    #[serde(default)]
    pub env_pass: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub sandbox: SandboxDecl,
    #[serde(default)]
    pub secrets: SecretsDecl,
    #[serde(default)]
    pub status: StatusRules,
    #[serde(default)]
    pub resume: Option<ResumeDecl>,
    #[serde(default)]
    pub prompt: PromptDecl,
    #[serde(default)]
    pub instruction_files: Vec<String>,
    #[serde(default)]
    pub tier: Tier,
    #[serde(default)]
    pub hooks: HooksDecl,
    #[serde(default)]
    pub permission_modes: Option<BTreeMap<String, Vec<String>>>,
    #[serde(default)]
    pub trust: Option<TrustDecl>,
    #[serde(default)]
    pub network: NetworkDecl,
    #[serde(default)]
    pub headless: Option<HeadlessDecl>,
    #[serde(skip)]
    pub source: Source,
}

pub fn valid_profile_id(id: &str) -> bool {
    let b = id.as_bytes();
    (1..=32).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

pub fn valid_model(model: &str) -> bool {
    (1..=64).contains(&model.len())
        && !model.starts_with('-')
        && model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b':' | b'/' | b'-'))
}

impl Profile {
    pub fn argv(&self, model: Option<&str>) -> Result<Vec<String>, String> {
        self.argv_with(model, &[])
    }

    pub fn argv_with(&self, model: Option<&str>, extra: &[String]) -> Result<Vec<String>, String> {
        let mut argv: Vec<String> = self.command.iter().chain(&self.args).cloned().collect();
        if let Some(model) = model {
            if !valid_model(model) {
                return Err(format!("invalid model value {model:?}"));
            }
            argv.extend(self.model_arg.iter().map(|a| a.replace("{model}", model)));
        }
        argv.extend(extra.iter().cloned());
        Ok(argv)
    }

    pub fn approved_argv(
        &self,
        model: Option<&str>,
        extra: &[String],
    ) -> Result<Vec<String>, String> {
        let mut argv = self.argv_with(model, extra)?;
        argv.extend(self.prompt_args("{prompt}"));
        Ok(argv)
    }

    pub fn prompt_args(&self, prompt: &str) -> Vec<String> {
        match self.prompt.mode {
            PromptMode::Arg => self
                .prompt
                .args
                .iter()
                .map(|a| {
                    if a == "{prompt}" {
                        prompt.to_string()
                    } else {
                        a.clone()
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn has_permission_modes(&self) -> bool {
        self.permission_modes.is_some()
    }

    pub fn permission_args(&self, mode: &str) -> Result<&[String], String> {
        self.permission_modes
            .as_ref()
            .and_then(|t| t.get(mode))
            .map(Vec::as_slice)
            .ok_or_else(|| format!("profile {} cannot run in mode {mode}", self.id))
    }

    pub fn bypass_args(&self) -> Option<&[String]> {
        self.permission_modes
            .as_ref()
            .and_then(|t| t.get("bypass"))
            .map(Vec::as_slice)
    }

    pub fn headless_argv(&self, prompt: &str) -> Result<Vec<String>, String> {
        let h = self
            .headless
            .as_ref()
            .ok_or_else(|| format!("profile {} has no headless entry", self.id))?;
        Ok(self
            .command
            .iter()
            .cloned()
            .chain(h.args.iter().map(|a| {
                if a == "{prompt}" {
                    prompt.to_string()
                } else {
                    a.clone()
                }
            }))
            .collect())
    }

    pub fn egress_allow(&self) -> Result<Vec<crate::egress::HostPattern>, String> {
        crate::egress::allowlist(&self.network.allow)
    }

    pub fn resume_argv(&self, model: Option<&str>) -> Result<Option<Vec<String>>, String> {
        self.resume_argv_with(model, &[])
    }

    pub fn resume_argv_with(
        &self,
        model: Option<&str>,
        extra: &[String],
    ) -> Result<Option<Vec<String>>, String> {
        let Some(r) = &self.resume else {
            return Ok(None);
        };
        self.place_resume(model, extra, r.args.clone(), r.at)
            .map(Some)
    }

    pub fn resume_argv_by_id(
        &self,
        model: Option<&str>,
        extra: &[String],
        id: &str,
    ) -> Result<Option<Vec<String>>, String> {
        let by_id = self.resume.as_ref().and_then(|r| r.by_id.as_deref());
        self.argv_from_id_template(model, extra, by_id, id)
    }

    pub fn fork_argv_by_id(
        &self,
        model: Option<&str>,
        extra: &[String],
        id: &str,
    ) -> Result<Option<Vec<String>>, String> {
        let fork = self.resume.as_ref().and_then(|r| r.fork_by_id.as_deref());
        self.argv_from_id_template(model, extra, fork, id)
    }

    fn argv_from_id_template(
        &self,
        model: Option<&str>,
        extra: &[String],
        template: Option<&[String]>,
        id: &str,
    ) -> Result<Option<Vec<String>>, String> {
        let (Some(r), Some(template)) = (&self.resume, template) else {
            return Ok(None);
        };
        if !crate::resume::valid_resume_id_for(&self.id, id) {
            return Err("invalid resume id".into());
        }
        let args = template
            .iter()
            .map(|a| {
                if a == RESUME_ID {
                    id.to_string()
                } else {
                    a.clone()
                }
            })
            .collect();
        self.place_resume(model, extra, args, r.at).map(Some)
    }

    fn place_resume(
        &self,
        model: Option<&str>,
        extra: &[String],
        args: Vec<String>,
        at: ResumeAt,
    ) -> Result<Vec<String>, String> {
        let mut argv = self.argv_with(model, extra)?;
        match at {
            ResumeAt::End => argv.extend(args),
            ResumeAt::AfterCommand => {
                let at = self.command.len().min(argv.len());
                argv.splice(at..at, args);
            }
        }
        Ok(argv)
    }
}

const RESUME_ID: &str = "{resume_id}";

const MAX_INSTRUCTION_FILES: usize = 8;

fn check_trust(t: &TrustDecl) -> Result<(), String> {
    let rel = Path::new(&t.file);
    let plain = !t.file.is_empty()
        && !t.file.contains('\0')
        && rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return Err("trust.file must be a relative path inside the run home without ..".into());
    }
    if !(1..=8).contains(&t.path.len()) {
        return Err("trust.path must have 1 to 8 segments".into());
    }
    for seg in &t.path {
        if seg.is_empty() || seg.len() > 64 {
            return Err("trust.path segments must be 1 to 64 bytes".into());
        }
        if seg.contains('{') && seg != "{cwd}" {
            return Err("trust.path takes only {cwd}, as a whole segment".into());
        }
    }
    if t.path.iter().filter(|s| *s == "{cwd}").count() != 1 {
        return Err("trust.path must hold {cwd} exactly once".into());
    }
    if t.path.last().is_some_and(|l| l == "{cwd}") {
        return Err("trust.path must end in a fixed key".into());
    }
    Ok(())
}

fn check_launch(p: &Profile) -> Result<(), String> {
    if let Some(r) = &p.resume {
        if r.args.is_empty() {
            return Err("resume.args must not be empty".into());
        }
        if r.args.iter().any(|a| a.contains('{')) {
            return Err("resume.args take no placeholders".into());
        }
        for (field, template) in [("by_id", &r.by_id), ("fork_by_id", &r.fork_by_id)] {
            let Some(b) = template else { continue };
            let holes = b.iter().filter(|a| *a == RESUME_ID).count();
            let stray = b.iter().any(|a| a != RESUME_ID && a.contains('{'));
            if holes != 1 || stray {
                return Err(format!(
                    "resume.{field} must hold \"{{resume_id}}\" exactly once as a whole argument"
                ));
            }
        }
    }
    let holes = p.prompt.args.iter().filter(|a| *a == "{prompt}").count();
    let stray = p
        .prompt
        .args
        .iter()
        .any(|a| a != "{prompt}" && a.contains('{'));
    match p.prompt.mode {
        PromptMode::Arg if holes != 1 || stray => {
            return Err(
                "prompt.args must hold \"{prompt}\" exactly once as a whole argument".into(),
            )
        }
        PromptMode::Arg => {}
        _ if !p.prompt.args.is_empty() => {
            return Err("prompt.args is only used with mode = \"arg\"".into())
        }
        _ => {}
    }
    for (mode, args) in p.permission_modes.iter().flatten() {
        if mode != "bypass" && !tmgr_ipc::api::valid_permission_mode(mode) {
            return Err(format!(
                "permission_modes.{mode} is not a mode; use ask, accept-edits, plan or bypass"
            ));
        }
        if (args.is_empty() && mode != "ask") || args.iter().any(|a| a.contains('{')) {
            return Err(format!(
                "permission_modes.{mode} must be non-empty and take no placeholders"
            ));
        }
    }
    if let Some(h) = &p.headless {
        let holes = h.args.iter().filter(|a| *a == "{prompt}").count();
        let stray = h.args.iter().any(|a| a != "{prompt}" && a.contains('{'));
        if holes != 1 || stray {
            return Err(
                "headless.args must hold \"{prompt}\" exactly once as a whole argument".into(),
            );
        }
    }
    if let Some(t) = &p.trust {
        check_trust(t)?;
    }
    p.egress_allow()
        .map_err(|e| format!("network.allow: {e}"))?;
    if p.instruction_files.len() > MAX_INSTRUCTION_FILES {
        return Err(format!("at most {MAX_INSTRUCTION_FILES} instruction_files"));
    }
    for f in &p.instruction_files {
        let ok = (1..=64).contains(&f.len())
            && !f.starts_with('.')
            && f.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'));
        if !ok {
            return Err(format!("instruction file {f:?} must be a plain file name"));
        }
    }
    Ok(())
}

pub fn user_dir() -> Option<PathBuf> {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = var("TMGR_AGENTS_DIR") {
        return Some(dir);
    }
    if let Some(xdg) = var("XDG_CONFIG_HOME") {
        return Some(xdg.join("tmgr").join("agents"));
    }
    var("HOME").map(|h| h.join(".config").join("tmgr").join("agents"))
}

const BUILTINS: [&str; 6] = [
    include_str!("../profiles/claude-code.toml"),
    include_str!("../profiles/codex.toml"),
    include_str!("../profiles/opencode.toml"),
    include_str!("../profiles/agy.toml"),
    include_str!("../profiles/cursor-agent.toml"),
    include_str!("../profiles/aider.toml"),
];

const REMOVED: [(&str, &str); 1] = [("gemini", "agy")];

pub fn removed(id: &str) -> Option<String> {
    REMOVED
        .iter()
        .find(|(old, _)| *old == id)
        .map(|(old, new)| format!("agent profile {old} was removed; use {new}"))
}

pub struct ProfileSet {
    profiles: BTreeMap<String, Profile>,
}

impl ProfileSet {
    pub fn load(user_dir: Option<&Path>) -> (ProfileSet, Vec<String>) {
        let mut warnings = Vec::new();
        let mut profiles = BTreeMap::new();
        let home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from);
        for text in BUILTINS {
            match toml::from_str::<Profile>(text)
                .map_err(|e| e.to_string())
                .and_then(|p| check_declarations(&p, home.as_deref()).map(|()| p))
            {
                Ok(p) => {
                    profiles.insert(p.id.clone(), p);
                }
                Err(e) => warnings.push(format!("built-in profile is invalid: {e}")),
            }
        }
        if let Some(dir) = user_dir {
            load_user(dir, home.as_deref(), &mut profiles, &mut warnings);
        }
        (ProfileSet { profiles }, warnings)
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.profiles.get(id)
    }

    pub fn lookup(&self, id: &str) -> Result<&Profile, String> {
        self.get(id).ok_or_else(|| match removed(id) {
            Some(m) => m,
            None => format!("unknown agent profile {id:?}"),
        })
    }

    pub fn list(&self) -> Vec<&Profile> {
        self.profiles.values().collect()
    }
}

fn load_user(
    dir: &Path,
    home: Option<&Path>,
    profiles: &mut BTreeMap<String, Profile>,
    warnings: &mut Vec<String>,
) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            warnings.push(format!("cannot read {}: {e}", dir.display()));
            return;
        }
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    paths.sort();
    if paths.len() > MAX_PROFILE_FILES {
        warnings.push(format!(
            "{}: more than {MAX_PROFILE_FILES} profile files, extra ignored",
            dir.display()
        ));
        paths.truncate(MAX_PROFILE_FILES);
    }
    for path in paths {
        match read_user_profile(&path, home) {
            Ok(p) => {
                profiles.insert(p.id.clone(), p);
            }
            Err(e) => warnings.push(format!("{}: {e}", path.display())),
        }
    }
}

fn secrets_file_of(text: &str) -> Result<Option<String>, String> {
    let v: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    Ok(v.get("secrets")
        .and_then(|s| s.get("file"))
        .and_then(|f| f.as_str())
        .map(str::to_string))
}

pub fn secrets_declarations(dir: Option<&Path>) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for text in BUILTINS {
        out.extend(secrets_file_of(text)?);
    }
    let Some(dir) = dir else { return Ok(out) };
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot list {}: {e}", dir.display()))?
            .path();
        if path.extension().is_some_and(|x| x == "toml") {
            paths.push(path);
        }
    }
    if paths.len() > MAX_PROFILE_FILES {
        return Err(format!(
            "{} has more than {MAX_PROFILE_FILES} profile files",
            dir.display()
        ));
    }
    paths.sort();
    for path in paths {
        let meta = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if !meta.file_type().is_file() {
            continue;
        }
        if meta.len() > MAX_PROFILE_BYTES {
            return Err(format!(
                "{} is larger than {MAX_PROFILE_BYTES} bytes, its secrets location cannot be established",
                path.display()
            ));
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        out.extend(secrets_file_of(&text).map_err(|e| format!("{}: {e}", path.display()))?);
    }
    Ok(out)
}

fn read_user_profile(path: &Path, home: Option<&Path>) -> Result<Profile, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.file_type().is_file() {
        return Err("not a regular file, skipped".into());
    }
    if meta.len() > MAX_PROFILE_BYTES {
        return Err(format!("larger than {MAX_PROFILE_BYTES} bytes, skipped"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut profile: Profile = toml::from_str(&text).map_err(|e| e.to_string())?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if !valid_profile_id(&profile.id) {
        return Err(format!("invalid profile id {:?}", profile.id));
    }
    if stem != profile.id {
        return Err(format!("file name must match id {:?}", profile.id));
    }
    if profile.command.is_empty() {
        return Err("command must not be empty".into());
    }
    check_declarations(&profile, home)?;
    profile.source = Source::User(path.to_path_buf());
    Ok(profile)
}

fn check_declarations(p: &Profile, home: Option<&Path>) -> Result<(), String> {
    check_launch(p)?;
    match home {
        Some(h) => crate::login::resolve(p, h, &[]).map(|_| ()),
        None => crate::login::check_env(p),
    }
}

pub struct Matcher {
    rules: Vec<(String, Regex)>,
    drafts: Vec<Regex>,
    mid_turn_submit: MidTurnSubmit,
    mid_turn: bool,
    clear_draft: Vec<ClearKey>,
    interrupt: Option<InterruptKey>,
}

impl Matcher {
    pub fn new(profile: &Profile) -> Result<Matcher, String> {
        let mut rules = Vec::new();
        for (kind, patterns) in [
            ("blocked", &profile.status.blocked),
            ("idle", &profile.status.idle),
            ("draft", &profile.status.draft),
        ] {
            for (i, pattern) in patterns.iter().enumerate() {
                let re = RegexBuilder::new(pattern)
                    .size_limit(REGEX_LIMIT)
                    .dfa_size_limit(REGEX_LIMIT)
                    .build()
                    .map_err(|e| format!("{kind}[{i}]: {e}"))?;
                rules.push((format!("{kind}[{i}]"), re));
            }
        }
        let (drafts, rules): (Vec<_>, Vec<_>) = rules
            .into_iter()
            .partition(|(id, _)| id.starts_with("draft"));
        let drafts = drafts
            .into_iter()
            .map(|(_, re): (String, Regex)| re)
            .collect();
        Ok(Matcher {
            rules,
            drafts,
            mid_turn_submit: profile.prompt.mid_turn_submit,
            mid_turn: profile.prompt.mid_turn,
            clear_draft: profile.prompt.clear_draft.clone(),
            interrupt: profile.prompt.interrupt,
        })
    }

    pub fn mid_turn_submit(&self) -> MidTurnSubmit {
        self.mid_turn_submit
    }

    pub fn mid_turn(&self) -> bool {
        self.mid_turn
    }

    pub fn clear_draft_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for key in &self.clear_draft {
            out.extend_from_slice(key.bytes());
        }
        out
    }

    pub fn interrupt_bytes(&self) -> Option<&'static [u8]> {
        self.interrupt.map(InterruptKey::bytes)
    }

    pub fn has_draft(&self) -> bool {
        !self.drafts.is_empty()
    }

    pub fn has_idle(&self) -> bool {
        self.rules.iter().any(|(id, _)| id.starts_with("idle"))
    }

    pub fn idle_in(&self, lines: &[String]) -> bool {
        self.rules
            .iter()
            .any(|(id, re)| id.starts_with("idle") && lines.iter().any(|l| re.is_match(l)))
    }

    pub fn draft_in(&self, lines: &[String]) -> bool {
        lines.iter().rev().find_map(|l| {
            if self
                .rules
                .iter()
                .any(|(id, re)| id.starts_with("idle") && re.is_match(l))
            {
                Some(false)
            } else if self.drafts.iter().any(|re| re.is_match(l)) {
                Some(true)
            } else {
                None
            }
        }) == Some(true)
    }

    pub fn check(&self, lines: &[String]) -> Option<(String, String)> {
        self.rules.iter().find_map(|(id, re)| {
            lines
                .iter()
                .rev()
                .find(|l| re.is_match(l))
                .map(|l| (id.clone(), l.clone()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn write(dir: &Path, name: &str, body: &str) {
        fs::write(dir.join(name), body).unwrap();
    }

    const USER_CLAUDE: &str = "id = \"claude-code\"\nname = \"Mine\"\ncommand = [\"my-claude\"]\n";

    fn blocked_rule(profile: &str, screen: &str) -> Option<String> {
        let (set, _) = ProfileSet::load(None);
        let m = Matcher::new(set.get(profile).unwrap()).unwrap();
        let rows: Vec<String> = screen.lines().map(String::from).collect();
        let end = rows.iter().rposition(|r| !r.trim().is_empty()).unwrap() + 1;
        let tail = rows[end.saturating_sub(10)..end].to_vec();
        m.check(&tail)
            .map(|(rule, _)| rule)
            .filter(|r| r.starts_with("blocked"))
    }

    #[test]
    fn claude_write_dialogs_are_blocked() {
        let create = include_str!("../profiles/screens/claude-write-approval.txt");
        let outside = include_str!("../profiles/screens/claude-write-outside-approval.txt");
        let overwrite = create.replace("create new.txt", "overwrite new.txt");
        assert!(overwrite.contains("overwrite new.txt"));
        for screen in [create, outside, overwrite.as_str()] {
            assert!(blocked_rule("claude-code", screen).is_some());
        }
    }

    #[test]
    fn claude_edit_dialog_stays_blocked() {
        let screen =
            "Edit file\n x.rs\n Do you want to make this edit to x.rs?\n 1. Yes\n\n Esc to cancel";
        assert!(blocked_rule("claude-code", screen).is_some());
    }

    #[test]
    fn claude_idle_and_working_screens_are_not_blocked() {
        for screen in [
            include_str!("../profiles/screens/claude-idle.txt"),
            include_str!("../profiles/screens/claude-idle-manual.txt"),
        ] {
            assert_eq!(blocked_rule("claude-code", screen), None);
        }
    }

    #[test]
    fn builtins_load() {
        let (set, warnings) = ProfileSet::load(None);
        assert!(warnings.is_empty(), "{warnings:?}");
        let ids: Vec<_> = set.list().iter().map(|p| p.id.as_str()).collect();
        let mut expected: Vec<String> = BUILTINS
            .iter()
            .map(|t| toml::from_str::<Profile>(t).unwrap().id)
            .collect();
        expected.sort();
        assert_eq!(ids, expected);
        assert_eq!(ids.len(), BUILTINS.len());
        assert_eq!(set.get("codex").unwrap().command, vec!["codex"]);
        assert_eq!(set.get("codex").unwrap().source, Source::Builtin);
        for p in set.list() {
            assert!(Matcher::new(p).is_ok());
        }
    }

    #[test]
    fn user_profile_overrides_builtin() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "claude-code.toml", USER_CLAUDE);
        write(
            dir.path(),
            "extra.toml",
            "id = \"extra\"\nname = \"X\"\ncommand = [\"x\"]\n",
        );
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert!(warnings.is_empty(), "{warnings:?}");
        let p = set.get("claude-code").unwrap();
        assert_eq!(p.command, vec!["my-claude"]);
        assert!(matches!(p.source, Source::User(_)));
        assert_eq!(set.list().len(), BUILTINS.len() + 1);
        assert!(set.get("extra").is_some());
    }

    #[test]
    fn bad_ids_and_stem_mismatch_warn() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "other.toml", USER_CLAUDE);
        write(
            dir.path(),
            "Bad_Id.toml",
            "id = \"Bad_Id\"\nname = \"B\"\ncommand = [\"b\"]\n",
        );
        write(dir.path(), "broken.toml", "id = ");
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert_eq!(set.get("claude-code").unwrap().command, vec!["claude"]);
    }

    #[test]
    fn oversize_file_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let pad = " ".repeat(70 * 1024);
        write(
            dir.path(),
            "big.toml",
            &format!("id = \"big\"\nname = \"B\"\ncommand = [\"b\"]\n#{pad}\n"),
        );
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert!(set.get("big").is_none());
        assert_eq!(warnings.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        write(
            target.path(),
            "real.toml",
            "id = \"link\"\nname = \"L\"\ncommand = [\"l\"]\n",
        );
        std::os::unix::fs::symlink(
            target.path().join("real.toml"),
            dir.path().join("link.toml"),
        )
        .unwrap();
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert!(set.get("link").is_none());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn file_count_capped() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..105 {
            let id = format!("p{i:03}");
            write(
                dir.path(),
                &format!("{id}.toml"),
                &format!("id = \"{id}\"\nname = \"n\"\ncommand = [\"c\"]\n"),
            );
        }
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert_eq!(set.list().len(), BUILTINS.len() + 100);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn missing_user_dir_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let (set, warnings) = ProfileSet::load(Some(&dir.path().join("nope")));
        assert!(warnings.is_empty());
        assert_eq!(set.list().len(), BUILTINS.len());
    }

    #[test]
    fn full_design_profile_parses() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "full.toml",
            r#"
id = "full"
name = "Full"
command = ["full"]
args = ["--x"]
model_arg = ["-m", "{model}"]
env_pass = ["FOO"]
instruction_files = ["AGENTS.md"]
[prompt]
mode = "arg"
args = ["--prompt", "{prompt}"]
[resume]
args = ["--resume"]
[permission_modes]
ask = ["--ask"]
[hooks]
kind = "none"
[usage]
source = "none"
[status]
blocked = ['(?i)y/n']
idle = ['^> $']
"#,
        );
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(set.get("full").unwrap().status.idle, vec!["^> $"]);
    }

    fn parse(extra: &str) -> Result<Profile, String> {
        let text = format!("id = \"x\"\nname = \"X\"\ncommand = [\"x\", \"sub\"]\nargs = [\"--a\"]\nmodel_arg = [\"-m\", \"{{model}}\"]\n{extra}");
        let p: Profile = toml::from_str(&text).map_err(|e| e.to_string())?;
        check_launch(&p).map(|()| p)
    }

    #[test]
    fn builtin_profiles_declare_their_mid_turn_submit_key() {
        let (set, _) = ProfileSet::load(None);
        assert_eq!(
            set.get("codex").unwrap().prompt.mid_turn_submit,
            MidTurnSubmit::Enter
        );
        assert_eq!(
            set.get("claude-code").unwrap().prompt.mid_turn_submit,
            MidTurnSubmit::Enter
        );
        assert_eq!(
            set.get("agy").unwrap().prompt.mid_turn_submit,
            MidTurnSubmit::AltM
        );
        assert_eq!(
            parse("[prompt]\nmid_turn_submit = \"alt-m\"\n")
                .unwrap()
                .prompt
                .mid_turn_submit,
            MidTurnSubmit::AltM
        );
        assert_eq!(
            parse("[prompt]\nmid_turn_submit = \"tab\"\n")
                .unwrap()
                .prompt
                .mid_turn_submit,
            MidTurnSubmit::Tab
        );
        assert_eq!(
            parse("").unwrap().prompt.mid_turn_submit,
            MidTurnSubmit::Enter
        );
        assert_eq!(MidTurnSubmit::Enter.bytes(), b"\r");
        assert_eq!(MidTurnSubmit::Tab.bytes(), b"\t");
        assert_eq!(MidTurnSubmit::AltM.bytes(), b"\x1bm");
        let agy_matcher = Matcher::new(set.get("agy").unwrap()).unwrap();
        assert_eq!(agy_matcher.mid_turn_submit(), MidTurnSubmit::AltM);
        assert!(agy_matcher.has_idle());
        assert!(agy_matcher.has_draft());
    }

    #[test]
    fn mid_turn_defaults_to_true_and_aider_opts_out() {
        assert!(parse("").unwrap().prompt.mid_turn);
        assert!(
            !parse("[prompt]\nmid_turn = false\n")
                .unwrap()
                .prompt
                .mid_turn
        );
        let (set, _) = ProfileSet::load(None);
        assert!(!set.get("aider").unwrap().prompt.mid_turn);
        assert!(set.get("claude-code").unwrap().prompt.mid_turn);
        assert!(set.get("codex").unwrap().prompt.mid_turn);
    }

    #[test]
    fn launch_fields_default_to_t0_without_resume() {
        let p = parse("").unwrap();
        assert_eq!(p.tier, Tier::T0);
        assert_eq!(p.prompt.mode, PromptMode::None);
        assert_eq!(p.hooks.kind, HooksKind::None);
        assert_eq!(p.resume_argv(None).unwrap(), None);
    }

    #[test]
    fn resume_argv_places_args() {
        let p = parse("[resume]\nargs = [\"--continue\"]\n").unwrap();
        assert_eq!(
            p.resume_argv(Some("m1")).unwrap().unwrap(),
            vec!["x", "sub", "--a", "-m", "m1", "--continue"]
        );
        let p =
            parse("[resume]\nargs = [\"resume\", \"--last\"]\nat = \"after_command\"\n").unwrap();
        assert_eq!(
            p.resume_argv(None).unwrap().unwrap(),
            vec!["x", "sub", "resume", "--last", "--a"]
        );
        assert!(p.resume_argv(Some("a b")).is_err());
    }

    const U: &str = "2f0e1c3a-5b7d-4e8f-9a1b-3c4d5e6f7a8b";

    #[test]
    fn resume_by_id_is_its_own_argv_element_and_keeps_the_position() {
        let p =
            parse("[resume]\nargs = [\"--continue\"]\nby_id = [\"--resume\", \"{resume_id}\"]\n")
                .unwrap();
        assert_eq!(
            p.resume_argv_by_id(Some("m1"), &[], U).unwrap().unwrap(),
            vec!["x", "sub", "--a", "-m", "m1", "--resume", U]
        );
        let p = parse(
            "[resume]\nargs = [\"resume\", \"--last\"]\nat = \"after_command\"\nby_id = [\"resume\", \"{resume_id}\"]\n",
        )
        .unwrap();
        assert_eq!(
            p.resume_argv_by_id(None, &[], U).unwrap().unwrap(),
            vec!["x", "sub", "resume", U, "--a"]
        );
        for bad in [
            "",
            "abc",
            "$(id)",
            "--resume",
            &U.to_uppercase(),
            &format!("{U} x"),
        ] {
            assert!(p.resume_argv_by_id(None, &[], bad).is_err(), "{bad:?}");
        }
        let plain = parse("[resume]\nargs = [\"--continue\"]\n").unwrap();
        assert_eq!(plain.resume_argv_by_id(None, &[], U).unwrap(), None);
        assert_eq!(
            parse("").unwrap().resume_argv_by_id(None, &[], U).unwrap(),
            None
        );
    }

    #[test]
    fn resume_by_id_needs_exactly_one_whole_placeholder() {
        for bad in [
            "[resume]\nargs = [\"-c\"]\nby_id = []\n",
            "[resume]\nargs = [\"-c\"]\nby_id = [\"--resume\"]\n",
            "[resume]\nargs = [\"-c\"]\nby_id = [\"{resume_id}\", \"{resume_id}\"]\n",
            "[resume]\nargs = [\"-c\"]\nby_id = [\"--resume={resume_id}\"]\n",
            "[resume]\nargs = [\"-c\"]\nby_id = [\"{resume_id}\", \"{session}\"]\n",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn builtin_agents_resume_by_id() {
        let (set, _) = ProfileSet::load(None);
        let claude = set.get("claude-code").unwrap();
        let argv = claude.resume_argv_by_id(None, &[], U).unwrap().unwrap();
        assert_eq!(
            argv[argv.len() - 2..],
            ["--resume".to_string(), U.to_string()]
        );
        let codex = set.get("codex").unwrap();
        let argv = codex.resume_argv_by_id(None, &[], U).unwrap().unwrap();
        assert_eq!(
            argv[..3],
            ["codex".to_string(), "resume".to_string(), U.to_string()]
        );
    }

    #[test]
    fn builtin_agents_resume_and_fork_by_id_full_vectors() {
        let (set, _) = ProfileSet::load(None);
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let claude = set.get("claude-code").unwrap();
        let codex = set.get("codex").unwrap();
        let ask = |p: &Profile| p.permission_args("ask").unwrap().to_vec();
        let bypass = |p: &Profile| p.bypass_args().unwrap().to_vec();

        let argv = |p: &Profile, fork: bool, extra: &[String]| {
            let made = if fork {
                p.fork_argv_by_id(None, extra, U)
            } else {
                p.resume_argv_by_id(None, extra, U)
            };
            made.unwrap().unwrap()
        };

        assert_eq!(
            argv(claude, false, &bypass(claude)),
            v(&[
                "claude",
                "--permission-mode",
                "bypassPermissions",
                "--resume",
                U
            ])
        );
        assert_eq!(
            argv(claude, true, &bypass(claude)),
            v(&[
                "claude",
                "--permission-mode",
                "bypassPermissions",
                "--resume",
                U,
                "--fork-session"
            ])
        );
        assert_eq!(
            argv(claude, false, &ask(claude)),
            v(&["claude", "--permission-mode", "manual", "--resume", U])
        );
        assert_eq!(
            argv(claude, true, &ask(claude)),
            v(&[
                "claude",
                "--permission-mode",
                "manual",
                "--resume",
                U,
                "--fork-session"
            ])
        );
        assert_eq!(
            argv(codex, false, &bypass(codex)),
            v(&[
                "codex",
                "resume",
                U,
                "--no-daemon",
                "--dangerously-bypass-approvals-and-sandbox"
            ])
        );
        assert_eq!(
            argv(codex, true, &bypass(codex)),
            v(&[
                "codex",
                "fork",
                U,
                "--no-daemon",
                "--dangerously-bypass-approvals-and-sandbox"
            ])
        );
        assert_eq!(
            argv(codex, false, &ask(codex)),
            v(&[
                "codex",
                "resume",
                U,
                "--no-daemon",
                "--ask-for-approval",
                "on-request"
            ])
        );
        assert_eq!(
            argv(codex, true, &ask(codex)),
            v(&[
                "codex",
                "fork",
                U,
                "--no-daemon",
                "--ask-for-approval",
                "on-request"
            ])
        );
        for p in [claude, codex] {
            for bad in [
                "--foo",
                "$(x)",
                "not-a-uuid",
                "",
                "2F0E1C3A-5B7D-4E8F-9A1B-3C4D5E6F7A8B",
            ] {
                assert!(p.resume_argv_by_id(None, &[], bad).is_err(), "{bad:?}");
                assert!(p.fork_argv_by_id(None, &[], bad).is_err(), "{bad:?}");
            }
        }
    }

    #[test]
    fn agy_and_opencode_resume_by_their_own_ids() {
        let (set, _) = ProfileSet::load(None);
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let agy = set.get("agy").unwrap();
        let oc = set.get("opencode").unwrap();
        let agy_id = "Ab12Cd34ef9z";
        let oc_id = "ses_dae3f7157ffewm4GNNzoVuBplk";
        assert_eq!(
            agy.resume_argv_by_id(None, &[], agy_id).unwrap().unwrap(),
            v(&["agy", "--conversation", agy_id])
        );
        let plan = agy.permission_args("plan").unwrap().to_vec();
        assert_eq!(
            agy.resume_argv_by_id(None, &plan, agy_id).unwrap().unwrap(),
            v(&["agy", "--mode", "plan", "--conversation", agy_id])
        );
        assert_eq!(
            oc.resume_argv_by_id(None, &[], oc_id).unwrap().unwrap(),
            v(&["opencode", "--session", oc_id])
        );
        let ask = oc.permission_args("ask").unwrap().to_vec();
        assert_eq!(
            oc.resume_argv_by_id(None, &ask, oc_id).unwrap().unwrap(),
            v(&["opencode", "--agent", "build", "--session", oc_id])
        );
        for bad in [
            "",
            "--conversation",
            "-abcdefgh",
            "abc",
            "a b c d e f g h",
            U,
        ] {
            assert!(oc.resume_argv_by_id(None, &[], bad).is_err(), "{bad:?}");
        }
        for bad in [
            "",
            "--conversation",
            "-abcdefgh",
            "abc",
            "ses_x y",
            "x;y;z;w;q",
        ] {
            assert!(agy.resume_argv_by_id(None, &[], bad).is_err(), "{bad:?}");
        }
        assert!(oc.resume_argv_by_id(None, &[], agy_id).is_err());
        assert!(agy.fork_argv_by_id(None, &[], agy_id).unwrap().is_none());
        assert!(oc.fork_argv_by_id(None, &[], oc_id).unwrap().is_none());
    }

    #[test]
    fn launch_fields_are_validated() {
        for bad in [
            "[resume]\nargs = []\n",
            "[resume]\nargs = [\"--resume\", \"{session_id}\"]\n",
            "[resume]\nargs = [\"x\"]\nat = \"middle\"\n",
            "[prompt]\nmode = \"arg\"\n",
            "[prompt]\nmode = \"arg\"\nargs = [\"{prompt}\", \"{prompt}\"]\n",
            "[prompt]\nmode = \"arg\"\nargs = [\"--p={prompt}\"]\n",
            "[prompt]\nmode = \"stdin\"\nargs = [\"{prompt}\"]\n",
            "[prompt]\nmode = \"shell\"\n",
            "instruction_files = [\"../AGENTS.md\"]\n",
            "instruction_files = [\"a/b.md\"]\n",
            "instruction_files = [\".env\"]\n",
            "tier = \"t9\"\n",
            "[hooks]\nkind = \"script\"\n",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let ok = parse(
            "tier = \"t2\"\ninstruction_files = [\"AGENTS.md\", \"GEMINI.md\"]\n[prompt]\nmode = \"arg\"\nargs = [\"-i\", \"{prompt}\"]\n[hooks]\nkind = \"project-file\"\n",
        )
        .unwrap();
        assert_eq!(ok.tier, Tier::T2);
        assert_eq!(ok.hooks.kind, HooksKind::ProjectFile);
    }

    #[test]
    fn id_validation() {
        for ok in ["a", "claude-code", "0x", &"a".repeat(32)] {
            assert!(valid_profile_id(ok), "{ok}");
        }
        for bad in ["", "-a", "A", "a_b", "a.b", "a b", &"a".repeat(33), "é"] {
            assert!(!valid_profile_id(bad), "{bad}");
        }
    }

    #[test]
    fn argv_substitutes_model() {
        let (set, _) = ProfileSet::load(None);
        let p = set.get("claude-code").unwrap();
        assert_eq!(p.argv(None).unwrap(), vec!["claude"]);
        assert_eq!(
            p.argv(Some("opus-4.1:x/y_z")).unwrap(),
            vec!["claude", "--model", "opus-4.1:x/y_z"]
        );
        for bad in ["", "a b", "a;b", "$(x)", &"a".repeat(65), "-é"] {
            assert!(p.argv(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn builtin_permission_modes_come_from_the_agents_own_flags() {
        let (set, warnings) = ProfileSet::load(None);
        assert!(warnings.is_empty(), "{warnings:?}");
        let args = |id: &str, mode: &str| {
            set.get(id)
                .unwrap()
                .permission_args(mode)
                .map(<[_]>::to_vec)
        };
        assert_eq!(
            args("claude-code", "accept-edits").unwrap(),
            ["--permission-mode", "acceptEdits"]
        );
        assert_eq!(
            args("codex", "ask").unwrap(),
            ["--ask-for-approval", "on-request"]
        );
        assert!(args("agy", "ask").unwrap().is_empty());
        assert_eq!(
            args("agy", "accept-edits").unwrap(),
            ["--mode", "accept-edits"]
        );
        assert_eq!(args("agy", "plan").unwrap(), ["--mode", "plan"]);
        assert_eq!(args("opencode", "ask").unwrap(), ["--agent", "build"]);
        assert_eq!(
            args("opencode", "accept-edits").unwrap(),
            ["--agent", "tmgr-accept-edits"]
        );
        assert_eq!(args("opencode", "plan").unwrap(), ["--agent", "plan"]);
        assert_eq!(
            args("opencode", "bypass").unwrap(),
            ["--agent", "build", "--auto"]
        );
        let oc = set.get("opencode").unwrap();
        assert_eq!(
            oc.resume_argv_with(None, oc.bypass_args().unwrap())
                .unwrap()
                .unwrap(),
            ["opencode", "--agent", "build", "--auto", "--continue"]
        );
        assert!(args("codex", "plan").is_err());
        for id in ["cursor-agent", "aider"] {
            assert!(set.get(id).unwrap().permission_modes.is_none(), "{id}");
        }
        let p = set.get("claude-code").unwrap();
        let extra = p.permission_args("plan").unwrap();
        assert_eq!(
            p.argv_with(Some("m"), extra).unwrap(),
            ["claude", "--model", "m", "--permission-mode", "plan"]
        );
        assert_eq!(
            p.resume_argv_with(None, extra).unwrap().unwrap(),
            ["claude", "--permission-mode", "plan", "--continue"]
        );
    }

    #[test]
    fn builtin_bypass_args_and_egress_allowlists() {
        let (set, warnings) = ProfileSet::load(None);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            set.get("claude-code").unwrap().bypass_args().unwrap(),
            ["--permission-mode", "bypassPermissions"]
        );
        assert_eq!(
            set.get("codex").unwrap().bypass_args().unwrap(),
            ["--dangerously-bypass-approvals-and-sandbox"]
        );
        assert_eq!(
            set.get("agy").unwrap().bypass_args().unwrap(),
            ["--dangerously-skip-permissions"]
        );
        assert_eq!(
            set.get("opencode").unwrap().bypass_args().unwrap(),
            ["--agent", "build", "--auto"]
        );
        for id in ["cursor-agent", "aider"] {
            assert!(set.get(id).unwrap().bypass_args().is_none(), "{id}");
        }
        let hosts = |id: &str, host: &str| {
            set.get(id)
                .unwrap()
                .egress_allow()
                .unwrap()
                .iter()
                .any(|p| p.matches(host))
        };
        for h in [
            "api.anthropic.com",
            "statsig.anthropic.com",
            "github.com",
            "codeload.github.com",
        ] {
            assert!(hosts("claude-code", h), "{h}");
        }
        assert!(!hosts("claude-code", "api.openai.com"));
        for h in [
            "api.openai.com",
            "chatgpt.com",
            "auth.openai.com",
            "raw.githubusercontent.com",
        ] {
            assert!(hosts("codex", h), "{h}");
        }
        assert!(!hosts("codex", "api.anthropic.com"));
        assert!(!hosts("aider", "registry.npmjs.org"));
    }

    #[test]
    fn headless_declarations_are_checked_and_build_the_argv() {
        let dir = tempfile::tempdir().unwrap();
        for (i, tail) in [
            "[headless]\nargs = [\"-p\"]",
            "[headless]\nargs = [\"{prompt}\", \"{prompt}\"]",
            "[headless]\nargs = [\"x{prompt}\"]",
            "[headless]\nargs = [\"-p\", \"{prompt}\", \"{model}\"]",
            "[headless]\nargs = [\"-p\", \"{prompt}\", \"--fast\"]",
        ]
        .iter()
        .enumerate()
        {
            let text = format!("id = \"p{i}\"\nname = \"p\"\ncommand = [\"p\"]\n{tail}\n");
            std::fs::write(dir.path().join(format!("p{i}.toml")), text).unwrap();
        }
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        let ok = set.get("p4").unwrap();
        assert_eq!(ok.source, Source::User(dir.path().join("p4.toml")));
        assert_eq!(
            ok.headless_argv("hello").unwrap(),
            ["p", "-p", "hello", "--fast"]
        );
        assert!(set.get("claude-code").unwrap().headless.is_some());
        assert!(set.get("codex").unwrap().headless.is_none());
        assert!(set.get("codex").unwrap().headless_argv("x").is_err());
    }

    #[test]
    fn bypass_mode_and_network_declarations_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        for (i, tail) in [
            "[permission_modes]\nask = []\nbypass = []",
            "[permission_modes]\nask = []\nbypass = [\"--x={model}\"]",
            "[network]\nallow = [\"1.2.3.4\"]",
            "[network]\nallow = [\"localhost\"]",
            "[network]\nallow = [\"ok.example.com\", \"*.cdn.example.com\"]\n[permission_modes]\nask = []\nbypass = [\"--yes\"]",
        ]
        .iter()
        .enumerate()
        {
            let text = format!("id = \"p{i}\"\nname = \"p\"\ncommand = [\"p\"]\n{tail}\n");
            std::fs::write(dir.path().join(format!("p{i}.toml")), text).unwrap();
        }
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        let ok = set.get("p4").unwrap();
        assert_eq!(ok.bypass_args().unwrap(), ["--yes"]);
        assert!(ok
            .egress_allow()
            .unwrap()
            .iter()
            .any(|p| p.matches("a.cdn.example.com")));
        for i in 0..4 {
            assert!(set.get(&format!("p{i}")).is_none());
        }
    }

    #[test]
    fn declared_permission_modes_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        for (i, table) in [
            "plan = []",
            "accept-edits = []",
            "ask = [\"--m={model}\"]",
            "askk = [\"--a\"]",
        ]
        .iter()
        .enumerate()
        {
            let text = format!(
                "id = \"p{i}\"\nname = \"p\"\ncommand = [\"p\"]\n[permission_modes]\n{table}\n"
            );
            std::fs::write(dir.path().join(format!("p{i}.toml")), text).unwrap();
        }
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        assert!(warnings.iter().any(|w| w.contains("askk")), "{warnings:?}");
        assert!(set.get("p3").is_none());
        assert!(set.get("p0").is_none());
    }

    #[test]
    fn an_empty_ask_entry_means_the_agent_asks_by_default() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("p.toml"),
            "id = \"p\"\nname = \"p\"\ncommand = [\"p\"]\n[permission_modes]\nask = []\nplan = [\"--plan\"]\n",
        )
        .unwrap();
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert!(warnings.is_empty(), "{warnings:?}");
        let p = set.get("p").unwrap();
        assert!(p.permission_args("ask").unwrap().is_empty());
        assert_eq!(
            p.argv_with(None, p.permission_args("ask").unwrap())
                .unwrap(),
            ["p"]
        );
    }

    #[test]
    fn the_approved_command_line_holds_the_prompt_arguments() {
        let (set, _) = ProfileSet::load(None);
        let p = set.get("opencode").unwrap();
        assert_eq!(
            p.approved_argv(None, p.permission_args("ask").unwrap())
                .unwrap(),
            ["opencode", "--agent", "build", "--prompt", "{prompt}"]
        );
        let p = set.get("aider").unwrap();
        assert_eq!(p.approved_argv(None, &[]).unwrap(), p.argv(None).unwrap());
    }

    #[test]
    fn a_removed_profile_points_to_its_replacement() {
        let (set, _) = ProfileSet::load(None);
        assert!(set.get("gemini").is_none());
        let m = set.lookup("gemini").err().unwrap();
        assert!(
            m.contains("gemini was removed") && m.contains("use agy"),
            "{m}"
        );
        assert_eq!(
            set.lookup("nope").err().unwrap(),
            "unknown agent profile \"nope\""
        );
        assert_eq!(set.lookup("agy").unwrap().id, "agy");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("gemini.toml"),
            "id = \"gemini\"\nname = \"mine\"\ncommand = [\"gemini\"]\n",
        )
        .unwrap();
        let (set, _) = ProfileSet::load(Some(dir.path()));
        assert_eq!(set.lookup("gemini").unwrap().name, "mine");
    }

    fn opencode_config() -> serde_json::Value {
        let (set, _) = ProfileSet::load(None);
        let p = set.get("opencode").unwrap();
        assert_eq!(p.env["OPENCODE_DISABLE_PROJECT_CONFIG"], "1");
        serde_json::from_str(&p.env["OPENCODE_CONFIG_CONTENT"]).unwrap()
    }

    #[test]
    fn opencode_modes_ask_before_commands_in_every_agent() {
        let c = opencode_config();
        let edit = |agent: &str| c["agent"][agent]["permission"]["edit"].clone();
        for (agent, want) in [
            ("build", json!("ask")),
            ("general", json!("ask")),
            ("explore", json!("ask")),
            ("tmgr-accept-edits", json!("allow")),
        ] {
            assert_eq!(edit(agent), want, "{agent}");
        }
        assert_eq!(edit("plan")["*"], "deny");
        let quiet = [
            "grep",
            "glob",
            "list",
            "todowrite",
            "todoread",
            "question",
            "plan_enter",
        ];
        let mut rulesets: Vec<(&str, &serde_json::Value)> =
            ["build", "general", "explore", "tmgr-accept-edits", "plan"]
                .iter()
                .map(|a| (*a, &c["agent"][*a]["permission"]))
                .collect();
        rulesets.push(("top", &c["permission"]));
        for (agent, r) in rulesets {
            let rules = r.as_object().unwrap();
            assert_eq!(rules.keys().next().unwrap(), "*", "{agent}");
            assert_eq!(r["*"], "ask", "{agent}");
            for k in [
                "bash",
                "webfetch",
                "websearch",
                "codesearch",
                "task",
                "external_directory",
                "skill",
                "lsp",
                "doom_loop",
                "plan_exit",
            ] {
                assert_eq!(r[k], "ask", "{k} in {agent}");
            }
            for (k, v) in rules {
                if v == "allow" {
                    assert!(
                        quiet.contains(&k.as_str())
                            || (agent == "tmgr-accept-edits" && k == "edit"),
                        "{k} allowed in {agent}"
                    );
                }
            }
            assert_eq!(r["read"]["*.env"], "ask", "{agent}");
        }
        assert_eq!(c["permission"]["edit"], "ask");
    }

    #[test]
    fn claude_code_declares_its_trust_entry() {
        let (set, _) = ProfileSet::load(None);
        let t = set.get("claude-code").unwrap().trust.clone().unwrap();
        assert_eq!(t.file, ".claude.json");
        assert_eq!(t.path, ["projects", "{cwd}", "hasTrustDialogAccepted"]);
        for id in ["codex", "agy", "aider", "cursor-agent", "opencode"] {
            assert!(set.get(id).unwrap().trust.is_none(), "{id}");
        }
    }

    #[test]
    fn declared_trust_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let bad = [
            "file = \"/etc/x.json\"\npath = [\"a\"]",
            "file = \"../x.json\"\npath = [\"a\"]",
            "file = \"a/../x.json\"\npath = [\"a\"]",
            "file = \"\"\npath = [\"a\"]",
            "file = \"x.json\"\npath = []",
            "file = \"x.json\"\npath = [\"a\",\"b\",\"c\",\"d\",\"e\",\"f\",\"g\",\"h\",\"i\"]",
            "file = \"x.json\"\npath = [\"a\", \"\"]",
            "file = \"x.json\"\npath = [\"a-{cwd}\", \"b\"]",
            "file = \"x.json\"\npath = [\"{home}\", \"b\"]",
            "file = \"x.json\"\npath = [\"a\", \"{cwd}\"]",
            "file = \"x.json\"\npath = [\"a\", \"b\"]",
            "file = \"x.json\"\npath = [\"{cwd}\", \"{cwd}\", \"b\"]",
        ];
        for (i, table) in bad.iter().enumerate() {
            let text =
                format!("id = \"p{i}\"\nname = \"p\"\ncommand = [\"p\"]\n[trust]\n{table}\n");
            std::fs::write(dir.path().join(format!("p{i}.toml")), text).unwrap();
        }
        std::fs::write(
            dir.path().join("good.toml"),
            "id = \"good\"\nname = \"p\"\ncommand = [\"p\"]\n[trust]\nfile = \"sub/x.json\"\npath = [\"projects\", \"{cwd}\", \"ok\"]\n",
        )
        .unwrap();
        let (set, warnings) = ProfileSet::load(Some(dir.path()));
        assert_eq!(warnings.len(), bad.len(), "{warnings:?}");
        assert!(set.get("good").is_some());
        for i in 0..bad.len() {
            assert!(set.get(&format!("p{i}")).is_none(), "{i}");
        }
    }

    #[test]
    fn matcher_hits_bottom_lines() {
        let (set, _) = ProfileSet::load(None);
        let m = Matcher::new(set.get("claude-code").unwrap()).unwrap();
        let lines = vec!["working".to_string(), "Do you want to proceed?".to_string()];
        assert_eq!(
            m.check(&lines),
            Some((
                "blocked[0]".to_string(),
                "Do you want to proceed?".to_string()
            ))
        );
        assert_eq!(m.check(&["all quiet".to_string()]), None);
    }

    #[test]
    fn invalid_regex_names_rule() {
        let mut p = ProfileSet::load(None).0.get("codex").unwrap().clone();
        p.status.blocked = vec!["ok".into(), "(unclosed".into()];
        let err = Matcher::new(&p).err().unwrap();
        assert!(err.starts_with("blocked[1]:"), "{err}");
        p.status.blocked = vec![r"(\w{100}){100}".into()];
        assert!(Matcher::new(&p).is_err());
    }

    #[test]
    fn interrupt_keys_match_the_agents_and_the_ipc_agent_list() {
        let (set, _) = ProfileSet::load(None);
        let expect: [(&str, Option<&[u8]>); 6] = [
            ("claude-code", Some(b"\x1b")),
            ("codex", Some(b"\x1b")),
            ("opencode", Some(b"\x1b")),
            ("agy", Some(b"\x1b")),
            ("aider", Some(b"\x03")),
            ("cursor-agent", None),
        ];
        for (id, bytes) in expect {
            let m = Matcher::new(set.get(id).unwrap()).unwrap();
            assert_eq!(m.interrupt_bytes(), bytes, "profile {id}");
            assert_eq!(
                tmgr_ipc::session_ctrl::interrupt_agent(id),
                bytes.is_some(),
                "profile {id}"
            );
        }
    }

    #[test]
    fn profiles_define_safe_clear_draft_sequences_and_reject_ctrl_c() {
        let (set, _) = ProfileSet::load(None);
        for id in ["claude-code", "codex", "agy", "opencode"] {
            let p = set.get(id).unwrap();
            let m = Matcher::new(p).unwrap();
            assert_eq!(m.clear_draft_bytes(), b"\x05\x15", "profile {id}");
        }
        let bad = r#"
id = "custom"
name = "Custom"
command = ["custom"]
[prompt]
clear_draft = ["ctrl-c"]
"#;
        assert!(toml::from_str::<Profile>(bad).is_err());
    }
}
