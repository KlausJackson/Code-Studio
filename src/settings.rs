//! Settings with VS Code's names. The workspace's win over the user's, those over VS Code's own file.

use crate::json;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Settings {
    layers: Vec<Value>,
    pub own_file: PathBuf,
}

/// What a new settings file says, so that the options can be found.
pub const TEMPLATE: &str = r#"// Code Studio settings. Names are the same as in VS Code.
// Whatever is not set here is taken from VS Code's settings.json, if you have one.
{
	// "codeStudio.useVscodeSettings": true,
	// "codeStudio.useVscodeExtensions": true,

	// "workbench.colorTheme": "Dark Modern",
	// "workbench.iconTheme": "vs-seti",
	// "window.fontSize": 15,

	// "editor.fontSize": 16,
	// "editor.fontFamily": "Cascadia Code, Consolas",
	// "editor.lineHeight": 0,
	// "editor.wordWrap": "off",
	// "editor.tabSize": 4,
	// "editor.insertSpaces": true,
	// "editor.formatOnSave": false,
	// "editor.rulers": [],
	// "files.autoSave": "off",
	// Copies of saved files for the timeline
	// "workbench.localHistory.enabled": true,
	// "codeStudio.codeMap": true,
	// "terminal.integrated.fontSize": 15,

	// The icons at the left. Easier: drag them, or right click on them
	// "codeStudio.sideBarOrder": ["explorer", "search", "git", "projects", "platformio", "agents", "media", "extensions", "llama", "github", "portfolio"],
	// "codeStudio.sideBarHidden": [],
	// The pages that two of them open
	// "codeStudio.githubUrl": "https://github.com/klausjackson",
	// "codeStudio.portfolioUrl": "https://klausjackson.github.io/portfolio/",

	// A colour for every section of a LaTeX file
	// "codeStudio.latexSectionColors": true,

	// Problems at the end of their line
	// "codeStudio.inlineProblems": true,

	// Where the web page of the local llama server is
	// "codeStudio.llamaUrl": "http://127.0.0.1:9931/",
	// How much the server remembers when Code Studio starts it, in tokens, and how much it may think before an answer (-1: any)
	// "codeStudio.llamaContext": 32768,
	// "codeStudio.llamaThinking": 0,
	// A model of that server for pi and goose. Empty: what they were set up with
	// "codeStudio.agentModel": "",

	// What runs with "Run File": first the commands before it, then the file. Easier under Run > Commands for Each Language
	// "codeStudio.run": { "python": { "before": "activate base", "command": "python -u $fileName" } },
	// What "Generate Structure Markdown" leaves out, besides what .gitignore names
	// "codeStudio.structureIgnore": ["node_modules", "target", "docs/old"],
	// "codeStudio.structureUsesGitignore": true,

	// Language servers start with the first file that needs them. Turn all or some off:
	// "codeStudio.languageServers.enabled": true,
	// "codeStudio.languageServers": { "java": false, "lua": { "command": ["lua-language-server.exe"] } },

	// A folder with projects, for "Open Project"
	// "projectManager.git.baseFolders": ["C:\\Projects"]
}
"#;

impl Settings {
    pub fn load(own: &Path, workspace: Option<&Path>) -> Settings {
        let read = |p: &Path| std::fs::read(p).ok().and_then(|b| json::parse_bytes(&b)).unwrap_or_default();
        let mine = read(own);
        let vscode = match std::env::var_os("APPDATA") {
            Some(a) if mine["codeStudio.useVscodeSettings"] != false => read(&PathBuf::from(a).join("Code/User/settings.json")),
            _ => Value::Null,
        };
        let work = workspace.map(read).unwrap_or_default();
        // A workspace file has its settings one level down.
        let work = if work["settings"].is_object() { work["settings"].clone() } else { work };
        Settings { layers: vec![work, mine, vscode], own_file: own.into() }
    }

    pub fn get(&self, key: &str) -> &Value {
        self.layers.iter().map(|l| &l[key]).find(|v| !v.is_null()).unwrap_or(&Value::Null)
    }

    /// Only from files outside the project, for settings that name programs to run.
    pub fn trusted(&self, key: &str) -> &Value {
        self.layers.iter().skip(1).map(|l| &l[key]).find(|v| !v.is_null()).unwrap_or(&Value::Null)
    }

    /// `[lang]` sections win over the plain setting.
    pub fn lang(&self, lang: &str, key: &str) -> &Value {
        let section = format!("[{lang}]");
        self.layers.iter().map(|l| &l[&section][key]).find(|v| !v.is_null()).unwrap_or_else(|| self.get(key))
    }

    pub fn bool(&self, key: &str, or: bool) -> bool {
        self.get(key).as_bool().unwrap_or(or)
    }

    pub fn num(&self, key: &str, or: f32) -> f32 {
        self.get(key).as_f64().map_or(or, |n| n as f32)
    }

    pub fn str<'a>(&'a self, key: &str, or: &'a str) -> &'a str {
        self.get(key).as_str().unwrap_or(or)
    }

    /// All settings below a prefix as one object, which is how language servers ask for them.
    pub fn section(&self, name: &str) -> Value {
        let whole = self.trusted(name);
        if !whole.is_null() {
            return whole.clone();
        }
        let mut out = Value::Null;
        for layer in self.layers.iter().skip(1).rev() {
            for (k, v) in layer.as_object().into_iter().flatten() {
                let Some(rest) = k.strip_prefix(name).and_then(|r| r.strip_prefix('.')) else { continue };
                let mut at = &mut out;
                for part in rest.split('.') {
                    if !at.is_object() {
                        *at = Value::Object(Default::default());
                    }
                    at = &mut at[part];
                }
                *at = v.clone();
            }
        }
        out
    }

    /// Changes one line of the user's file and leaves its comments alone.
    pub fn write(&self, key: &str, value: &Value) -> std::io::Result<()> {
        let old = match std::fs::read_to_string(&self.own_file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => TEMPLATE.into(),
            old => old?,
        };
        std::fs::write(&self.own_file, set(&old, key, value))
    }
}

/// The end of the string, comment, list or plain word that starts at `i`.
fn token(b: &[u8], i: usize) -> usize {
    let skip = |i: usize| match b[i] {
        b'"' => {
            let mut k = i + 1;
            while k < b.len() && b[k] != b'"' {
                k += 1 + (b[k] == b'\\') as usize;
            }
            k + 1
        }
        b'/' if b.get(i + 1) == Some(&b'/') => b[i..].iter().position(|c| *c == b'\n').map_or(b.len(), |n| i + n),
        b'/' if b.get(i + 1) == Some(&b'*') => b[i + 2..].windows(2).position(|w| w == b"*/").map_or(b.len(), |n| i + n + 4),
        _ => i + 1,
    };
    let end = match b[i] {
        b'{' | b'[' => {
            let (mut k, mut depth) = (i, 0);
            while k < b.len() {
                match b[k] {
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => depth -= 1,
                    _ => {}
                }
                k = skip(k);
                if depth == 0 {
                    break;
                }
            }
            k
        }
        c if c.is_ascii_alphanumeric() || c == b'-' => b[i..].iter().position(|c| !(c.is_ascii_alphanumeric() || b"+-.".contains(c))).map_or(b.len(), |n| i + n),
        _ => skip(i),
    };
    end.min(b.len())
}

/// Changes or adds one value of a JSON object, and nothing else in the text.
fn set(text: &str, key: &str, value: &Value) -> String {
    let b = text.as_bytes();
    let blank = |mut i: usize| {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i = if b[i] == b'/' { token(b, i) } else { i + 1 };
        }
        i
    };
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let name = format!("\"{key}\"");
    let open = blank(if text.starts_with('\u{feff}') { 3 } else { 0 });
    if b.get(open) != Some(&b'{') {
        // Nothing in it but blanks and comments.
        return format!("{text}{{{nl}\t{name}: {value}{nl}}}{nl}");
    }
    let mut i = blank(open + 1);
    let empty = b.get(i).is_none_or(|c| *c == b'}');
    let mut found = None;
    while i < b.len() && b[i] != b'}' {
        let end = token(b, i);
        let colon = blank(end);
        if b[i] == b'"' && b.get(colon) == Some(&b':') {
            let from = blank(colon + 1);
            if from >= b.len() {
                break;
            }
            let to = token(b, from);
            // The last one counts.
            if text.get(i..end) == Some(&name) {
                found = Some((from, to));
            }
            i = blank(to);
        } else {
            i = blank(end.max(i + 1));
        }
    }
    match found {
        Some((from, to)) => format!("{}{value}{}", &text[..from], &text[to..]),
        None => {
            let rest = &text[open + 1..];
            let comma = if empty { "" } else { "," };
            let gap = if rest.trim_start_matches([' ', '\t']).starts_with(['\r', '\n']) { "" } else { nl };
            format!("{}{nl}\t{name}: {value}{comma}{gap}{rest}", &text[..=open])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_a_setting_keeps_the_rest() {
        let t = set(TEMPLATE, "editor.fontSize", &18.into());
        assert_eq!(json::parse(&t).unwrap()["editor.fontSize"], 18);
        assert!(t.contains("// Problems at"));
        let t = set(&t, "editor.fontSize", &20.into());
        assert_eq!(json::parse(&t).unwrap()["editor.fontSize"], 20);
        assert_eq!(t.matches("\"editor.fontSize\": ").count(), 2, "one real, one commented");
        assert_eq!(json::parse(&set("", "a", &1.into())).unwrap()["a"], 1);
        // Whatever the layout, all else stays.
        for t in ["{ \"x\": \"} // no\", \"y\": [1, {\"a\": 5}] }", "{\"x\":\"} // no\",\"y\":[1,{\"a\":5}]}", "// first {\n{\r\n  /* \"a\": 3 */\r\n  \"x\": \"} // no\", // \"a\"\r\n  \"y\": [1, {\"a\": 5}],\r\n}\r\n"] {
            let one = set(t, "a", &"é".into());
            let two = set(&one, "a", &2.into());
            for (t, a) in [(one, Value::from("é")), (two, Value::from(2))] {
                let v = json::parse(&t).unwrap();
                assert_eq!((&v["a"], v["x"].as_str(), &v["y"][1]["a"]), (&a, Some("} // no"), &5.into()), "{t}");
            }
        }
        assert_eq!(json::parse(&set("{}", "a", &1.into())).unwrap()["a"], 1);
        assert_eq!(set("{\"a\": 1 // why\n}", "a", &2.into()), "{\"a\": 2 // why\n}");
        for broken in ["{", "{\"a\"", "{\"a\":", "{\"a\": \"x", "{]", "[1]"] {
            set(broken, "a", &1.into());
        }
    }
}
