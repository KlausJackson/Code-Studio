//! Finds what installed VS Code extensions contribute: themes, icon themes, grammars, languages, snippets.
//! Only declarations are read. No extension code runs here.

use crate::json;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

/// Grammars and base themes from VS Code (MIT), see tools/pack_assets.py.
static BUILTIN: &[u8] = include_bytes!("../assets/builtin.zip");
const SCHEME: &str = "builtin:/";

thread_local! {
    static ZIP: RefCell<Option<zip::ZipArchive<Cursor<&'static [u8]>>>> = const { RefCell::new(None) };
}

/// Reads a file of an extension, wherever that extension lives.
pub fn read(path: &str) -> Option<Vec<u8>> {
    let Some(inner) = path.strip_prefix(SCHEME) else { return std::fs::read(path).ok() };
    ZIP.with_borrow_mut(|z| {
        let z = z.get_or_insert_with(|| zip::ZipArchive::new(Cursor::new(BUILTIN)).expect("built in"));
        let mut out = vec![];
        z.by_name(inner).ok()?.read_to_end(&mut out).ok()?;
        Some(out)
    })
}

pub fn parent(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// Joins with forward slashes and resolves `.` and `..`.
pub fn join(dir: &str, rel: &str) -> String {
    let mut out = dir.trim_end_matches('/').to_string();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => out.truncate(out.rfind('/').unwrap_or(0)),
            p => {
                out.push('/');
                out.push_str(p);
            }
        }
    }
    out
}

#[derive(Clone, Default)]
pub struct ThemeEntry {
    pub label: String,
    pub id: String,
    pub ui: String,
    pub path: String,
}

#[derive(Clone, Default)]
pub struct Language {
    pub id: String,
    pub name: String,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
    pub first_line: Option<String>,
    pub config: Option<String>,
}

#[derive(Clone)]
pub struct GrammarEntry {
    pub path: String,
    pub inject_to: Vec<String>,
}

#[derive(Clone)]
pub struct Info {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub dir: String,
    /// What Code Studio uses of it, in words. Empty: nothing.
    pub uses: String,
    pub own: bool,
}

#[derive(Default)]
pub struct Index {
    pub themes: Vec<ThemeEntry>,
    pub icon_themes: Vec<ThemeEntry>,
    pub languages: Vec<Language>,
    pub grammars: HashMap<String, GrammarEntry>,
    /// The grammar of each language. Several languages may share one.
    scopes: HashMap<String, String>,
    pub snippets: Vec<(String, String)>,
    pub infos: Vec<Info>,
}

/// Where VS Code keeps its extensions on this computer.
pub fn vscode_dir() -> Option<PathBuf> {
    std::env::var_os("VSCODE_EXTENSIONS")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".vscode/extensions")))
        .filter(|p| p.is_dir())
}

/// `publisher.name`, version and folder of the newest copy of every extension in `dir`.
fn folders(dir: &Path) -> Vec<(String, String, PathBuf)> {
    let gone = std::fs::read(dir.join(".obsolete")).ok().and_then(|b| json::parse_bytes(&b)).unwrap_or_default();
    // VS Code's own list. What it no longer names was uninstalled, even if the folder is still there.
    let list = std::fs::read(dir.join("extensions.json")).ok().and_then(|b| json::parse_bytes(&b)).unwrap_or_default();
    let listed: HashSet<String> = list.as_array().into_iter().flatten().filter_map(|e| e["relativeLocation"].as_str()).map(str::to_lowercase).collect();
    let mut found: HashMap<String, (Vec<u32>, String, PathBuf)> = HashMap::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let folder = e.file_name().to_string_lossy().into_owned();
        if gone[&folder].as_bool() == Some(true) || !listed.is_empty() && !listed.contains(&folder.to_lowercase()) || !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        // publisher.name-1.2.3-win32-x64
        let Some(cut) = folder.match_indices('-').map(|m| m.0).find(|i| folder[i + 1..].starts_with(|c: char| c.is_ascii_digit()) && folder[i + 1..].contains('.')) else { continue };
        let version = folder[cut + 1..].split('-').next().unwrap_or("").to_string();
        let order: Vec<u32> = version.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        let id = folder[..cut].to_lowercase();
        if found.get(&id).is_none_or(|f| f.0 < order) {
            found.insert(id, (order, version, e.path()));
        }
    }
    let mut all: Vec<_> = found.into_iter().map(|(id, (_, v, p))| (id, v, p)).collect();
    all.sort();
    all
}

/// Ids and versions of what is installed now.
pub fn installed(own: &Path, use_vscode: bool) -> HashMap<String, String> {
    let vscode = if use_vscode { vscode_dir() } else { None };
    vscode.iter().map(PathBuf::as_path).chain([own]).flat_map(folders).map(|f| (f.0, f.1)).collect()
}

/// The folder of an installed extension, for the programs some of them bring along.
pub fn find(id: &str, own: &Path) -> Option<PathBuf> {
    [Some(own.to_path_buf()), vscode_dir()].into_iter().flatten().find_map(|d| folders(&d).into_iter().find(|f| f.0 == id).map(|f| f.2))
}

fn slim(dir: &Path) -> Option<Value> {
    let p = json::parse_bytes(&std::fs::read(dir.join("package.json")).ok()?)?;
    let nls = std::fs::read(dir.join("package.nls.json")).ok().and_then(|b| json::parse_bytes(&b)).unwrap_or_default();
    let tr = |v: &Value| -> Value {
        let Some(s) = v.as_str() else { return v.clone() };
        let key = s.strip_prefix('%').and_then(|s| s.strip_suffix('%'));
        key.and_then(|k| nls[k].as_str().or(nls[k]["message"].as_str())).map_or(v.clone(), |t| t.into())
    };
    let mut c = json!({});
    for k in ["languages", "grammars", "themes", "iconThemes", "snippets"] {
        if let Some(list) = p["contributes"][k].as_array() {
            let mut list = list.clone();
            for item in &mut list {
                if item["label"].is_string() {
                    item["label"] = tr(&item["label"]);
                }
            }
            c[k] = list.into();
        }
    }
    Some(json!({"name": p["name"], "displayName": tr(&p["displayName"]), "description": tr(&p["description"]), "contributes": c}))
}

impl Index {
    /// `own` is Code Studio's extensions folder, `cache` a file that makes the next start fast.
    pub fn load(own: &Path, cache: &Path, use_vscode: bool) -> Index {
        let mut index = Index::default();
        ZIP.with_borrow_mut(|z| {
            let z = z.get_or_insert_with(|| zip::ZipArchive::new(Cursor::new(BUILTIN)).expect("built in"));
            let names: Vec<String> = z.file_names().filter(|n| n.ends_with("/package.json")).map(Into::into).collect();
            names
        })
        .into_iter()
        .for_each(|n| {
            if let Some(p) = read(&format!("{SCHEME}{n}")).and_then(|b| json::parse_bytes(&b)) {
                index.add(&p, &format!("{SCHEME}{}", parent(&n)));
            }
        });

        let mut dirs = vec![];
        if use_vscode && let Some(d) = vscode_dir() {
            dirs.extend(folders(&d).into_iter().map(|f| (f, false)));
        }
        dirs.extend(folders(own).into_iter().map(|f| (f, true)));
        let old = std::fs::read(cache).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_default();
        let mut new = json!({});
        for ((id, version, path), own) in dirs {
            let dir = path.to_string_lossy().replace('\\', "/");
            let p = match &old[&dir] {
                Value::Null => slim(&path).unwrap_or(json!({})),
                known => known.clone(),
            };
            index.infos.retain(|i| i.id != id); // an own copy replaces VS Code's
            let mut uses = index.add(&p, &dir);
            if let Some(u) = crate::tools::uses_of(&id) {
                uses.push(u);
            }
            let text = |k: &str| p[k].as_str().unwrap_or("").to_string();
            let name = if p["displayName"].is_string() { text("displayName") } else { id.clone() };
            index.infos.push(Info { id, name, description: text("description"), version, dir: dir.clone(), uses: uses.join(", "), own });
            new[&dir] = p;
        }
        if new != old {
            let _ = std::fs::write(cache, new.to_string());
        }
        index.infos.sort_by_key(|i| (i.uses.is_empty(), i.name.to_lowercase()));
        index.themes.sort_by_key(|t| (t.ui == "vs" || t.ui == "hc-light", t.label.to_lowercase()));
        index
    }

    fn add(&mut self, p: &Value, dir: &str) -> Vec<&'static str> {
        let c = &p["contributes"];
        let list = |k: &str| c[k].as_array().cloned().unwrap_or_default();
        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        let strings = |v: &Value| v.as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(|x| x.to_string()).collect::<Vec<_>>();
        let mut uses = vec![];
        for (key, word) in [("themes", "colour themes"), ("iconThemes", "icon themes")] {
            for t in list(key) {
                let label = if t["label"].is_string() { s(&t["label"]) } else { s(&t["id"]) };
                let id = if t["id"].is_string() { s(&t["id"]) } else { label.clone() };
                let entry = ThemeEntry { label, id, ui: s(&t["uiTheme"]), path: join(dir, &s(&t["path"])) };
                let to = if key == "themes" { &mut self.themes } else { &mut self.icon_themes };
                to.retain(|o| o.id != entry.id);
                to.push(entry);
                if !uses.contains(&word) {
                    uses.push(word);
                }
            }
        }
        for l in list("languages") {
            let id = s(&l["id"]);
            let at = self.languages.iter().position(|x| x.id == id).unwrap_or_else(|| {
                self.languages.push(Language { id: id.clone(), ..Default::default() });
                self.languages.len() - 1
            });
            let e = &mut self.languages[at];
            e.extensions.extend(strings(&l["extensions"]).into_iter().map(|x| x.to_lowercase()));
            e.filenames.extend(strings(&l["filenames"]).into_iter().map(|x| x.to_lowercase()));
            if let Some(n) = l["aliases"][0].as_str()
                && e.name.is_empty()
            {
                e.name = n.into();
            }
            if let Some(f) = l["firstLine"].as_str() {
                e.first_line = Some(f.into());
            }
            if let Some(f) = l["configuration"].as_str() {
                e.config = Some(join(dir, f));
            }
        }
        for g in list("grammars") {
            if let Some(l) = g["language"].as_str() {
                self.scopes.insert(l.into(), s(&g["scopeName"]));
            }
            let entry = GrammarEntry { path: join(dir, &s(&g["path"])), inject_to: strings(&g["injectTo"]) };
            self.grammars.insert(s(&g["scopeName"]), entry);
            if !uses.contains(&"syntax colouring") {
                uses.push("syntax colouring");
            }
        }
        for n in list("snippets") {
            let path = join(dir, &s(&n["path"]));
            let langs = if n["language"].is_array() { strings(&n["language"]) } else { vec![s(&n["language"])] };
            self.snippets.extend(langs.into_iter().map(|l| (l, path.clone())));
            if !uses.contains(&"snippets") {
                uses.push("snippets");
            }
        }
        uses
    }

    /// The language of a file by its name, then by its first line.
    pub fn language_of(&self, name: &str, first_line: &str, associations: &Value) -> String {
        let name = name.to_lowercase();
        for (pattern, lang) in associations.as_object().into_iter().flatten() {
            let p = pattern.trim_start_matches("**/").to_lowercase();
            if p == name || p.strip_prefix('*').is_some_and(|end| name.ends_with(end)) {
                return lang.as_str().unwrap_or("").into();
            }
        }
        if let Some(l) = self.languages.iter().rev().find(|l| l.filenames.contains(&name)) {
            return l.id.clone();
        }
        // The longest matching extension wins, so .d.ts beats .ts. Of equals, the last contributed.
        let by_ext = self.languages.iter().filter_map(|l| l.extensions.iter().filter(|e| name.ends_with(e.as_str())).map(|e| e.len()).max().map(|n| (n, l)));
        if let Some((_, l)) = by_ext.max_by_key(|(n, l)| (*n, self.has_grammar(&l.id))) {
            return l.id.clone();
        }
        let shebang = self.languages.iter().find(|l| l.first_line.as_ref().is_some_and(|r| onig::Regex::new(r).is_ok_and(|r| r.find(first_line).is_some_and(|m| m.0 == 0))));
        shebang.map_or("plaintext".into(), |l| l.id.clone())
    }

    fn has_grammar(&self, lang: &str) -> bool {
        self.scopes.contains_key(lang)
    }

    pub fn language_name<'a>(&'a self, id: &'a str) -> &'a str {
        match self.languages.iter().find(|l| l.id == id) {
            Some(l) if !l.name.is_empty() => &l.name,
            _ if id == "plaintext" => "Plain Text",
            _ => id,
        }
    }

    pub fn scope_of(&self, lang: &str) -> Option<&str> {
        self.scopes.get(lang).map(|s| s.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(join("builtin:/a/themes", "./../x.json"), "builtin:/a/x.json");
        assert_eq!(parent("a/b/c"), "a/b");
    }

    #[test]
    fn uninstalled() {
        let d = std::env::temp_dir().join(format!("code-studio-ext-{}", std::process::id()));
        for f in ["a.b-1.0.0", "a.b-1.2.0", "c.d-1.0.0", "e.f-2.0.0"] {
            std::fs::create_dir_all(d.join(f)).unwrap();
        }
        let ids = || folders(&d).into_iter().map(|f| f.0 + " " + &f.1).collect::<Vec<_>>();
        assert_eq!(ids(), ["a.b 1.2.0", "c.d 1.0.0", "e.f 2.0.0"]);
        std::fs::write(d.join(".obsolete"), "{\"c.d-1.0.0\": true}").unwrap();
        std::fs::write(d.join("extensions.json"), "[{\"relativeLocation\": \"a.b-1.2.0\"}, {\"relativeLocation\": \"c.d-1.0.0\"}]").unwrap();
        assert_eq!(ids(), ["a.b 1.2.0"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn one_grammar_for_many_languages() {
        let d = std::env::temp_dir().join(format!("code-studio-share-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a.b-1.0.0")).unwrap();
        std::fs::write(d.join("a.b-1.0.0/package.json"), r#"{"name":"b","publisher":"a","version":"1.0.0","contributes":{"grammars":[{"language":"latex","scopeName":"text.x","path":"x.json"},{"language":"other","scopeName":"text.x","path":"x.json"}]}}"#).unwrap();
        let i = Index::load(&d, &d.join("cache"), false);
        assert_eq!((i.scope_of("latex"), i.scope_of("other")), (Some("text.x"), Some("text.x")));
        assert_eq!(i.scope_of("rust"), Some("source.rust"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn languages() {
        let none = Path::new("does-not-exist");
        let i = Index::load(none, &none.join("x"), false);
        for (file, lang) in [("a.rs", "rust"), ("main.cpp", "cpp"), ("Dockerfile", "dockerfile"), ("x.py", "python"), ("a.json", "json"), ("t.tsx", "typescriptreact"), ("n", "plaintext")] {
            assert_eq!(i.language_of(file, "", &Value::Null), lang, "{file}");
        }
        assert_eq!(i.language_of("run", "#!/bin/bash", &Value::Null), "shellscript");
        assert!(i.themes.iter().any(|t| t.label.contains("Dark Modern")), "{:?}", i.themes.iter().map(|t| &t.label).collect::<Vec<_>>());
    }
}
