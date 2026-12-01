use serde_json::{Map, Value};

const EXEC_SCAN_CAP: usize = 64 * 1024;
const MAX_EXEC_TOOLS: usize = 3;
const MAX_JS_DEPTH: usize = 6;
const MAX_JS_ITEMS: usize = 32;
pub(crate) const PATCH_SCAN_CAP: usize = 64 * 1024;
const MAX_PATCH_FILES: usize = 3;

const COMMAND_KEYS: [&str; 5] = ["command", "cmd", "CommandLine", "commandLine", "script"];
const PATH_KEYS: [&str; 9] = [
    "file_path",
    "notebook_path",
    "Path",
    "path",
    "filePath",
    "AbsolutePath",
    "TargetFile",
    "file",
    "filename",
];
const PATTERN_KEYS: [&str; 6] = ["pattern", "Pattern", "query", "Query", "regex", "Regex"];
const DIR_KEYS: [&str; 7] = [
    "path",
    "Path",
    "SearchPath",
    "SearchDirectory",
    "DirectoryPath",
    "Directory",
    "directory",
];
const URL_KEYS: [&str; 3] = ["url", "Url", "URL"];
const AGENT_KEYS: [&str; 4] = ["description", "Description", "Role", "TypeName"];
const PATCH_KEYS: [&str; 3] = ["patch", "input", "diff"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    Shell,
    Read,
    Edit,
    Patch,
    Search,
    WebSearch,
    Fetch,
    Agent,
    Other,
}

pub(crate) fn class_of(name: &str) -> Class {
    match name.to_ascii_lowercase().as_str() {
        "bash" | "run_command" | "exec_command" | "shell" | "shell_command" | "local_shell" => {
            Class::Shell
        }
        "read" | "read_file" | "view_file" | "view_image" => Class::Read,
        "edit"
        | "write"
        | "multiedit"
        | "notebookedit"
        | "edit_file"
        | "write_file"
        | "write_to_file"
        | "replace_file_content"
        | "multi_replace_file_content" => Class::Edit,
        "apply_patch" => Class::Patch,
        "grep" | "glob" | "grep_search" | "find_by_name" | "list_dir" | "list" | "search" => {
            Class::Search
        }
        "websearch" | "search_web" | "web_search_exa" | "web_search" => Class::WebSearch,
        "webfetch" | "read_url_content" | "web_fetch_exa" | "fetch" => Class::Fetch,
        "agent" | "task" | "invoke_subagent" => Class::Agent,
        _ => Class::Other,
    }
}

fn first<'a>(input: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .filter(|s| !s.trim().is_empty())
}

pub(crate) fn command_text(input: &Value) -> Option<String> {
    for key in COMMAND_KEYS {
        match input.get(key) {
            Some(Value::String(s)) if !s.trim().is_empty() => return Some(s.clone()),
            Some(Value::Array(items)) => {
                let words: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
                let script = match words.as_slice() {
                    [shell, flag, script, ..]
                        if matches!(
                            *shell,
                            "bash" | "sh" | "zsh" | "/bin/bash" | "/bin/sh" | "/bin/zsh"
                        ) && flag.starts_with('-')
                            && flag.ends_with('c') =>
                    {
                        Some((*script).to_string())
                    }
                    [] => None,
                    _ => Some(
                        words
                            .iter()
                            .map(|w| shell_word(w))
                            .collect::<Vec<_>>()
                            .join(" "),
                    ),
                };
                if let Some(s) = script.filter(|s| !s.trim().is_empty()) {
                    return Some(s);
                }
            }
            _ => {}
        }
    }
    None
}

fn shell_word(word: &str) -> String {
    if !word.is_empty() && !word.contains(|c: char| c.is_whitespace() || matches!(c, '\'' | '"')) {
        return word.to_string();
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

pub(crate) fn tool_note(input: &Value) -> Option<&str> {
    first(input, &["toolSummary"])
}

pub(crate) fn path_of(input: &Value) -> Option<&str> {
    first(input, &PATH_KEYS)
}

pub(crate) fn dir_of(input: &Value) -> Option<&str> {
    first(input, &DIR_KEYS)
}

pub(crate) fn pattern_of(input: &Value) -> Option<&str> {
    first(input, &PATTERN_KEYS)
}

pub(crate) fn url_of(input: &Value) -> Option<&str> {
    first(input, &URL_KEYS)
}

pub(crate) fn agent_of(input: &Value) -> Option<&str> {
    first(input, &AGENT_KEYS)
}

pub(crate) fn patch_text(input: &Value) -> Option<&str> {
    input.as_str().or_else(|| first(input, &PATCH_KEYS))
}

pub(crate) fn normalize_home(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() && (path == home || path.starts_with(&format!("{home}/"))) {
            return format!("~{}", &path[home.len()..]);
        }
    }
    for root in ["/Users/", "/home/"] {
        if let Some(rest) = path.strip_prefix(root) {
            return match rest.split_once('/') {
                Some((user, tail)) if !user.is_empty() => format!("~/{tail}"),
                _ => "~".to_string(),
            };
        }
    }
    path.to_string()
}

pub(crate) fn patch_files(patch: &str) -> Vec<(&'static str, String)> {
    let mut end = patch.len().min(PATCH_SCAN_CAP);
    while !patch.is_char_boundary(end) {
        end -= 1;
    }
    patch[..end]
        .lines()
        .filter_map(|line| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            for (marker, verb) in [
                ("*** Add File:", "Add"),
                ("*** Update File:", "Update"),
                ("*** Delete File:", "Delete"),
            ] {
                if let Some(path) = line.strip_prefix(marker) {
                    let path = path.trim();
                    return (!path.is_empty()).then(|| (verb, path.to_string()));
                }
            }
            None
        })
        .collect()
}

pub(crate) fn patch_summary(patch: &str) -> Option<String> {
    let files = patch_files(patch);
    if files.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = files
        .iter()
        .take(MAX_PATCH_FILES)
        .map(|(verb, path)| format!("{verb} {}", normalize_home(path)))
        .collect();
    if files.len() > MAX_PATCH_FILES {
        parts.push(format!("+{} more", files.len() - MAX_PATCH_FILES));
    }
    Some(parts.join(", "))
}

pub(crate) fn exec_calls(src: &str) -> Vec<(String, Value)> {
    let mut end = src.len().min(EXEC_SCAN_CAP);
    while !src.is_char_boundary(end) {
        end -= 1;
    }
    let mut p = Parser::new(&src[..end]);
    let mut calls = Vec::new();
    while let Some(c) = p.peek() {
        let rest = &p.s[p.i..];
        if matches!(c, '"' | '\'' | '`') {
            if p.string().is_none() {
                break;
            }
        } else if rest.starts_with("//") {
            p.i += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            p.i += rest.find("*/").map_or(rest.len(), |e| e + 2);
        } else if rest.starts_with("tools.") && p.boundary() {
            p.i += "tools.".len();
            let name: String = p.s[p.i..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if name.is_empty() {
                continue;
            }
            p.i += name.len();
            p.ws();
            let arg = if p.peek() == Some('(') {
                p.bump();
                match p.value(0) {
                    Some(v) => v,
                    None => {
                        calls.push((name, Value::Null));
                        break;
                    }
                }
            } else {
                Value::Null
            };
            calls.push((name, arg));
            if calls.len() >= MAX_EXEC_TOOLS {
                break;
            }
        } else {
            p.bump();
        }
    }
    calls
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Parser { s, i: 0 }
    }

    fn boundary(&self) -> bool {
        self.s[..self.i]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$')))
    }

    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += c.len_utf8();
        Some(c)
    }

    fn ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        self.ws();
        let v = match self.peek()? {
            '"' | '\'' | '`' => Value::String(self.string()?),
            '{' if depth < MAX_JS_DEPTH => self.object(depth + 1)?,
            '[' if depth < MAX_JS_DEPTH => self.array(depth + 1)?,
            _ => {
                self.skip_expr();
                return Some(Value::Null);
            }
        };
        self.ws();
        if !matches!(self.peek(), None | Some(',' | '}' | ']' | ')')) {
            self.skip_expr();
        }
        Some(v)
    }

    fn string(&mut self) -> Option<String> {
        let quote = self.bump()?;
        let mut out = String::new();
        loop {
            let c = self.bump()?;
            if c == quote {
                return Some(out);
            }
            if c != '\\' {
                out.push(c);
                continue;
            }
            match self.bump()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'x' => out.push(self.hex(2).unwrap_or('?')),
                'u' => out.push(self.hex(4).unwrap_or('?')),
                '\n' => {}
                other => out.push(other),
            }
        }
    }

    fn hex(&mut self, n: usize) -> Option<char> {
        let digits = self.s.get(self.i..self.i + n)?;
        let code = u32::from_str_radix(digits, 16).ok()?;
        self.i += n;
        char::from_u32(code)
    }

    fn key(&mut self) -> Option<String> {
        self.ws();
        match self.peek()? {
            '"' | '\'' | '`' => self.string(),
            c if c.is_ascii_alphabetic() || c == '_' || c == '$' => {
                let start = self.i;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
                {
                    self.bump();
                }
                Some(self.s[start..self.i].to_string())
            }
            _ => None,
        }
    }

    fn object(&mut self, depth: usize) -> Option<Value> {
        self.bump();
        let mut map = Map::new();
        for _ in 0..MAX_JS_ITEMS {
            self.ws();
            match self.peek()? {
                '}' => {
                    self.bump();
                    return Some(Value::Object(map));
                }
                ',' => {
                    self.bump();
                    continue;
                }
                _ => {}
            }
            let key = self.key()?;
            self.ws();
            if self.peek() != Some(':') {
                self.skip_expr();
                continue;
            }
            self.bump();
            let v = self.value(depth)?;
            map.insert(key, v);
        }
        Some(Value::Object(map))
    }

    fn array(&mut self, depth: usize) -> Option<Value> {
        self.bump();
        let mut items = Vec::new();
        for _ in 0..MAX_JS_ITEMS {
            self.ws();
            match self.peek()? {
                ']' => {
                    self.bump();
                    return Some(Value::Array(items));
                }
                ',' => {
                    self.bump();
                    continue;
                }
                _ => {}
            }
            items.push(self.value(depth)?);
        }
        Some(Value::Array(items))
    }

    fn skip_expr(&mut self) {
        let mut depth = 0usize;
        while let Some(c) = self.peek() {
            match c {
                '"' | '\'' | '`' => {
                    if self.string().is_none() {
                        return;
                    }
                    continue;
                }
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                }
                ',' if depth == 0 => return,
                _ => {}
            }
            self.bump();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_of_every_agent_map_to_a_class() {
        let cases = [
            ("Bash", Class::Shell),
            ("bash", Class::Shell),
            ("run_command", Class::Shell),
            ("exec_command", Class::Shell),
            ("shell", Class::Shell),
            ("Read", Class::Read),
            ("read_file", Class::Read),
            ("edit_file", Class::Edit),
            ("write_file", Class::Edit),
            ("MultiEdit", Class::Edit),
            ("apply_patch", Class::Patch),
            ("grep_search", Class::Search),
            ("find_by_name", Class::Search),
            ("search_web", Class::WebSearch),
            ("web_search_exa", Class::WebSearch),
            ("webfetch", Class::Fetch),
            ("invoke_subagent", Class::Agent),
            ("post_message", Class::Other),
        ];
        for (name, class) in cases {
            assert_eq!(class_of(name), class, "{name}");
        }
    }

    #[test]
    fn command_text_reads_every_agent_shape() {
        assert_eq!(
            command_text(&json!({"CommandLine": "git status"})).as_deref(),
            Some("git status")
        );
        assert_eq!(
            command_text(&json!({"cmd": "ls -la"})).as_deref(),
            Some("ls -la")
        );
        assert_eq!(
            command_text(&json!({"command": ["bash", "-lc", "cargo test -p x"]})).as_deref(),
            Some("cargo test -p x")
        );
        assert_eq!(
            command_text(&json!({"command": ["git", "log", "-1"]})).as_deref(),
            Some("git log -1")
        );
        assert_eq!(command_text(&json!({"command": ""})), None);
        assert_eq!(command_text(&json!({})), None);
    }

    #[test]
    fn foreign_home_prefixes_are_not_leaked() {
        assert_eq!(normalize_home("/Users/someone/proj/a.rs"), "~/proj/a.rs");
        assert_eq!(normalize_home("/home/dev/x"), "~/x");
        assert_eq!(normalize_home("/Users/someone"), "~");
        assert_eq!(normalize_home("/srv/app/a.rs"), "/srv/app/a.rs");
        assert_eq!(normalize_home("rel/a.rs"), "rel/a.rs");
    }

    #[test]
    fn patch_summary_lists_files_and_never_the_body() {
        let patch = "*** Begin Patch\n*** Update File: /Users/me/p/a.rs\n@@\n-secret_old\n+secret_new\n*** Add File: b.rs\n+x\n*** Delete File: c.rs\n*** Update File: d.rs\n*** End Patch";
        let s = patch_summary(patch).unwrap();
        assert_eq!(s, "Update ~/p/a.rs, Add b.rs, Delete c.rs, +1 more");
        assert!(!s.contains("secret"));
        assert_eq!(patch_summary("no files here"), None);
        let ctx = "*** Begin Patch\n*** Update File: real.rs\n@@\n *** Update File: SECRET_CONTEXT\n+*** Add File: SECRET_ADDED\n-*** Delete File: SECRET_DELETED\n*** End Patch";
        let s = patch_summary(ctx).unwrap();
        assert_eq!(s, "Update real.rs");
        assert!(!s.contains("SECRET"));
    }

    #[test]
    fn exec_cells_yield_inner_tools_with_their_arguments() {
        let calls = exec_calls(
            r#"const r = await tools.exec_command({"cmd":"rg -n \"fn main\" src","workdir":"/w","max_output_tokens":6000}); text(r.output);"#,
        );
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "exec_command");
        assert_eq!(calls[0].1["cmd"], "rg -n \"fn main\" src");
        assert_eq!(calls[0].1["workdir"], "/w");
    }

    #[test]
    fn exec_cells_accept_js_object_literals() {
        let calls = exec_calls(
            "const a = await tools.exec_command({cmd:'git diff --stat', yield_time_ms: 500, workdir: `/w`});\nconst b = tools.mcp__exa__web_search_exa({query: \"codex rollout\\nformat\", numResults: 3});",
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].1["cmd"], "git diff --stat");
        assert_eq!(calls[0].1["workdir"], "/w");
        assert_eq!(calls[1].0, "mcp__exa__web_search_exa");
        assert_eq!(calls[1].1["query"], "codex rollout\nformat");
    }

    #[test]
    fn exec_cells_in_parallel_keep_order_and_cap_at_three() {
        let src = "await Promise.all([tools.a({x:'1'}), tools.b({x:'2'}), tools.c({x:'3'}), tools.d({x:'4'})])";
        let names: Vec<String> = exec_calls(src).into_iter().map(|c| c.0).collect();
        assert_eq!(names, ["a", "b", "c"]);
    }

    #[test]
    fn exec_cells_with_a_string_argument_keep_it() {
        let calls = exec_calls(
            "await tools.apply_patch(`*** Begin Patch\n*** Update File: a.rs\n*** End Patch`)",
        );
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "apply_patch");
        assert_eq!(
            patch_summary(patch_text(&calls[0].1).unwrap()).as_deref(),
            Some("Update a.rs")
        );
    }

    #[test]
    fn exec_cells_without_tools_or_with_junk_are_harmless() {
        assert!(exec_calls("const r = ALL_TOOLS.filter(x => x.name)").is_empty());
        assert!(exec_calls("mytools.exec_command({cmd:'x'})").is_empty());
        let junk = exec_calls("tools.exec_command({cmd: 'unterminated");
        assert_eq!(junk.len(), 1);
        assert_eq!(junk[0].0, "exec_command");
        let bare = exec_calls("const f = tools.view_image;");
        assert_eq!(bare, [("view_image".to_string(), Value::Null)]);
        let computed = exec_calls("tools.exec_command({cmd: base + '/x', workdir: '/w'})");
        assert_eq!(computed[0].1.get("cmd"), Some(&Value::Null));
        assert_eq!(computed[0].1["workdir"], "/w");
    }

    #[test]
    fn exec_scan_is_bounded() {
        let huge = format!(
            "{}tools.exec_command({{cmd:'x'}})",
            " ".repeat(EXEC_SCAN_CAP + 10)
        );
        assert!(exec_calls(&huge).is_empty());
        let deep = format!("tools.f({})", "[".repeat(5000));
        assert_eq!(exec_calls(&deep).len(), 1);
        let multibyte = format!("{}é", "a".repeat(EXEC_SCAN_CAP - 1));
        let _ = exec_calls(&multibyte);
    }

    #[test]
    fn tools_named_inside_strings_and_comments_are_not_calls() {
        let src = "// tools.exec_command({cmd:'x'})\n/* tools.view_image({path:'p'}) */ const s = \"tools.apply_patch(1)\"; const t = `tools.exec_command({cmd:'y'})`; await tools.exec_command({cmd:'real'});";
        let calls = exec_calls(src);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1["cmd"], "real");
    }

    #[test]
    fn structured_argv_keeps_word_boundaries() {
        assert_eq!(
            command_text(&json!({"command": ["cmd", "--password", "two words", "it's"]}))
                .as_deref(),
            Some("cmd --password 'two words' 'it'\\''s'")
        );
    }
}
