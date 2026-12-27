//! Things made for a whole project: its structure as Markdown, a .gitignore, and what runs before its files.

use crate::{
    app::*,
    bg, search, tools,
    view::View,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// What a .gitignore starts with: what the common languages and tools leave behind.
const GITIGNORE: &str = include_str!("../assets/gitignore.txt");

/// Left out of a structure when the settings say nothing else.
pub const LEFT_OUT: &[&str] = &["node_modules", "target", "dist", "build", "__pycache__", ".venv", "venv", ".idea", ".vs", ".vscode", ".gradle", ".dart_tool", "*.pyc"];

/// More rows than anybody reads.
const MOST: usize = 5000;

#[derive(Default)]
struct Node {
    /// Folders first, then names as people sort them.
    below: BTreeMap<(bool, Vec<(u64, String)>, String), Node>,
}

fn draw(n: &Node, before: &str, out: &mut String) {
    for (i, ((file, _, name), sub)) in n.below.iter().enumerate() {
        let last = i + 1 == n.below.len();
        *out += &format!("{before}{}{name}{}\n", if last { "└── " } else { "├── " }, if *file { "" } else { "/" });
        draw(sub, &format!("{before}{}", if last { "    " } else { "│   " }), out);
    }
}

/// The tree of a folder, without what `skip` and, if asked, the .gitignore files name.
fn structure(root: &Path, skip: &[String], gitignore: bool) -> String {
    let mut top = Node::default();
    let mut count = 0;
    if let Some(mut w) = search::walker(&[root.to_path_buf()], &search::globs(&skip.join(","))) {
        w.git_ignore(gitignore).git_exclude(gitignore).git_global(gitignore).ignore(gitignore);
        for e in w.build().flatten() {
            let Ok(rel) = e.path().strip_prefix(root) else { continue };
            if rel.as_os_str().is_empty() {
                continue;
            }
            count += 1;
            if count > MOST {
                break;
            }
            let file = !e.file_type().is_some_and(|t| t.is_dir());
            let parts: Vec<String> = rel.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            let mut at = &mut top;
            for (i, p) in parts.iter().enumerate() {
                let key = (file && i + 1 == parts.len(), natural(&p.to_lowercase()), p.clone());
                at = at.below.entry(key).or_default();
            }
        }
    }
    let mut out = format!("{}/\n", file_name(root));
    draw(&top, "", &mut out);
    if count > MOST {
        out += &format!("… only the first {MOST} entries\n");
    }
    out
}

/// Adds the lines of `new` that `old` does not have yet, and the headings that still have lines.
fn merged(old: &str, new: &str) -> String {
    let has: std::collections::HashSet<&str> = old.lines().map(|l| l.trim().trim_end_matches('/')).collect();
    let mut add = vec![];
    for block in new.split("\n\n") {
        let (heads, lines): (Vec<&str>, Vec<&str>) = block.lines().partition(|l| l.starts_with('#'));
        let lines: Vec<&str> = lines.into_iter().filter(|l| !l.trim().is_empty() && !has.contains(l.trim().trim_end_matches('/'))).collect();
        // An exception alone would say nothing.
        if lines.iter().any(|l| !l.starts_with('!')) {
            add.push(heads.into_iter().chain(lines).collect::<Vec<_>>().join("\n"));
        }
    }
    if add.is_empty() {
        return old.into();
    }
    let gap = if old.trim().is_empty() { "" } else { "\n\n" };
    format!("{}{gap}{}\n", old.trim_end(), add.join("\n\n"))
}

/// A name as a pattern that means only itself.
fn literal(rel: &str) -> String {
    rel.chars().flat_map(|c| if "*?[]\\".contains(c) { vec!['\\', c] } else { vec![c] }).collect()
}

impl App {
    /// Opens the structure of the project as a new Markdown text, and copies it.
    pub fn make_structure(&mut self, of: Option<PathBuf>) {
        // A folder shows itself, a file the project it is in.
        let root = match of {
            Some(p) if p.is_dir() => Some(p),
            Some(p) => self.folders.iter().filter(|f| p.starts_with(f)).max_by_key(|f| f.components().count()).cloned().or(p.parent().map(Into::into)),
            None => self.folders.first().cloned(),
        };
        let Some(root) = root else { return self.note("Open a folder first") };
        let (skip, git) = (self.structure_skips(), self.settings.bool("codeStudio.structureUsesGitignore", true));
        bg::run(
            move || format!("```\n{}```\n", structure(&root, &skip, git)),
            |app, text| {
                app.new_file();
                let Some(Body::Text(View { doc, .. })) = app.tab().map(|t| &t.body) else { return };
                let id = *doc;
                if let Some(d) = app.docs.get_mut(&id) {
                    d.set_language("markdown", &mut app.reg, &app.index);
                }
                app.edit_doc(id, vec![(0..0, text.clone())]);
                app.set_clipboard(&text, false);
                app.note("The structure is also in the clipboard");
            },
        );
    }

    fn structure_skips(&self) -> Vec<String> {
        match self.settings.get("codeStudio.structureIgnore").as_array() {
            Some(l) => l.iter().filter_map(|v| v.as_str()).map(Into::into).collect(),
            None => LEFT_OUT.iter().map(|s| s.to_string()).collect(),
        }
    }

    pub fn ask_structure_skips(&mut self) {
        let now = self.structure_skips().join(", ");
        self.ask_text("Files and folders to leave out of a structure, with commas between them", &now, |app, t| {
            let l: Vec<&str> = t.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            app.setting("codeStudio.structureIgnore", json!(l));
            app.note("Saved. What .gitignore names is left out too (codeStudio.structureUsesGitignore)");
        });
    }

    /// Writes a .gitignore for the common languages, or adds what is missing in the one that is there.
    pub fn add_gitignore(&mut self, dir: &Path) {
        self.write_gitignore(&dir.join(".gitignore"), |old| merged(old, GITIGNORE), "Everything common is in .gitignore already");
    }

    /// Adds one file or folder to the .gitignore of its repository.
    pub fn ignore_file(&mut self, p: &Path) {
        let root = p.ancestors().skip(1).find(|a| a.join(".git").exists()).map(Path::to_path_buf);
        let Some(root) = root.or(self.folders.iter().find(|f| p.starts_with(f)).cloned()) else { return };
        let Ok(rel) = p.strip_prefix(&root) else { return };
        let line = format!("/{}{}", literal(&rel.to_string_lossy().replace('\\', "/")), if p.is_dir() { "/" } else { "" });
        self.write_gitignore(&root.join(".gitignore"), |old| merged(old, &line), "It is in .gitignore already");
        let tracked = self.in_repo(p).is_some_and(|(r, rel)| crate::git::git(&r, &["ls-files", "--", &rel]).is_ok_and(|o| !o.trim().is_empty()));
        if tracked {
            self.note("Git already tracks this, so it keeps showing its changes until it is removed with “git rm --cached”");
        }
    }

    fn write_gitignore(&mut self, file: &Path, new: impl Fn(&str) -> String, same: &str) {
        if self.docs.values().any(|d| d.dirty() && d.path.as_ref().is_some_and(|p| crate::lsp::same_path(p, file))) {
            return self.note("Save .gitignore first");
        }
        let old = match std::fs::read_to_string(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return self.note(&format!(".gitignore: {e}")),
            Ok(t) => t,
        };
        let crlf = old.contains("\r\n");
        let text = new(&old.replace("\r\n", "\n"));
        if text == old.replace("\r\n", "\n") {
            self.note(same);
        } else if let Err(e) = std::fs::write(file, if crlf { text.replace('\n', "\r\n") } else { text }) {
            return self.note(&format!(".gitignore: {e}"));
        }
        self.reload_from_disk();
        self.open(file);
        self.refresh_tree();
        self.later(Later::Git, 100);
    }

    // --- what runs, for each language ---

    /// The languages, those that can run first, each with what happens when it runs.
    pub fn pick_run_language(&mut self) {
        let here = self.doc().map(|d| d.lang.clone()).unwrap_or_default();
        let set = self.settings.trusted("codeStudio.run").clone();
        let mut items: Vec<(u8, Item)> = self
            .index
            .languages
            .iter()
            .filter_map(|l| {
                let own = !set[&l.id].is_null();
                let can = tools::can_run(&l.id, &self.settings);
                let rank = if l.id == here { 0 } else if own { 1 } else if can { 2 } else { return None };
                let before = set[&l.id]["before"].as_str().unwrap_or("");
                let command = set[&l.id]["command"].as_str().unwrap_or(if can { "standard command" } else { "no command yet" });
                let detail = if before.is_empty() { command.to_string() } else { format!("{before}  →  {command}") };
                Some((rank, Item::new(&l.name, detail, 0xeac4).data(&l.id)))
            })
            .collect();
        items.sort_by_key(|(r, i)| (*r, i.label.to_lowercase()));
        items.dedup_by(|a, b| a.1.data == b.1.data);
        self.pick("What to run for files of which language?", items.into_iter().map(|i| i.1).collect(), |app, i| app.pick_run_part(&i.data));
    }

    fn pick_run_part(&mut self, lang: &str) {
        let (lang, name) = (lang.to_string(), self.index.language_name(lang).to_string());
        let set = self.settings.trusted("codeStudio.run")[&lang].clone();
        let get = |k: &str| set[k].as_str().unwrap_or("").to_string();
        let (before, command) = (get("before"), get("command"));
        let or = |s: &str, none: &str| if s.is_empty() { none.to_string() } else { s.to_string() };
        let mut items = vec![
            Item::new("First Run…", or(&before, "nothing. For example: activate base"), 0xeb2c).data("before"),
            Item::new("Command for the File…", or(&command, "the standard one"), 0xeac4).data("command"),
        ];
        if !before.is_empty() {
            items.push(Item::new("Run Nothing First", "", 0xea76).data("-before"));
        }
        if !command.is_empty() {
            items.push(Item::new("Back to the Standard Command", "", 0xeae2).data("-command"));
        }
        self.pick(&format!("Running {name} files"), items, move |app, i| {
            let l = lang.clone();
            match i.data.as_str() {
                "before" => app.ask_text(&format!("Commands before each {name} file, with && between them"), &before, move |app, t| app.set_run(&l, "before", t)),
                "command" => {
                    let start = if command.is_empty() { tools::standard(&l).unwrap_or_default() } else { command.clone() };
                    app.ask_text("Command. $fileName, $fullFileName, $fileNameWithoutExt, $dir and $workspaceRoot are filled in", &start, move |app, t| app.set_run(&l, "command", t));
                }
                other => app.set_run(&l, other.trim_start_matches('-'), ""),
            }
        });
    }

    fn set_run(&mut self, lang: &str, key: &str, text: &str) {
        let mut all = self.settings.trusted("codeStudio.run").clone();
        if !all.is_object() {
            all = json!({});
        }
        if !all[lang].is_object() {
            all[lang] = json!({});
        }
        all[lang][key] = if text.trim().is_empty() { Value::Null } else { text.trim().into() };
        if let Some(o) = all[lang].as_object_mut() {
            o.retain(|_, v| !v.is_null());
        }
        if let Some(o) = all.as_object_mut() {
            o.retain(|_, v| v.as_object().is_none_or(|v| !v.is_empty()));
        }
        self.setting("codeStudio.run", all);
        // Shows what it is now.
        self.pick_run_part(lang);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structures() {
        let d = std::env::temp_dir().join(format!("code-studio-structure-{}", std::process::id()));
        for f in ["src/b10.rs", "src/b2.rs", "target/x/y.o", "docs/secret.md", "README.md", "a.log"] {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), "").unwrap();
        }
        std::fs::write(d.join(".gitignore"), "*.log\n").unwrap();
        let t = structure(&d, &["target".into(), "docs/secret.md".into()], true);
        let all = structure(&d, &[], false);
        std::fs::remove_dir_all(&d).unwrap();
        let body = t.split_once('\n').unwrap().1;
        assert_eq!(body, "├── docs/\n├── src/\n│   ├── b2.rs\n│   └── b10.rs\n├── .gitignore\n└── README.md\n");
        assert!(all.contains("a.log") && all.contains("y.o"));
    }

    #[test]
    fn gitignore_adds_only_what_is_missing() {
        assert_eq!(merged("", "# A\nx/\ny\n"), "# A\nx/\ny\n");
        assert_eq!(merged("x\n", "# A\nx/\ny\n\n# B\nx\n"), "x\n\n# A\ny\n");
        let once = merged("", GITIGNORE);
        assert_eq!(merged(&once, GITIGNORE), once);
        assert_eq!(literal("a[1].txt"), "a\\[1\\].txt");
    }
}
