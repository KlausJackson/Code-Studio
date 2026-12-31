//! The project manager: every Git project on this computer, to switch between them with one click.

use crate::{
    app::*,
    bg,
    gfx::{Family, Gfx, Rect, rect},
    github,
    theme::{BOLD, with_alpha},
    win,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tag {
    #[default]
    All,
    Public,
    Private,
    /// Without any copy elsewhere.
    Local,
}

#[derive(Clone, Default)]
pub struct Project {
    pub path: PathBuf,
    pub branch: String,
    /// The address its first remote has.
    pub remote: Option<String>,
    /// `owner/name` on GitHub, in small letters.
    pub github: Option<String>,
    pub git: bool,
}

#[derive(Default)]
pub struct Projects {
    pub list: Vec<Project>,
    pub pinned: Vec<PathBuf>,
    pub hidden: Vec<PathBuf>,
    /// What GitHub said: is it private?
    pub private: HashMap<String, bool>,
    /// When GitHub was asked last, in seconds since 1970. 0: never.
    asked: u64,
    pub tag: Tag,
    pub busy: bool,
    /// GitHub is being asked.
    pub asking: bool,
    pub note: String,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Folders with a repository in `d` or up to `depth` folders below it.
pub fn repos(d: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    if d.join(".git").exists() {
        return out.push(d.into());
    }
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let n = e.file_name();
        if depth > 0 && e.file_type().is_ok_and(|t| t.is_dir()) && n != "node_modules" && n != "target" && !n.to_string_lossy().starts_with('.') {
            repos(&e.path(), depth - 1, out);
        }
    }
}

/// Whether a folder without Git has what the main folder of a project has.
fn looks_like_project(d: &Path) -> bool {
    [".gitignore", "README.md", "Cargo.toml", "package.json", "pyproject.toml", "requirements.txt", "main.py", "CMakeLists.txt", "go.mod", "pom.xml", "build.gradle", "build.gradle.kts", "pubspec.yaml"].iter().any(|f| d.join(f).is_file())
}

/// The projects in a folder the user chose: repositories, and folders right in it that have no Git yet.
/// One without any of them is a project itself.
fn chosen(d: &Path, out: &mut Vec<PathBuf>) {
    let before = out.len();
    repos(d, 3, out);
    if !d.join(".git").exists() && !looks_like_project(d) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.') && looks_like_project(&p) && !out[before..].iter().any(|r| r.starts_with(&p)) {
                out.push(p);
            }
        }
    }
    if out.len() == before && d.is_dir() {
        out.push(d.into());
    }
}

/// The address of `origin`, or else of the first remote, in the text of a repository's `config`.
fn remote(config: &str) -> Option<String> {
    let (mut section, mut first) = (None, None);
    for l in config.lines().map(str::trim) {
        if l.starts_with('[') {
            section = l.strip_prefix("[remote \"").and_then(|r| r.strip_suffix("\"]"));
        } else if let (Some(name), Some((key, url))) = (section, l.split_once('='))
            && key.trim() == "url"
        {
            if name == "origin" {
                return Some(url.trim().into());
            }
            first.get_or_insert(url.trim().to_string());
        }
    }
    first
}

/// `owner/name` of an address on GitHub.
pub fn on_github(url: &str) -> Option<String> {
    let rest = url.split_once("github.com").filter(|(before, _)| before.is_empty() || before.ends_with(['/', '@'])).map(|r| r.1)?;
    let rest = rest.strip_prefix([':', '/'])?.trim_end_matches('/');
    let name = rest.strip_suffix(".git").unwrap_or(rest).to_lowercase();
    let good = |s: &str| !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    let (a, b) = name.split_once('/')?;
    (good(a) && good(b)).then_some(name)
}

/// Reads the few files that say it, so that no program has to run for each project.
fn read(path: PathBuf) -> Project {
    let text = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut git = path.join(".git");
    // Submodules and additional work trees point elsewhere.
    if git.is_file()
        && let Some(to) = text(git.clone()).trim().strip_prefix("gitdir:")
    {
        git = path.join(to.trim());
    }
    let common = text(git.join("commondir"));
    let config = if common.is_empty() { git.join("config") } else { git.join(common.trim()).join("config") };
    let head = text(git.join("HEAD"));
    let head = head.trim();
    let branch = head.strip_prefix("ref: refs/heads/").map_or_else(|| head.chars().take(7).collect(), Into::into);
    let remote = remote(&text(config));
    Project { github: remote.as_deref().and_then(on_github), git: git.exists(), remote, branch, path }
}

impl Projects {
    fn is(&self, p: &Project, tag: Tag) -> bool {
        let private = p.github.as_ref().and_then(|g| self.private.get(g));
        match tag {
            Tag::All => true,
            Tag::Public => private == Some(&false),
            Tag::Private => private == Some(&true),
            Tag::Local => p.remote.is_none(),
        }
    }
}

fn has(list: &[PathBuf], p: &Path) -> bool {
    list.iter().any(|x| crate::lsp::same_path(x, p))
}

impl App {
    fn projects_file(&self) -> PathBuf {
        self.data.join("projects.json")
    }

    /// Finds the projects on this computer again. GitHub is asked by itself only the very first time, and its answer kept.
    pub fn load_projects(&mut self) {
        if self.manager.busy {
            return;
        }
        let v: Value = std::fs::read(self.projects_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let paths = |v: &Value| v.as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(PathBuf::from).collect::<Vec<_>>();
        (self.manager.pinned, self.manager.hidden) = (paths(&v["pinned"]), paths(&v["hidden"]));
        self.manager.private = v["private"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_bool()?))).collect();
        self.manager.asked = v["asked"].as_u64().unwrap_or(0);
        let mut near: Vec<PathBuf> = self.manager.pinned.clone();
        let pinned = near.len();
        near.extend(self.folders.iter().chain(&self.recent).cloned());
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let set = |k: &str| self.settings.trusted(k).as_array().map(|a| a.iter().filter_map(|b| b.as_str()).map(|b| PathBuf::from(b.replace("$home", &home))).collect::<Vec<_>>());
        let base = set("codeStudio.projectFolders").or_else(|| set("projectManager.git.baseFolders")).unwrap_or_default();
        self.manager.busy = true;
        self.redraw();
        bg::run(
            move || {
                let mut found = vec![];
                // Without a folder to look in: beside the projects that were open before.
                let beside = near.iter().filter(|p| p.join(".git").exists()).filter_map(|p| p.parent()).filter(|p| p.parent().is_some()).map(Into::into);
                let base: HashSet<PathBuf> = if base.is_empty() { beside.collect() } else { base.into_iter().collect() };
                found.extend(near.into_iter().enumerate().filter(|(i, p)| p.join(".git").exists() || *i < pinned && p.is_dir()).map(|(_, p)| p));
                base.iter().for_each(|b| chosen(b, &mut found));
                let mut seen = HashSet::new();
                found.retain(|p| seen.insert(path_key(p)));
                found.into_iter().map(read).collect::<Vec<_>>()
            },
            move |app, list| {
                app.manager.list = list;
                app.manager.busy = false;
                app.sort_projects();
                app.redraw();
                if app.manager.asked == 0 {
                    app.ask_visibility();
                }
            },
        );
    }

    fn sort_projects(&mut self) {
        let m = &mut self.manager;
        let pinned = m.pinned.clone();
        m.list.sort_by_cached_key(|p| (!has(&pinned, &p.path), natural(&file_name(&p.path).to_lowercase()), p.path.clone()));
    }

    /// Asks GitHub, with one request, which projects are public.
    pub fn ask_visibility(&mut self) {
        let m = &mut self.manager;
        let names: HashSet<String> = m.list.iter().filter_map(|p| p.github.clone()).collect();
        if m.asking || names.is_empty() {
            return;
        }
        (m.asking, m.note) = (true, String::new());
        // Kept even if there is no answer, so that only the button asks again.
        m.asked = now();
        self.save_projects();
        self.redraw();
        let names: Vec<String> = names.into_iter().collect();
        bg::run(
            move || github::visibility(&names),
            |app, r| {
                app.manager.asking = false;
                match r {
                    Ok(l) => {
                        app.manager.private.extend(l);
                        app.save_projects();
                    }
                    Err(e) => {
                        let why = e.lines().next().unwrap_or("").to_string();
                        let why = if ["dial tcp", "connect", "timeout", "lookup"].iter().any(|w| why.contains(w)) { "No connection to GitHub" } else { &why };
                        app.manager.note = format!("{why}. The public and private marks are those from before. The GitHub button above asks again.");
                    }
                }
                app.redraw();
            },
        );
    }

    pub fn save_projects(&mut self) {
        let show = |l: &[PathBuf]| l.iter().map(|p| bg::show(p)).collect::<Vec<_>>();
        let m = &self.manager;
        let v = json!({"pinned": show(&m.pinned), "hidden": show(&m.hidden), "private": m.private, "asked": m.asked});
        if let Err(e) = std::fs::write(self.projects_file(), format!("{v:#}")) {
            self.note(&format!("The list of projects was not saved: {e}"));
        }
    }

    fn pin_project(&mut self, p: &Path) {
        if has(&self.manager.pinned, p) { self.manager.pinned.retain(|x| !crate::lsp::same_path(x, p)) } else { self.manager.pinned.push(p.into()) }
        self.sort_projects();
        self.save_projects();
        self.redraw();
    }

    pub fn open_in_new_window(&mut self, p: Option<&Path>) {
        let Ok(e) = std::env::current_exe() else { return };
        if let Err(e) = std::process::Command::new(e).arg("--new-window").args(p).spawn() {
            self.note(&format!("No new window: {e}"));
        }
    }

    /// Takes a project out of what was opened lately. Its files stay.
    pub fn forget_recent(&mut self, p: &Path) {
        self.recent.retain(|x| !crate::lsp::same_path(x, p));
        self.later(Later::Session, 200);
        self.redraw();
    }

    /// Those without a copy elsewhere, which can go to GitHub.
    pub fn local_projects(&self) -> Vec<PathBuf> {
        let m = &self.manager;
        m.list.iter().filter(|p| m.is(p, Tag::Local) && !has(&m.hidden, &p.path)).map(|p| p.path.clone()).collect()
    }

    /// What can be done with a project on GitHub: the words and the action.
    fn github_action(&self, p: &Project) -> Option<(&'static str, Run)> {
        if p.remote.is_none() {
            let d = p.path.clone();
            return Some(("Put on GitHub…", Rc::new(move |app| app.put_on_github(d.clone()))));
        }
        let g = p.github.clone()?;
        let private = *self.manager.private.get(&g)?;
        Some((if private { "Make Public on GitHub…" } else { "Make Private on GitHub…" }, Rc::new(move |app| app.flip_visibility(g.clone()))))
    }

    fn project_menu(&mut self, p: Project) {
        let item = |label: &str, f: Box<dyn Fn(&mut App)>| MenuItem { label: label.into(), key: String::new(), run: Some(f.into()) };
        let line = || MenuItem { label: String::new(), key: String::new(), run: None };
        let at = || p.path.clone();
        let (a, b, c, d, e, f, h, r) = (at(), at(), at(), at(), at(), at(), at(), at());
        let pinned = has(&self.manager.pinned, &p.path);
        let mut m = vec![
            item("Open in This Window", Box::new(move |app| app.open_folder(vec![a.clone()], None))),
            item("Open in New Window", Box::new(move |app| app.open_in_new_window(Some(&b)))),
            line(),
            item(if pinned { "Unpin" } else { "Pin to the Top" }, Box::new(move |app| app.pin_project(&c))),
            line(),
            item("Read Its README", Box::new(move |app| app.open_readme(&r))),
            item("Open in Terminal", Box::new(move |app| app.new_terminal(Some(d.clone())))),
            item("Reveal in File Explorer", Box::new(move |_| win::reveal(&e))),
            item("Copy Path", Box::new(move |app| app.set_clipboard(&bg::show(&f), false))),
        ];
        if let Some((label, run)) = self.github_action(&p) {
            m.extend([line(), MenuItem { label: label.into(), key: String::new(), run: Some(run) }]);
        }
        if let Some(g) = p.github {
            m.push(item("Open on GitHub", Box::new(move |_| win::open_external(&format!("https://github.com/{g}")))));
        }
        m.push(line());
        m.push(item("Hide from This List", Box::new(move |app| {
            app.manager.hidden.push(h.clone());
            app.save_projects();
            app.note(&format!("{} is hidden here. Its files were not touched", file_name(&h)));
        })));
        if !self.manager.hidden.is_empty() {
            m.push(item("Show Hidden Projects Again", Box::new(|app| {
                app.manager.hidden.clear();
                app.save_projects();
                app.redraw();
            })));
        }
        self.popup(m);
    }

    /// Lets the user choose one more project, or a folder that holds projects.
    pub fn add_project_folder(&mut self) {
        let Some(d) = win::folder_dialog(self.hwnd, "A project, or a folder that holds projects") else { return };
        let set = |k: &str| self.settings.trusted(k).as_array().cloned();
        let mut all = set("codeStudio.projectFolders").or_else(|| set("projectManager.git.baseFolders")).unwrap_or_default();
        if !all.iter().filter_map(|v| v.as_str()).any(|v| crate::lsp::same_path(Path::new(v), &d)) {
            all.push(bg::show(&d).into());
            self.setting("codeStudio.projectFolders", all.into());
        }
        // Nothing may keep it from being seen.
        if has(&self.manager.hidden, &d) {
            self.manager.hidden.retain(|x| !crate::lsp::same_path(x, &d));
            self.save_projects();
        }
        self.manager.tag = Tag::All;
        self.inputs.remove(&Field::Projects);
        self.load_projects();
    }

    /// The projects the box and the tag let through.
    fn projects_shown(&self) -> Vec<Project> {
        let q = self.inputs.get(&Field::Projects).map(|i| i.get().trim().to_lowercase()).unwrap_or_default();
        let m = &self.manager;
        let fits = |p: &&Project| m.is(p, m.tag) && !has(&m.hidden, &p.path) && (q.is_empty() || bg::show(&p.path).to_lowercase().contains(&q) || p.github.as_ref().is_some_and(|g| g.contains(&q)));
        m.list.iter().filter(fits).cloned().collect()
    }

    pub fn open_first_project(&mut self) {
        if let Some(p) = self.projects_shown().into_iter().next() {
            self.open_folder(vec![p.path], None);
        }
    }

    /// Small buttons of which one is on.
    pub fn chips<T: Copy + PartialEq + 'static>(&mut self, g: &mut Gfx, b: Rect, all: &[(String, T)], on: T, f: impl Fn(&mut App, T) + Clone + 'static) {
        let (mut x, mut y) = (b.x, b.y);
        for (text, value) in all {
            let w = g.measure(Family::Ui, 0, self.cfg.small, text) + self.px(18.0);
            if x + w > b.right() && x > b.x {
                (x, y) = (b.x, y + self.px(28.0));
            }
            let c = rect(x, y, w, self.px(24.0));
            let (f, value) = (f.clone(), *value);
            let hot = self.hit(c, "", move |app| f(app, value));
            let (back, fore) = if value == on { (self.color("button.background"), self.color("button.foreground")) } else { (with_alpha(self.color("sideBar.foreground"), if hot { 50 } else { 24 }), self.color("sideBar.foreground")) };
            g.round(c, c.h / 2, back);
            self.small(g, rect(c.x + self.px(9.0), c.y, c.w, c.h), text, fore);
            x += w + self.px(6.0);
        }
    }

    pub fn projects_view(&mut self, g: &mut Gfx, mut r: Rect) {
        let (pad, fore) = (self.px(12.0), self.color("sideBar.foreground"));
        let b = r.cut_top(self.px(30.0));
        self.input(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), Field::Projects, "Filter projects (Enter opens the first)");
        r.cut_top(self.px(8.0));
        let m = &self.manager;
        let count = |t: Tag| m.list.iter().filter(|p| m.is(p, t) && !has(&m.hidden, &p.path)).count();
        let chips = [("All", Tag::All), ("Public", Tag::Public), ("Private", Tag::Private), ("Local", Tag::Local)].map(|(n, t)| (format!("{n} {}", count(t)), t));
        // Two rows of them when the side bar is narrow.
        let need: i32 = chips.iter().map(|c| g.measure(Family::Ui, 0, self.cfg.small, &c.0) + self.px(24.0)).sum();
        let b = r.cut_top(self.px(if need > r.w - 2 * pad { 60.0 } else { 32.0 }));
        let on = self.manager.tag;
        self.chips(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), &chips, on, |app, t| {
            app.manager.tag = t;
            app.scroll.remove(&Area::Projects);
            app.redraw();
        });
        let list = self.projects_shown();
        let note = if self.manager.busy && self.manager.list.is_empty() { "Looking for projects…".into() } else if list.is_empty() && !self.manager.busy { "No project here. The folder button above adds a place to look in.".into() } else if self.manager.asking { "Asking GitHub…".into() } else { self.manager.note.clone() };
        if !note.is_empty() {
            for t in crate::ui::wrap(g, Family::Ui, self.cfg.small, &note, r.w - 2 * pad) {
                let b = r.cut_top(self.px(22.0));
                self.small(g, rect(b.x + pad, b.y, b.w - pad, b.h), &t, with_alpha(fore, 190));
            }
        }
        let row = self.px(50.0);
        let content = list.len() as f32 * row as f32;
        let top = self.area(r, Area::Projects, content);
        let old = g.push_clip(r);
        for (n, p) in list.into_iter().enumerate() {
            let b = rect(r.x, r.y + n as i32 * row - top as i32, r.w, row);
            if b.bottom() < r.y || b.y > r.bottom() {
                continue;
            }
            let here = has(&self.folders, &p.path);
            let pinned = has(&self.manager.pinned, &p.path);
            let (a, q) = (p.path.clone(), p.clone());
            let hot = self.hit(b.and(&r), "", move |app| if !here { app.open_folder(vec![a.clone()], None) });
            self.hit_right(move |app| app.project_menu(q.clone()));
            if here || hot {
                g.fill(b, self.color(if here { "list.inactiveSelectionBackground" } else { "list.hoverBackground" }));
            }
            let (icon, tip) = match (p.github.as_ref().and_then(|g| self.manager.private.get(g)), &p.remote) {
                (Some(true), _) => (0xea75, "private"),
                (Some(false), _) => (0xeb01, "public"),
                (None, Some(_)) => (0xea62, ""),
                (None, None) => (0xea83, if p.git { "local" } else { "local · no Git" }),
            };
            g.icon(Family::Icons, self.cfg.ui * 1.15, rect(b.x + self.px(12.0), b.y, self.px(22.0), row), icon, self.color("icon.foreground"));
            let mut end = b.right() - self.px(14.0);
            if pinned || hot {
                let c = rect(end - self.px(24.0), b.y + self.px(3.0), self.px(24.0), self.px(24.0));
                let a = p.path.clone();
                self.button(g, c.and(&r), if pinned { 0xeba0 } else { 0xeb2b }, if pinned { "Unpin" } else { "Pin to the top" }, fore, move |app| app.pin_project(&a));
                end = c.x - self.px(6.0);
            }
            if hot {
                let c = rect(end - self.px(24.0), b.y + self.px(3.0), self.px(24.0), self.px(24.0));
                let d = p.path.clone();
                self.button(g, c.and(&r), 0xeaa4, "Read its README", fore, move |app| app.open_readme(&d));
                end = c.x - self.px(6.0);
            }
            // Public or private is only in the menu, where nobody presses it by accident.
            if hot && p.remote.is_none() {
                let c = rect(end - self.px(24.0), b.y + self.px(3.0), self.px(24.0), self.px(24.0));
                let d = p.path.clone();
                self.button(g, c.and(&r), 0xeac3, "Put on GitHub…", fore, move |app| app.put_on_github(d.clone()));
                end = c.x - self.px(6.0);
            }
            let x = b.x + self.px(42.0);
            g.text_in(Family::Ui, if here { BOLD } else { 0 }, self.cfg.ui, rect(x, b.y + self.px(4.0), end - x, self.px(22.0)), &file_name(&p.path), fore);
            let place = p.path.parent().map(bg::show).unwrap_or_default();
            let detail = [tip, &p.branch, &place].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
            self.small(g, rect(x, b.y + self.px(25.0), b.right() - x - self.px(14.0), self.px(20.0)), &detail, with_alpha(fore, 150));
        }
        g.set_clip(old);
        self.bar(g, r, Area::Projects, top, content);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes() {
        let c = "[core]\n\tbare = false\n[remote \"up\"]\n\turl = https://x.org/a.git\n[remote \"origin\"]\n\tfetch = +refs\n\turl = git@github.com:Me/My.App.git\n[branch \"main\"]\n\tremote = origin\n";
        assert_eq!(remote(c).as_deref(), Some("git@github.com:Me/My.App.git"));
        assert_eq!(remote(&c.replace("origin", "other")).as_deref(), Some("https://x.org/a.git"));
        assert_eq!(remote("[core]\n"), None);
        for u in ["git@github.com:Me/My.App.git", "https://github.com/me/my.app", "https://me@github.com/me/my.app.git/", "ssh://git@github.com/Me/My.App.git"] {
            assert_eq!(on_github(u).as_deref(), Some("me/my.app"), "{u}");
        }
        for u in ["https://gitlab.com/a/b", "https://notgithub.com/a/b", "https://github.com/a", "https://github.com/a/b?x=1", "https://github.com/a/../b", "https://github.com/a/.."] {
            assert_eq!(on_github(u), None, "{u}");
        }
    }

    #[test]
    fn reads_a_repository() {
        let d = std::env::temp_dir().join(format!("cs-projects-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a/b/.git")).unwrap();
        std::fs::create_dir_all(d.join("node_modules/x/.git")).unwrap();
        std::fs::write(d.join("a/b/.git/HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        std::fs::write(d.join("a/b/.git/config"), "[remote \"origin\"]\nurl = https://github.com/o/n\n").unwrap();
        let mut l = vec![];
        repos(&d, 3, &mut l);
        assert_eq!(l, [d.join("a").join("b")]);
        // A chosen folder: what is in it, or itself when it has no repository.
        std::fs::create_dir_all(d.join("plain/src")).unwrap();
        let mut c = vec![];
        ["a", "plain", "gone"].iter().for_each(|n| chosen(&d.join(n), &mut c));
        assert_eq!(c, [d.join("a").join("b"), d.join("plain")]);
        assert_eq!([read(c.remove(0)).git, read(c.remove(0)).git], [true, false]);
        let p = read(l.remove(0));
        assert_eq!((p.branch.as_str(), p.github.as_deref()), ("feature/x", Some("o/n")));
        // Folders beside repositories: only those that look like a project.
        std::fs::write(d.join("plain/README.md"), "x").unwrap();
        c.clear();
        chosen(&d, &mut c);
        assert_eq!(c, [d.join("a").join("b"), d.join("plain")]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
