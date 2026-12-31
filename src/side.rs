//! The views of the side bar and of the panel at the bottom.

use crate::{
    app::*,
    bg,
    doc::Severity,
    gfx::{Family, Gfx, Rect, rect},
    git, pio, search,
    theme::{BOLD, ITALIC, over, with_alpha},
    ui::CLEAR,
    win,
};
use alacritty_terminal::{
    grid::Dimensions,
    index::Point,
    term::cell::Flags,
    vte::ansi::{Color as TermColor, CursorShape, NamedColor},
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

const ANSI: [&str; 16] = [
    "terminal.ansiBlack",
    "terminal.ansiRed",
    "terminal.ansiGreen",
    "terminal.ansiYellow",
    "terminal.ansiBlue",
    "terminal.ansiMagenta",
    "terminal.ansiCyan",
    "terminal.ansiWhite",
    "terminal.ansiBrightBlack",
    "terminal.ansiBrightRed",
    "terminal.ansiBrightGreen",
    "terminal.ansiBrightYellow",
    "terminal.ansiBrightBlue",
    "terminal.ansiBrightMagenta",
    "terminal.ansiBrightCyan",
    "terminal.ansiBrightWhite",
];

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Conflicts,
    Staged,
    Changes,
}

#[derive(Clone, Copy)]
enum GitRow {
    Repo(usize),
    Head(Part),
    /// A group of changes, by its place in the list of groups.
    Group(usize),
    File(Part, usize),
}

#[derive(Clone, Copy)]
enum LogRow {
    Commit(usize),
    /// A file of a commit.
    File(usize, usize),
}

fn entry(label: &str, key: &str, f: impl Fn(&mut App) + 'static) -> MenuItem {
    MenuItem { label: label.into(), key: key.into(), run: Some(Rc::new(f)) }
}

fn line() -> MenuItem {
    MenuItem { label: String::new(), key: String::new(), run: None }
}

impl App {
    fn row_h(&self) -> i32 {
        self.px(26.0)
    }

    pub fn side_bar(&mut self, g: &mut Gfx, mut r: Rect, s: Side) {
        let mut head = r.cut_top(self.px(38.0));
        let fore = self.color("sideBarTitle.foreground");
        let icon = self.color("icon.foreground");
        head.cut_right(self.px(6.0));
        let bw = self.px(30.0);
        let title = match s {
            Side::Files => "Explorer",
            Side::Search => "Search",
            Side::Git => "Source Control",
            Side::Pio => "PlatformIO",
            Side::Agents => "AI Agents",
            Side::Extensions => "Extensions",
            Side::Projects => "Project Manager",
            Side::Media => "Pictures and Videos",
        };
        match s {
            Side::Files if !self.folders.is_empty() => {
                self.button(g, head.cut_right(bw), 0xeaa4, "README of this project", icon, |app| app.run("codeStudio.openReadme"));
                self.button(g, head.cut_right(bw), 0xeac5, "Collapse all", icon, |app| {
                    app.files.open.clear();
                    app.files.open.extend(app.folders.iter().cloned());
                    app.refresh_tree();
                });
                self.button(g, head.cut_right(bw), 0xeb37, "Refresh", icon, |app| app.refresh_tree());
                self.button(g, head.cut_right(bw), 0xea80, "New folder", icon, |app| app.start_name(None, true));
                self.button(g, head.cut_right(bw), 0xea7f, "New file", icon, |app| app.start_name(None, false));
            }
            Side::Git => {
                self.button(g, head.cut_right(bw), 0xea7c, "More", icon, |app| {
                    let ids = ["git.pull", "git.push", "git.fetch", "git.sync", "-", "git.checkout", "git.branch", "git.merge", "git.deleteBranch", "git.mergeAbort", "-", "git.stash", "git.stashPop", "-", "git.undoCommit", "git.amend", "-", "git.fileHistory", "-", "git.clone", "github.publish", "github.signIn"];
                    let m = ids.iter().map(|i| if *i == "-" { line() } else { app.menu_cmd(i) }).collect();
                    app.popup(m);
                });
                self.button(g, head.cut_right(bw), 0xeb37, "Refresh", icon, |app| app.git_refresh());
                self.button(g, head.cut_right(bw), 0xeb97, "Group the changes", icon, |app| {
                    let all = [("Don't Group", git::Grouping::None), ("Group by Folder", git::Grouping::Folder), ("Group by Kind (Added, Modified, Deleted)", git::Grouping::Kind)];
                    let m = all.into_iter().map(|(label, by)| entry(&format!("{}{label}", if app.git_by == by { "✓  " } else { "     " }), "", move |app| {
                        app.git_by = by;
                        app.git_closed.clear();
                        app.later(Later::Session, 500);
                    }));
                    let m = m.collect();
                    app.popup(m);
                });
                let off = if self.git_locked { Some("Git is at work") } else { self.nothing_to_commit().then_some("Nothing to commit") };
                let b = head.cut_right(bw);
                if let Some(why) = off {
                    self.hit(b, why, |_| ());
                    g.icon(Family::Icons, self.cfg.ui * 1.12, b, 0xeab2, with_alpha(icon, 90));
                } else {
                    self.button(g, b, 0xeab2, "Commit (Ctrl+Enter)", icon, |app| app.commit());
                }
            }
            Side::Search => {
                self.button(g, head.cut_right(bw), 0xeabf, "Clear", icon, |app| {
                    for f in [Field::Search, Field::Include, Field::Exclude, Field::SearchReplace] {
                        app.inputs.remove(&f);
                    }
                    app.search_now();
                });
                self.button(g, head.cut_right(bw), 0xeb37, "Search again", icon, |app| app.search_now());
            }
            Side::Projects => {
                self.button(g, head.cut_right(bw), 0xeb37, "Look again on this computer", icon, |app| app.load_projects());
                self.button(g, head.cut_right(bw), 0xea84, "Ask GitHub again what is public and private", icon, |app| app.ask_visibility());
                self.button(g, head.cut_right(bw), 0xea80, "Add a project, or a folder that holds projects", icon, |app| app.add_project_folder());
                self.button(g, head.cut_right(bw), 0xeb3e, "Clone Repository…", icon, |app| app.run("git.clone"));
                self.button(g, head.cut_right(bw), 0xeac3, "Put projects on GitHub…", icon, |app| app.put_many_on_github());
            }
            Side::Media => self.button(g, head.cut_right(bw), 0xeb37, "Look again", icon, |app| app.load_media()),
            Side::Agents => self.button(g, head.cut_right(bw), 0xeb37, "Look again", icon, |app| app.find_agents()),
            Side::Extensions => self.button(g, head.cut_right(bw), 0xeb29, "Install from VSIX…", icon, |app| app.run("workbench.extensions.action.installVSIX")),
            _ => {}
        }
        head.cut_left(self.px(20.0));
        self.small(g, head, title, fore);
        match s {
            Side::Files if self.folders.is_empty() => self.explorer(g, r),
            Side::Files => {
                let open = self.timeline.open;
                let h = if open { self.px(self.timeline_h as f32).min(r.h - self.px(120.0)).max(self.px(80.0)) } else { self.px(30.0) };
                let below = r.cut_bottom(h);
                self.explorer(g, r);
                self.timeline_view(g, below);
                if open {
                    self.splitter(rect(below.x, below.y - self.px(3.0), below.w, self.px(6.0)), win::Cursor::UpDown, || Drag::TimelineHeight);
                }
            }
            Side::Search => self.search_view(g, r),
            Side::Git => self.git_view(g, r),
            Side::Pio => self.tall(g, r, Area::Pio, Self::pio_view),
            Side::Agents => self.tall(g, r, Area::Agents, Self::agents_view),
            Side::Extensions => self.extensions_view(g, r),
            Side::Projects => self.projects_view(g, r),
            Side::Media => self.media_view(g, r),
        }
    }

    // --- explorer ---

    /// Rows as shown: index into the files, or None for the box of a new name.
    fn shown_rows(&self) -> (usize, Option<usize>) {
        let new = self.files.edit.as_ref().filter(|e| e.old.is_none()).map(|e| self.files.rows.iter().position(|r| r.path == e.dir).map_or(0, |i| i + 1));
        (self.files.rows.len() + new.is_some() as usize, new)
    }

    fn row_index(&self, n: usize, new: Option<usize>) -> Option<usize> {
        match new {
            Some(k) if n == k => None,
            Some(k) if n > k => Some(n - 1),
            _ => Some(n),
        }
    }

    pub fn row_at(&self, y: i32) -> Option<Row> {
        let r = self.areas.iter().find(|a| a.1 == Area::Files)?.0;
        let top = self.scroll.get(&Area::Files).copied().unwrap_or(0.0);
        let n = ((y - r.y) as f32 + top) as i32 / self.row_h();
        let rows = &self.files.rows;
        rows.get(n as usize).or(rows.first()).cloned()
    }

    fn explorer(&mut self, g: &mut Gfx, r: Rect) {
        if self.folders.is_empty() {
            return self.no_folder(g, r);
        }
        let row = self.row_h();
        let (count, new) = self.shown_rows();
        let content = count as f32 * row as f32 + self.px(60.0) as f32;
        let top = self.area(r, Area::Files, content);
        self.hit(r, "", |app| {
            app.focus = Focus::Files;
            app.files.sel = None;
        });
        self.hit_right(|app| app.file_menu(None));
        let old = g.push_clip(r);
        let fore = self.color("sideBar.foreground");
        let light = !self.reg.theme.dark;
        let guides = self.color("tree.indentGuidesStroke");
        let arrows = !self.icons.hides_arrows();
        let focus = self.focus == Focus::Files;
        let drop = matches!(self.drag, Some(Drag::File { moved: true, .. })).then(|| self.row_at(self.mouse.1)).flatten().filter(|_| r.has(self.mouse.0, self.mouse.1));
        for n in (top / row as f32) as usize..count.min(((top + r.h as f32) / row as f32) as usize + 1) {
            let b = rect(r.x, r.y + n as i32 * row - top as i32, r.w, row);
            let Some(i) = self.row_index(n, new) else {
                let depth = new.and_then(|k| self.files.rows.get(k.saturating_sub(1))).map_or(1, |r| r.depth + 1);
                self.name_box(g, b, depth);
                continue;
            };
            let f = self.files.rows[i].clone();
            if self.files.edit.as_ref().is_some_and(|e| e.old.as_ref() == Some(&f.path)) {
                self.name_box(g, b, f.depth);
                continue;
            }
            let (p, dir) = (f.path.clone(), f.dir);
            let act: Run = Rc::new(move |app: &mut App| {
                app.focus = Focus::Files;
                app.files.sel = Some(p.clone());
                if dir {
                    app.toggle_dir(&p);
                } else {
                    app.open_at(&p, None, app.clicks < 2);
                    app.focus = Focus::Files;
                    app.drag = Some(Drag::File { path: p.clone(), y: app.mouse.1, moved: false });
                }
            });
            // The end of the row explains its marks.
            let tail = rect(b.right() - self.px(56.0), b.y, self.px(56.0), row).and(&r);
            let mut hot = false;
            for (place, tip) in [(b.and(&r), String::new()), (tail, if self.hovers(tail) { self.file_state(&f) } else { String::new() })] {
                let (act, p) = (act.clone(), f.path.clone());
                hot |= self.hit(place, &tip, move |app| act(app));
                self.hit_right(move |app| app.file_menu(Some(p.clone())));
            }
            let on = self.files.sel.as_ref() == Some(&f.path);
            let into = drop.as_ref().is_some_and(|d| d.path == f.path && d.dir);
            if on || into {
                g.fill(b, self.color(if focus { "list.activeSelectionBackground" } else { "list.inactiveSelectionBackground" }));
            } else if hot {
                g.fill(b, self.color("list.hoverBackground"));
            }
            for d in 1..f.depth as i32 {
                g.fill(rect(b.x + self.px(8.0) + d * self.px(12.0) + self.px(7.0), b.y, 1, b.h), with_alpha(guides, 90));
            }
            let mut x = b.x + self.px(8.0) + f.depth as i32 * self.px(12.0);
            let open = f.dir && self.files.open.contains(&f.path);
            if f.dir && (arrows || f.root) {
                g.icon(Family::Icons, self.cfg.ui, rect(x, b.y, self.px(16.0), row), if open { 0xeab4 } else { 0xeab6 }, fore);
            }
            x += self.px(18.0);
            let icon = if f.dir { self.icons.folder(&f.name, open, f.root, light) } else { self.icon_of(&f.path) };
            if icon.is_some() && !f.root {
                self.file_icon(g, rect(x, b.y, self.px(18.0), row), icon, fore);
                x += self.px(23.0);
            }
            let key = path_key(&f.path);
            let kind = if f.dir { self.git_dirs.get(&key) } else { self.git_kinds.get(&key) };
            let mut color = self.color(if on && focus { "list.activeSelectionForeground" } else { "sideBar.foreground" });
            let ignored = self.is_ignored(&f.path);
            if let Some(k) = kind {
                color = self.color(k.color());
            } else if ignored {
                color = self.color("gitDecoration.ignoredResourceForeground");
            }
            if self.files.cut.as_ref().is_some_and(|c| c.1 && c.0 == f.path) {
                color = with_alpha(color, 110);
            }
            let errors = !f.dir && self.docs.values().any(|d| d.path.as_ref() == Some(&f.path) && d.problems.iter().any(|p| p.severity == Severity::Error));
            if errors {
                color = self.color("list.errorForeground");
            }
            // A closed folder speaks for the files in it.
            let unsaved = self.unsaved(&f.path, f.dir && !open);
            g.text_in(Family::Ui, if f.root { BOLD } else { 0 }, self.cfg.ui, rect(x, b.y, b.right() - x - self.px(if unsaved { 56.0 } else { 34.0 }), row), &f.name, color);
            if unsaved {
                g.icon(Family::Icons, self.cfg.ui, rect(b.right() - self.px(54.0), b.y, self.px(20.0), row), 0xea71, self.color("sideBar.foreground"));
            }
            let m = rect(b.right() - self.px(32.0), b.y, self.px(20.0), row);
            if let Some(k) = kind {
                if f.dir { g.icon(Family::Icons, self.cfg.ui * 0.5, m, 0xea71, with_alpha(color, 180)) } else { _ = self.small(g, m, k.letter(), color) }
            } else if !f.dir && self.git_unpushed.contains(&key) {
                g.icon(Family::Icons, self.cfg.small, m, 0xeaa1, with_alpha(fore, 150));
            } else if !f.dir && hot && !ignored && self.in_repo(&f.path).is_some() {
                g.icon(Family::Icons, self.cfg.small, m, 0xeab2, with_alpha(fore, 130));
            }
        }
        g.set_clip(old);
        self.bar(g, r, Area::Files, top, content);
    }

    fn is_ignored(&self, p: &Path) -> bool {
        !self.git_ignored.is_empty() && p.ancestors().any(|a| self.git_ignored.contains(&path_key(a)))
    }

    /// Whether a file has changes that are only in the editor, or a folder such a file.
    fn unsaved(&self, p: &Path, below: bool) -> bool {
        let here = |q: &Path| q == p || below && q.starts_with(p);
        let docs = self.docs.values().any(|d| d.dirty() && d.path.as_ref().is_some_and(|q| here(q)));
        docs || self.groups.iter().flat_map(|g| &g.tabs).any(|t| matches!(&t.body, Body::Web(w) if w.dirty) && t.path.as_ref().is_some_and(|q| here(q)))
    }

    /// What the marks at the end of a row in the explorer mean, in words.
    fn file_state(&self, f: &Row) -> String {
        let mut out = vec![];
        if self.unsaved(&f.path, f.dir) {
            out.push(if f.dir { "Unsaved: there are files with changes that are only in the editor".to_string() } else { "Unsaved: the last changes are only in the editor".into() });
        }
        let key = path_key(&f.path);
        let repo = self.repos.iter().filter(|r| f.path.starts_with(&r.root)).max_by_key(|r| r.root.components().count());
        let Some(repo) = repo else {
            out.push("Not in a Git repository".into());
            return out.join("\n");
        };
        if self.is_ignored(&f.path) {
            out.push("Ignored: .gitignore leaves it out of Git".into());
        } else if f.dir {
            let inside = |c: &&git::Change| repo.root.join(&c.path).starts_with(&f.path);
            let all: Vec<_> = repo.staged.iter().chain(&repo.changes).chain(&repo.conflicts).filter(inside).cloned().collect();
            let parts: Vec<String> = git::groups(&all, git::Grouping::Kind).iter().map(|g| format!("{} {}", g.1.len(), g.0.to_lowercase())).collect();
            out.push(if parts.is_empty() { "Synced: nothing in this folder changed since the last commit".into() } else { format!("Changed files in this folder: {}", parts.join(", ")) });
        } else if let Some(k) = self.git_kinds.get(&key) {
            let is = |l: &[git::Change]| l.iter().any(|c| path_key(&repo.root.join(&c.path)) == key);
            let what = match k {
                git::Kind::Modified => "Modified: it differs from the last commit",
                git::Kind::Added => "Added: new, and part of the next commit",
                git::Kind::Deleted => "Deleted: the next commit removes it",
                git::Kind::Renamed => "Renamed since the last commit",
                git::Kind::Untracked => "Untracked: a new file that Git does not know yet",
                git::Kind::Conflict => "Conflict: the merge needs a decision",
            };
            out.push(what.into());
            match (is(&repo.staged), is(&repo.changes)) {
                (true, true) => out.push("Partly staged for the next commit".into()),
                (true, false) if *k != git::Kind::Added => out.push("Staged for the next commit".into()),
                _ => {}
            }
        } else if self.git_unpushed.contains(&key) {
            out.push("Committed, but not pushed yet".into());
        } else if repo.upstream.is_some() {
            out.push("Synced: committed and pushed".into());
        } else {
            out.push("Committed: no changes since the last commit. This branch is not on a server".into());
        }
        out.join("\n")
    }

    // --- timeline ---

    fn timeline_view(&mut self, g: &mut Gfx, mut r: Rect) {
        let fore = self.color("sideBar.foreground");
        g.fill(r.cut_top(1), over(self.color("panel.border"), self.color("sideBar.background") | 0xff000000));
        let b = r.cut_top(self.px(29.0));
        let open = self.timeline.open;
        let file = self.timeline_file();
        let name = file.as_ref().map(|f| file_name(f)).unwrap_or_default();
        self.section(g, b, b, "Timeline", &name, open, |app| {
            app.timeline.open = !app.timeline.open;
            app.later(Later::Timeline, 10);
            app.later(Later::Session, 500);
        });
        if !open {
            return;
        }
        if self.timeline.path != file {
            self.timeline.path = file.clone();
            self.timeline.list.clear();
            self.timeline.busy = file.is_some();
            self.later(Later::Timeline, 150);
        }
        let row = self.row_h();
        let list = if file.is_some() { self.timeline.list.clone() } else { vec![] };
        if list.is_empty() {
            let t = if file.is_none() { "Open a file to see its earlier versions." } else if self.timeline.busy { "" } else { "No commits and no saved copies yet." };
            self.small(g, rect(r.x + self.px(20.0), r.y, r.w - self.px(28.0), row), t, with_alpha(fore, 170));
            return;
        }
        let content = list.len() as f32 * row as f32;
        let top = self.area(r, Area::Timeline, content);
        let old = g.push_clip(r);
        for (n, mut m) in list.into_iter().enumerate().skip((top / row as f32) as usize).take((r.h / row + 2) as usize) {
            let b = rect(r.x, r.y + n as i32 * row - top as i32, r.w, row);
            if let Version::Copy(_) = m.what {
                m.detail = crate::history::ago(m.time * 1000);
            }
            let commit = matches!(m.what, Version::Commit { .. });
            let (a, c) = (m.clone(), m.clone());
            let tip = format!("{}\n{}\n{}", m.label, m.detail, if commit { "Click: what this commit changed" } else { "Click: compare this copy with the file as it is now" });
            if self.hit(b.and(&r), &tip, move |app| app.open_moment(&a)) {
                g.fill(b, self.color("list.hoverBackground"));
            }
            self.hit_right(move |app| {
                let (a, c) = (c.clone(), c.clone());
                app.popup(vec![entry("Show Differences", "", move |app| app.open_moment(&a)), entry("Restore This Version", "", move |app| app.restore_moment(&c))]);
            });
            g.icon(Family::Icons, self.cfg.ui, rect(b.x + self.px(14.0), b.y, self.px(18.0), row), if commit { 0xeafc } else { 0xeb4b }, self.color("icon.foreground"));
            let w = g.measure(Family::Ui, 0, self.cfg.small, &m.detail).min(b.w / 2);
            self.ui(g, rect(b.x + self.px(38.0), b.y, b.w - w - self.px(60.0), row), &m.label, fore);
            self.small(g, rect(b.right() - w - self.px(14.0), b.y, w + 1, row), &m.detail, with_alpha(fore, 150));
        }
        g.set_clip(old);
        self.bar(g, r, Area::Timeline, top, content);
    }

    /// A heading that opens and closes what is below it.
    fn section(&mut self, g: &mut Gfx, b: Rect, clip: Rect, title: &str, detail: &str, open: bool, f: impl Fn(&mut App) + 'static) {
        let fore = self.color("sideBar.foreground");
        if self.hit(b.and(&clip), "", f) {
            g.fill(b, self.color("list.hoverBackground"));
        }
        g.icon(Family::Icons, self.cfg.ui, rect(b.x + self.px(4.0), b.y, self.px(18.0), b.h), if open { 0xeab4 } else { 0xeab6 }, fore);
        let e = g.text_in(Family::Ui, BOLD, self.cfg.small, rect(b.x + self.px(24.0), b.y, b.w - self.px(30.0), b.h), title, fore);
        self.small(g, rect(e + self.px(8.0), b.y, (b.right() - e - self.px(16.0)).max(0), b.h), detail, with_alpha(fore, 150));
    }

    fn name_box(&mut self, g: &mut Gfx, b: Rect, depth: u32) {
        let x = self.px(24.0) + depth as i32 * self.px(12.0);
        self.input(g, rect(b.x + x, b.y, b.w - x - self.px(8.0), b.h), Field::FileName, "Name");
    }

    fn no_folder(&mut self, g: &mut Gfx, mut r: Rect) {
        let pad = self.px(16.0);
        r = rect(r.x + pad, r.y, r.w - 2 * pad, r.h);
        let fore = self.color("sideBar.foreground");
        self.ui(g, r.cut_top(self.px(30.0)), "No folder is open.", fore);
        let h = self.px(32.0);
        self.push_button(g, r.cut_top(h), "Open Folder", true, |app| app.run("workbench.action.files.openFolder"));
        r.cut_top(self.px(8.0));
        self.push_button(g, r.cut_top(h), "Open Project…", false, |app| app.run("codeStudio.openProject"));
        r.cut_top(self.px(8.0));
        self.push_button(g, r.cut_top(h), "Clone Repository…", false, |app| app.run("git.clone"));
    }

    pub fn file_menu(&mut self, p: Option<PathBuf>) {
        self.focus = Focus::Files;
        self.files.sel = p.clone();
        let mut m = vec![entry("New File…", "", |app| app.start_name(None, false)), entry("New Folder…", "", |app| app.start_name(None, true)), line()];
        let here = p.clone().or(self.folders.first().cloned());
        let dir = here.as_ref().map(|h| if h.is_dir() { h.clone() } else { h.parent().unwrap_or(h).to_path_buf() });
        let of = p.clone();
        m.push(entry("Generate Structure Markdown", "", move |app| app.make_structure(of.clone())));
        if let Some(d) = dir {
            let (a, b, c, e) = (d.clone(), d.clone(), d.clone(), d.clone());
            m.push(entry(if d.join(".gitignore").exists() { "Complete .gitignore for Common Languages" } else { "Add .gitignore for Common Languages" }, "", move |app| app.add_gitignore(&e)));
            if let Some(p) = p.clone().filter(|p| !self.folders.contains(p) && !p.ends_with(".gitignore")) {
                m.push(entry("Ignore This in .gitignore", "", move |app| app.ignore_file(&p)));
            }
            m.push(line());
            m.push(entry("Open in Terminal", "", move |app| app.new_terminal(Some(a.clone()))));
            m.push(entry("Find in Folder…", "", move |app| {
                let rel = search::relative(&app.folders, &b, false);
                app.inputs.insert(Field::Include, Input::of(&if rel.is_empty() { String::new() } else { format!("{rel}/**") }));
                app.run("workbench.view.search");
            }));
            if self.files.cut.is_some() {
                m.push(entry("Paste", "Ctrl+V", move |app| app.paste_file(&c)));
            }
        }
        if let Some(p) = p {
            let root = self.folders.contains(&p);
            let (a, b, c, d, e, f, h, i) = (p.clone(), p.clone(), p.clone(), p.clone(), p.clone(), p.clone(), p.clone(), p.clone());
            for x in self.media_entries(&p).into_iter().rev() {
                m.insert(3, x);
            }
            if p.is_file() {
                m.insert(0, line());
                m.insert(0, entry("Open to the Side", "", move |app| {
                    app.open(&i);
                    app.split();
                }));
            }
            m.push(entry("Reveal in File Explorer", "", move |_| win::reveal(&a)));
            let name = file_name(&p);
            if p.is_file() && (crate::office::is(&name) || crate::office::is_foreign(&name) || name.to_lowercase().ends_with(".pdf")) {
                let p = p.clone();
                m.push(entry("Open in Its Own Program", "", move |_| win::open_external(&bg::show(&p))));
            }
            m.push(line());
            let (x, y) = (p.clone(), p.clone());
            m.push(entry("Compress to ZIP", "", move |app| app.compress(&x, false)));
            if p.is_dir() {
                m.push(entry("Compress to ZIP without Ignored Files", "", move |app| app.compress(&y, true)));
            }
            m.push(line());
            m.push(entry("Cut", "Ctrl+X", move |app| app.files.cut = Some((b.clone(), true))));
            m.push(entry("Copy", "Ctrl+C", move |app| app.files.cut = Some((c.clone(), false))));
            m.push(entry("Copy Path", "", move |app| app.set_clipboard(&bg::show(&d), false)));
            m.push(entry("Copy Relative Path", "", move |app| {
                let r = search::relative(&app.folders, &e, false);
                app.set_clipboard(&r, false);
            }));
            m.push(line());
            if root {
                m.push(entry("Remove Folder from Workspace", "", move |app| app.remove_folder(&f)));
            } else {
                m.push(entry("Rename…", "F2", move |app| app.start_name(Some(f.clone()), f.is_dir())));
                m.push(entry("Delete", "Delete", move |app| app.delete_file(&h)));
            }
        }
        m.push(line());
        m.push(entry("Add Folder to Workspace…", "", |app| app.run("workbench.action.addRootFolder")));
        self.popup(m);
    }

    // --- search ---

    fn toggle(&mut self, g: &mut Gfx, r: Rect, icon: u32, tip: &str, on: bool, f: impl Fn(&mut App) + 'static) {
        if on {
            g.round_frame(r, self.px(4.0), self.color("inputOption.activeBorder"), over(self.color("inputOption.activeBackground"), self.color("input.background") | 0xff000000));
        }
        let c = self.color(if on { "inputOption.activeForeground" } else { "input.foreground" });
        self.button(g, r, icon, tip, c, f);
    }

    /// The three switches at the right end of a search box.
    pub fn switches(&mut self, g: &mut Gfx, r: Rect, q: &search::Query, f: impl Fn(&mut App, u8) + Clone + 'static) {
        let s = self.px(24.0);
        for (i, (icon, tip, on)) in [(0xeb38, "Regular expression (Alt+R)", q.regex), (0xeb7e, "Whole words (Alt+W)", q.word), (0xeab1, "Match case (Alt+C)", q.case)].into_iter().enumerate() {
            let f = f.clone();
            let b = rect(r.right() - self.px(4.0) - (i as i32 + 1) * s, r.y + (r.h - s) / 2, s, s);
            self.toggle(g, b, icon, tip, on, move |app| f(app, i as u8));
        }
    }

    fn search_view(&mut self, g: &mut Gfx, mut r: Rect) {
        let h = self.px(30.0);
        let gap = self.px(6.0);
        let (left, right) = (self.px(28.0), self.px(12.0));
        let row = |r: &mut Rect| {
            let b = r.cut_top(h);
            r.cut_top(gap);
            rect(b.x + left, b.y, b.w - left - right, b.h)
        };
        let fore = self.color("sideBar.foreground");
        let b = row(&mut r);
        let open = !self.search.no_replace;
        self.button(g, rect(b.x - left + self.px(4.0), b.y, self.px(22.0), h), if open { 0xeab4 } else { 0xeab6 }, "Replace", fore, |app| app.search.no_replace = !app.search.no_replace);
        self.input(g, b, Field::Search, "Search");
        let q = self.search.q.clone();
        self.switches(g, b, &q, |app, i| {
            let q = &mut app.search.q;
            match i {
                0 => q.regex = !q.regex,
                1 => q.word = !q.word,
                _ => q.case = !q.case,
            }
            app.search_now();
        });
        if open {
            let mut b = row(&mut r);
            let a = b.cut_right(self.px(30.0));
            self.input(g, b, Field::SearchReplace, "Replace");
            self.button(g, a, 0xeb3c, "Replace all", fore, |app| app.replace_everywhere());
        }
        let b = row(&mut r);
        self.input(g, b, Field::Include, "Files to include: src/**, *.rs");
        let b = row(&mut r);
        self.input(g, b, Field::Exclude, "Files to exclude");
        let note = if self.search.busy && self.search.note.is_empty() { "Searching…".to_string() } else { self.search.note.clone() };
        let b = r.cut_top(self.px(26.0));
        self.small(g, rect(b.x + self.px(16.0), b.y, b.w - self.px(24.0), b.h), &note, with_alpha(fore, 190));

        let row = self.px(25.0);
        let count: usize = self.search.files.iter().map(|f| 1 + if f.open { f.hits.len() } else { 0 }).sum();
        let content = count as f32 * row as f32;
        let top = self.area(r, Area::Search, content);
        let old = g.push_clip(r);
        let mut y = r.y - top as i32;
        let mark = self.color("editor.findMatchHighlightBackground");
        let files = std::mem::take(&mut self.search.files);
        for (fi, f) in files.iter().enumerate() {
            let tall = row * (1 + if f.open { f.hits.len() as i32 } else { 0 });
            if y > r.bottom() {
                break;
            }
            if y + tall < r.y {
                y += tall;
                continue;
            }
            let b = rect(r.x, y, r.w, row);
            if b.bottom() > r.y {
                let hot = self.hit(b.and(&r), "", move |app| app.search.files[fi].open = !app.search.files[fi].open);
                if hot {
                    g.fill(b, self.color("list.hoverBackground"));
                }
                g.icon(Family::Icons, self.cfg.ui, rect(b.x + self.px(6.0), y, self.px(18.0), row), if f.open { 0xeab4 } else { 0xeab6 }, fore);
                self.file_icon(g, rect(b.x + self.px(26.0), y, self.px(18.0), row), self.icon_of(&f.path), fore);
                let end = if hot {
                    let (p, q) = (f.path.clone(), f.path.clone());
                    let s = self.px(24.0);
                    let c = rect(b.right() - self.px(14.0) - s, b.y, s, row);
                    self.button(g, c.and(&r), 0xea76, "Take off this list", fore, move |app| app.dismiss_hits(&p));
                    if open {
                        self.button(g, rect(c.x - s, b.y, s, row).and(&r), 0xeb3c, "Replace all in this file", fore, move |app| app.replace_here(&q, None));
                    }
                    c.x - s
                } else {
                    self.badge(g, b.right() - self.px(16.0), b, &f.hits.len().to_string())
                };
                self.name_and_dir(g, rect(b.x + self.px(50.0), y, end - b.x - self.px(56.0), row), &search::relative(&self.folders, &f.path, self.folders.len() > 1), fore);
            }
            y += row;
            if !f.open {
                continue;
            }
            let from = ((r.y - y) / row).max(0) as usize;
            let to = (((r.bottom() - y) / row + 1).max(0) as usize).min(f.hits.len());
            for h in f.hits.iter().take(to).skip(from.min(f.hits.len())).enumerate().map(|(i, h)| (i + from, h)) {
                let b = rect(r.x, y + h.0 as i32 * row, r.w, row);
                let (path, l, a, z) = (f.path.clone(), h.1.line, h.1.from, h.1.to);
                let hot = self.hit(b.and(&r), "", move |app| {
                    app.open_at(&path, None, app.clicks < 2);
                    app.select_in_line(l, a, z);
                });
                if hot {
                    g.fill(b, self.color("list.hoverBackground"));
                }
                let x = b.x + self.px(50.0);
                let pre: String = h.1.text.chars().take(h.1.at.0).collect();
                let hit: String = h.1.text.chars().skip(h.1.at.0).take(h.1.at.1.saturating_sub(h.1.at.0)).collect();
                let w = g.measure(Family::Ui, 0, self.cfg.ui, &pre);
                let hw = g.measure(Family::Ui, 0, self.cfg.ui, &hit);
                g.fill(rect(x + w, b.y + self.px(3.0), hw, b.h - self.px(6.0)).and(&rect(b.x, b.y, b.w - self.px(10.0), b.h)), mark);
                let room = if hot && open { self.px(40.0) } else { self.px(8.0) };
                self.ui(g, rect(x, b.y, b.right() - x - room, row), &h.1.text, fore);
                if hot && open {
                    let p = f.path.clone();
                    self.button(g, rect(b.right() - self.px(38.0), b.y, self.px(24.0), row).and(&r), 0xeb3d, "Replace this one", fore, move |app| app.replace_here(&p, Some((l, a))));
                }
            }
            y += row * f.hits.len() as i32;
        }
        self.search.files = files;
        g.set_clip(old);
        self.bar(g, r, Area::Search, top, content);
    }

    pub fn select_in_line(&mut self, l: usize, a: usize, z: usize) {
        if let Some(d) = self.doc() {
            let start = d.line_start(l.min(d.line_count() - 1));
            let end = d.len();
            self.select(crate::doc::Sel::new((start + a).min(end), (start + z).min(end)), true);
        }
    }

    /// `src/ui/main.rs` as "main.rs  src/ui".
    pub fn name_and_dir(&self, g: &mut Gfx, r: Rect, rel: &str, color: u32) {
        let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
        let end = self.ui(g, r, name, color);
        let d = rect(end + self.px(8.0), r.y, r.right() - end - self.px(8.0), r.h);
        if d.w > self.px(20.0) && !dir.is_empty() {
            self.small(g, d, dir, with_alpha(self.color("sideBar.foreground"), 140));
        }
    }

    // --- git ---

    fn part(&self, p: Part) -> &[git::Change] {
        let Some(r) = self.repos.get(self.repo) else { return &[] };
        match p {
            Part::Conflicts => &r.conflicts,
            Part::Staged => &r.staged,
            Part::Changes => &r.changes,
        }
    }

    /// A line that leaves a column and arrives in another, softly.
    fn lane(&self, g: &mut Gfx, from: (i32, i32), to: (i32, i32), color: u32) {
        let t = 1.7 * self.scale * self.zoom;
        let h = (to.1 - from.1).max(1);
        let at = |i: i32| {
            let k = i as f32 / h as f32;
            from.0 as f32 + (to.0 - from.0) as f32 * k * k * (3.0 - 2.0 * k)
        };
        for i in 0..h {
            let (a, b) = (at(i), at(i + 1));
            let (left, right) = (a.min(b) - t / 2.0, a.max(b) + t / 2.0);
            for x in left.floor() as i32..right.ceil() as i32 {
                let part = (right.min(x as f32 + 1.0) - left.max(x as f32)).clamp(0.0, 1.0);
                g.fill(rect(x, from.1 + i, 1, 1), with_alpha(color, (part * 255.0) as u8));
            }
        }
    }

    /// The commits, always at the bottom of the view, with the lines of their branches.
    fn history_view(&mut self, g: &mut Gfx, mut r: Rect) {
        let fore = self.color("sideBar.foreground");
        let icon = self.color("icon.foreground");
        g.fill(r.cut_top(1), over(self.color("panel.border"), self.color("sideBar.background") | 0xff000000));
        let b = r.cut_top(self.px(29.0));
        let open = self.history_open;
        let branch = self.repos[self.repo].branch.clone();
        let what = if self.log_all { "all branches".to_string() } else { branch };
        self.section(g, b, b, "History", &what, open, |app| {
            app.history_open = !app.history_open;
            app.later(Later::Session, 500);
        });
        let bw = self.px(28.0);
        let mut end = b.right() - self.px(6.0);
        for (code, tip, id) in [(0xeaf1, if self.log_all { "Show only the current branch" } else { "Show all branches" }, "codeStudio.toggleBranches"), (0xeac2, "Fetch: get what others pushed", "git.fetch")] {
            end -= bw;
            let q = rect(end, b.y, bw, b.h);
            if code == 0xeaf1 && !self.log_all {
                g.round(q.inset(self.px(2.0)), self.px(5.0), with_alpha(icon, 40));
            }
            self.button(g, q, code, tip, icon, move |app| app.run(id));
        }
        if !open {
            return;
        }
        let mut list = vec![];
        for (i, c) in self.log.iter().enumerate() {
            list.push(LogRow::Commit(i));
            if let Some((h, f)) = &self.log_open
                && *h == c.hash
            {
                list.extend((0..f.len()).map(|n| LogRow::File(i, n)));
            }
        }
        let row = self.row_h();
        if list.is_empty() {
            self.small(g, rect(r.x + self.px(20.0), r.y, r.w - self.px(28.0), row), "No commits yet.", with_alpha(fore, 170));
            return;
        }
        const COLORS: [u32; 8] = [0xff3b9cf0, 0xffe39b3a, 0xff3fbf8f, 0xffc678dd, 0xffef6b73, 0xff8fc04a, 0xff2bb8c9, 0xffd1857a];
        let color = |k: usize| COLORS[k % COLORS.len()];
        let content = list.len() as f32 * row as f32;
        let top = self.area(r, Area::History, content);
        let old = g.push_clip(r);
        let first = (top / row as f32) as usize;
        let shown = list.iter().enumerate().skip(first).take((r.h / row + 2) as usize);
        // The names stand in one line beside the widest part that can be seen.
        let most = shown.clone().filter_map(|(_, i)| self.graph.get(match i { LogRow::Commit(c) | LogRow::File(c, _) => *c })).map(|l| l.width).max().unwrap_or(1);
        let step = self.px(12.0);
        let wide = (most as i32 * step).min(r.w * 2 / 5);
        let x0 = r.x + self.px(14.0);
        let col = |c: usize| x0 + c as i32 * step;
        let text_x = x0 + wide + self.px(3.0);
        for (n, item) in shown {
            let b = rect(r.x, r.y + n as i32 * row - top as i32, r.w, row);
            let vis = b.and(&r);
            let lanes_clip = rect(r.x, r.y, text_x - r.x - self.px(2.0), r.h);
            match *item {
                LogRow::Commit(i) => {
                    let c = self.log[i].clone();
                    let l = self.graph.get(i).cloned().unwrap_or_default();
                    let hash = c.hash.clone();
                    let refs = if c.refs.is_empty() { String::new() } else { format!("\n{}", c.refs) };
                    let kind = if c.parents.len() > 1 { "\nMerge" } else { "" };
                    let tip = format!("{}\n{} · {}\n{}{refs}{kind}", c.subject, c.author, c.when, c.hash);
                    let hot = self.hit(vis, &tip, move |app| {
                        if app.log_open.as_ref().is_some_and(|l| l.0 == hash) {
                            app.log_open = None;
                            return;
                        }
                        let Some(root) = app.repos.get(app.repo).map(|r| r.root.clone()) else { return };
                        app.log_open = Some((hash.clone(), git::commit_files(&root, &hash)));
                    });
                    let id = c.id.clone();
                    self.hit_right(move |app| {
                        let (a, b) = (id.clone(), id.clone());
                        app.popup(vec![
                            entry("Copy Commit Hash", "", move |app| app.set_clipboard(&a, false)),
                            entry("Create Branch Here…", "", move |app| {
                                let b = b.clone();
                                app.ask_text("Name of the new branch", "", move |app, n| app.git("Create branch", &["switch", "-c", &n.trim().replace(' ', "-"), &b]));
                            }),
                        ]);
                    });
                    if hot || self.log_open.as_ref().is_some_and(|o| o.0 == c.hash) {
                        g.fill(b, self.color("list.hoverBackground"));
                    }
                    let mid = b.y + row / 2;
                    let clip = g.push_clip(lanes_clip);
                    for (k, q) in &l.pass {
                        self.lane(g, (col(*k), b.y), (col(*k), b.bottom()), color(*q));
                    }
                    for (k, q) in &l.ups {
                        self.lane(g, (col(*k), b.y), (col(l.at), mid), color(*q));
                    }
                    for (k, q) in &l.downs {
                        self.lane(g, (col(l.at), mid), (col(*k), b.bottom()), color(*q));
                    }
                    let head = c.refs.split(", ").any(|r| r == "HEAD" || r.starts_with("HEAD -> "));
                    let d = if head { self.px(6.0) } else { self.px(4.5) };
                    let dot = rect(col(l.at) - d, mid - d, 2 * d + 1, 2 * d + 1);
                    if head || c.parents.len() > 1 {
                        g.round(dot, d, color(l.color));
                        g.round(dot.inset(self.px(2.0)), d - self.px(2.0), self.color("sideBar.background") | 0xff000000);
                    } else {
                        g.round(dot, d, color(l.color));
                    }
                    g.set_clip(clip);
                    let mut x = text_x;
                    let refs: Vec<&str> = c.refs.split(", ").filter(|r| !r.is_empty() && !r.ends_with("/HEAD")).collect();
                    let size = self.cfg.small * 0.9;
                    for (n, t) in refs.iter().enumerate() {
                        let left = b.right() - x - self.px(60.0);
                        if left < self.px(40.0) {
                            break;
                        }
                        let here = t.starts_with("HEAD -> ");
                        let name = t.trim_start_matches("HEAD -> ").trim_start_matches("tag: ");
                        let name = if n == 2 && refs.len() > 3 { format!("+{}", refs.len() - 2) } else { name.to_string() };
                        let w = (g.measure(Family::Ui, 0, size, &name) + self.px(12.0)).min(self.px(150.0)).min(left);
                        let q = rect(x, b.y + self.px(4.0), w, row - self.px(8.0));
                        let k = color(l.color);
                        // The current branch is filled, the others have only a frame.
                        if here { g.round(q, self.px(4.0), k) } else { g.round_frame(q, self.px(4.0), k, over(with_alpha(k, 40), self.color("sideBar.background") | 0xff000000)) }
                        g.text_in(Family::Ui, 0, size, rect(q.x + self.px(6.0), q.y, w - self.px(8.0), q.h), &name, if here { 0xff101010 } else { fore });
                        x += w + self.px(5.0);
                        if n == 2 {
                            break;
                        }
                    }
                    let room = b.right() - x - self.px(16.0);
                    let who = g.measure(Family::Ui, 0, self.cfg.small, &c.author).min(room / 3);
                    let who = if room > self.px(150.0) { who } else { 0 };
                    self.ui(g, rect(x + self.px(2.0), b.y, room - who - self.px(8.0), row), &c.subject, if c.parents.len() > 1 { with_alpha(fore, 170) } else { fore });
                    if who > 0 {
                        self.small(g, rect(b.right() - who - self.px(14.0), b.y, who + 1, row), &c.author, with_alpha(fore, 140));
                    }
                }
                LogRow::File(i, k) => {
                    let Some((hash, c)) = self.log_open.as_ref().and_then(|l| Some((l.0.clone(), l.1.get(k)?.clone()))) else { continue };
                    let c1 = c.clone();
                    if self.hit(vis, &c.path, move |app| app.open_commit_file(&hash, &c1)) {
                        g.fill(b, self.color("list.hoverBackground"));
                    }
                    let clip = g.push_clip(lanes_clip);
                    if let Some(l) = self.graph.get(i).cloned() {
                        for (k, q) in l.pass.iter().chain(&l.downs) {
                            self.lane(g, (col(*k), b.y), (col(*k), b.bottom()), color(*q));
                        }
                    }
                    g.set_clip(clip);
                    let kind = self.color(c.kind.color());
                    let x = text_x + self.px(10.0);
                    self.file_icon(g, rect(x, b.y, self.px(18.0), row), self.icon_of(Path::new(&c.path)), fore);
                    self.name_and_dir(g, rect(x + self.px(24.0), b.y, b.right() - x - self.px(56.0), row), &c.path, kind);
                    self.small(g, rect(b.right() - self.px(26.0), b.y, self.px(20.0), row), c.kind.letter(), kind);
                }
            }
        }
        g.set_clip(old);
        self.bar(g, r, Area::History, top, content);
    }

    fn git_view(&mut self, g: &mut Gfx, mut r: Rect) {
        let fore = self.color("sideBar.foreground");
        let pad = self.px(12.0);
        if self.repos.is_empty() {
            let mut b = rect(r.x + pad, r.y, r.w - 2 * pad, r.h);
            if self.folders.is_empty() {
                return self.no_folder(g, r);
            }
            self.ui(g, b.cut_top(self.px(30.0)), if self.git_busy { "Looking for repositories…" } else { "This folder has no Git repository." }, fore);
            if !self.git_busy {
                self.push_button(g, b.cut_top(self.px(32.0)), "Initialize Repository", true, |app| app.run("git.init"));
            }
            return;
        }
        let repo = self.repo;
        let h = if self.history_open { self.px(self.history_h as f32).min(r.h - self.px(170.0)).max(self.px(110.0)) } else { self.px(30.0) };
        let low = r.cut_bottom(h.min(r.h));
        self.history_view(g, low);
        let branch = self.repos[repo].branch.clone();
        let text = self.inputs.entry(Field::Commit).or_default().text.clone();
        let rows = self.input_rows(g, &text, r.w - 2 * pad - 2 * self.px(7.0) - self.px(CLEAR)).len().clamp(1, 8) as i32;
        let b = r.cut_top(rows * self.px(22.0) + self.px(11.0));
        self.input(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), Field::Commit, &format!("Message (Ctrl+Enter commits on “{branch}”)"));
        r.cut_top(self.px(7.0));
        let b = r.cut_top(self.px(32.0));
        let bar = rect(b.x + pad, b.y, b.w - 2 * pad, b.h);
        let x = &self.repos[repo];
        if self.git_locked {
            // Nothing to press until it is done.
            let t = match self.git_task.as_deref() {
                Some("Commit") => "Committing…".into(),
                Some("Sync") => "Syncing…".into(),
                Some("Publish") => "Publishing…".into(),
                t => format!("{}…", t.unwrap_or("Git")),
            };
            self.dead_button(g, bar, &t);
        } else if x.merging && x.conflicts.is_empty() {
            self.push_button(g, bar, "Finish Merge", true, |app| app.commit());
        } else if x.changes.is_empty() && x.staged.is_empty() && x.conflicts.is_empty() && x.upstream.is_none() {
            self.push_button(g, bar, "Publish Branch", true, |app| app.publish());
        } else if x.changes.is_empty() && x.staged.is_empty() && x.conflicts.is_empty() && x.ahead + x.behind > 0 {
            let t = format!("Sync Changes {}↓ {}↑", x.behind, x.ahead);
            self.push_button(g, bar, &t, true, |app| app.sync());
        } else if self.nothing_to_commit() {
            self.dead_button(g, bar, "Commit");
        } else {
            self.push_button(g, bar, "Commit", true, |app| app.commit());
        }
        r.cut_top(self.px(8.0));

        let mut list = vec![];
        if self.repos.len() > 1 {
            list.extend((0..self.repos.len()).map(GitRow::Repo));
        }
        let by = self.git_by;
        let mut groups: Vec<(String, String, usize)> = vec![];
        for p in [Part::Conflicts, Part::Staged, Part::Changes] {
            let n = self.part(p).len();
            if n > 0 || p == Part::Changes {
                list.push(GitRow::Head(p));
                for (name, files) in git::groups(self.part(p), by) {
                    if by != git::Grouping::None {
                        let key = format!("{}/{name}", p as u8);
                        list.push(GitRow::Group(groups.len()));
                        let closed = self.git_closed.contains(&key);
                        groups.push((key, name, files.len()));
                        if closed {
                            continue;
                        }
                    }
                    list.extend(files.into_iter().map(|i| GitRow::File(p, i)));
                }
            }
        }
        let row = self.row_h();
        let content = list.len() as f32 * row as f32;
        let top = self.area(r, Area::Git, content);
        let old = g.push_clip(r);
        let icon = self.color("icon.foreground");
        let bw = self.px(26.0);
        for (n, item) in list.iter().enumerate().skip((top / row as f32) as usize).take((r.h / row + 2) as usize) {
            let b = rect(r.x, r.y + n as i32 * row - top as i32, r.w, row);
            let vis = b.and(&r);
            match *item {
                GitRow::Repo(i) => {
                    let (name, br, n) = (file_name(&self.repos[i].root), self.repos[i].branch.clone(), self.repos[i].changes.len() + self.repos[i].staged.len());
                    let hot = self.hit(vis, "", move |app| {
                        app.repo = i;
                        app.log.clear();
                        app.graph.clear();
                        app.fetched = None;
                        app.log_open = None;
                        app.load_log();
                    });
                    if hot || i == repo {
                        g.fill(b, self.color(if i == repo { "list.inactiveSelectionBackground" } else { "list.hoverBackground" }));
                    }
                    g.icon(Family::Icons, self.cfg.ui, rect(b.x + self.px(8.0), b.y, bw, row), 0xea62, icon);
                    let end = if n > 0 { self.badge(g, b.right() - self.px(12.0), b, &n.to_string()) } else { b.right() };
                    let e = self.ui(g, rect(b.x + self.px(36.0), b.y, end - b.x - self.px(40.0), row), &name, fore);
                    self.small(g, rect(e + self.px(8.0), b.y, end - e - self.px(12.0), row), &br, with_alpha(fore, 150));
                }
                GitRow::Head(p) => {
                    let n = self.part(p).len();
                    let name = match p {
                        Part::Conflicts => "Merge Conflicts",
                        Part::Staged => "Staged Changes",
                        Part::Changes => "Changes",
                    };
                    let hot = self.hovers(vis);
                    let mut end = self.badge(g, b.right() - self.px(12.0), b, &n.to_string()) - self.px(4.0);
                    if hot && n > 0 {
                        let mut act = |app: &mut App, icon_: u32, tip: &str, f: fn(&mut App)| {
                            end -= bw;
                            app.button(g, rect(end, b.y, bw, row).and(&r), icon_, tip, icon, f);
                        };
                        match p {
                            Part::Staged => act(self, 0xeb3b, "Unstage all", |app| app.run("git.unstageAll")),
                            Part::Changes => {
                                act(self, 0xea60, "Stage all", |app| app.run("git.stageAll"));
                                act(self, 0xeae2, "Discard all", |app| {
                                    let l = app.part(Part::Changes).to_vec();
                                    app.discard(l);
                                });
                            }
                            Part::Conflicts => act(self, 0xea60, "Stage all", |app| app.run("git.stageAll")),
                        }
                    }
                    g.text_in(Family::Ui, BOLD, self.cfg.small, rect(b.x + pad, b.y, end - b.x - pad, row), name, fore);
                }
                GitRow::Group(i) => {
                    let (key, name, n) = groups[i].clone();
                    let open = !self.git_closed.contains(&key);
                    if self.hit(vis, &name, move |app| {
                        if !app.git_closed.remove(&key) {
                            app.git_closed.insert(key.clone());
                        }
                    }) {
                        g.fill(b, self.color("list.hoverBackground"));
                    }
                    g.icon(Family::Icons, self.cfg.ui, rect(b.x + pad - self.px(2.0), b.y, self.px(18.0), row), if open { 0xeab4 } else { 0xeab6 }, fore);
                    let mut x = b.x + pad + self.px(20.0);
                    if by == git::Grouping::Folder {
                        g.icon(Family::Icons, self.cfg.ui, rect(x, b.y, self.px(18.0), row), 0xea83, icon);
                        x += self.px(24.0);
                    }
                    let e = self.ui(g, rect(x, b.y, b.right() - x - self.px(44.0), row), &name, fore);
                    self.small(g, rect(e + self.px(8.0), b.y, self.px(36.0), row), &n.to_string(), with_alpha(fore, 150));
                }
                GitRow::File(p, i) => {
                    let c = self.part(p)[i].clone();
                    let deep = if by == git::Grouping::None { 0 } else { self.px(20.0) };
                    let c1 = c.clone();
                    let hot = self.hit(vis, "", move |app| app.open_change(&c1, p == Part::Staged, app.clicks < 2));
                    let c1 = c.clone();
                    self.hit_right(move |app| app.change_menu(c1.clone(), p));
                    if hot {
                        g.fill(b, self.color("list.hoverBackground"));
                    }
                    let color = self.color(c.kind.color());
                    let mut end = b.right() - self.px(30.0);
                    self.small(g, rect(end + self.px(8.0), b.y, self.px(20.0), row), c.kind.letter(), color);
                    if self.hovers(vis) {
                        let mut act = |app: &mut App, icon_: u32, tip: &str, f: Run| {
                            end -= bw;
                            app.button(g, rect(end, b.y, bw, row).and(&r), icon_, tip, icon, move |app| f(app));
                        };
                        let path = c.path.clone();
                        if p == Part::Staged {
                            act(self, 0xeb3b, "Unstage", Rc::new(move |app| app.git("Unstage", &["reset", "-q", "--", &path])));
                        } else {
                            act(self, 0xea60, "Stage", Rc::new(move |app| app.git("Stage", &["add", "-A", "--", &path])));
                            let c1 = c.clone();
                            if p == Part::Changes {
                                act(self, 0xeae2, "Discard", Rc::new(move |app| app.discard(vec![c1.clone()])));
                            }
                        }
                        let path = c.path.clone();
                        act(self, 0xea94, "Open the file", Rc::new(move |app| {
                            if let Some(r) = app.repos.get(app.repo) {
                                let p = r.root.join(&path);
                                app.open(&p);
                            }
                        }));
                    }
                    self.file_icon(g, rect(b.x + pad + deep, b.y, self.px(18.0), row), self.icon_of(Path::new(&c.path)), fore);
                    let text = if by == git::Grouping::Folder { c.path.trim_end_matches('/').rsplit('/').next().unwrap_or("") } else { &c.path };
                    self.name_and_dir(g, rect(b.x + pad + deep + self.px(24.0), b.y, end - b.x - pad - deep - self.px(28.0), row), text, color);
                }
            }
        }
        g.set_clip(old);
        self.bar(g, r, Area::Git, top, content);
        if self.history_open {
            self.splitter(rect(low.x, low.y - self.px(3.0), low.w, self.px(6.0)), win::Cursor::UpDown, || Drag::HistoryHeight);
        }
    }

    fn change_menu(&mut self, c: git::Change, p: Part) {
        let Some(root) = self.repos.get(self.repo).map(|r| r.root.clone()) else { return };
        let full = root.join(&c.path);
        let (a, b, d) = (c.clone(), c.path.clone(), c.clone());
        let mut m = vec![entry("Open Changes", "", move |app| app.open_change(&a, p == Part::Staged, false)), entry("Open File", "", move |app| app.open(&full)), line()];
        if p == Part::Staged {
            m.push(entry("Unstage", "", move |app| app.git("Unstage", &["reset", "-q", "--", &b])));
        } else {
            m.push(entry("Stage", "", move |app| app.git("Stage", &["add", "-A", "--", &b])));
            if p == Part::Changes {
                m.push(entry("Discard Changes", "", move |app| app.discard(vec![d.clone()])));
            } else {
                let (o, t) = (c.path.clone(), c.path.clone());
                m.push(entry("Use Our Version", "", move |app| app.git("Ours", &["checkout", "--ours", "--", &o])));
                m.push(entry("Use Their Version", "", move |app| app.git("Theirs", &["checkout", "--theirs", "--", &t])));
            }
            if c.kind == git::Kind::Untracked {
                m.push(entry("Add to .gitignore", "", move |app| {
                    let f = root.join(".gitignore");
                    let mut t = std::fs::read_to_string(&f).unwrap_or_default();
                    if !t.is_empty() && !t.ends_with('\n') {
                        t.push('\n');
                    }
                    t += &format!("/{}\n", c.path.trim_end_matches('/'));
                    if let Err(e) = std::fs::write(&f, t) {
                        app.note(&e.to_string());
                    }
                    app.git_refresh();
                }));
            }
        }
        self.popup(m);
    }

    // --- PlatformIO ---

    /// Draws a list that knows its height only at the end, so that it scrolls where there is no room for all of it.
    fn tall(&mut self, g: &mut Gfx, r: Rect, a: Area, view: fn(&mut Self, &mut Gfx, Rect) -> i32) {
        let top = self.scroll.get(&a).copied().unwrap_or(0.0).round() as i32;
        let old = g.push_clip(r);
        let end = view(self, g, rect(r.x, r.y - top, r.w, r.h.max(1 << 16)));
        g.set_clip(old);
        let content = (end - r.y + top) as f32;
        if self.area(r, a, content) as i32 != top {
            // The list has become shorter or the window higher.
            self.redraw();
        }
        self.bar(g, r, a, top as f32, content);
    }

    fn list_row(&mut self, g: &mut Gfx, r: &mut Rect, icon: u32, text: &str, detail: &str, f: impl Fn(&mut App) + 'static) {
        let row = self.px(28.0);
        let b = r.cut_top(row);
        let fore = self.color("sideBar.foreground");
        if self.hit(b.and(&g.clip()), "", f) {
            g.fill(b, self.color("list.hoverBackground"));
        }
        g.icon(Family::Icons, self.cfg.ui * 1.1, rect(b.x + self.px(14.0), b.y, self.px(20.0), row), icon, self.color("icon.foreground"));
        let e = self.ui(g, rect(b.x + self.px(42.0), b.y, b.w - self.px(50.0), row), text, fore);
        self.small(g, rect(e + self.px(10.0), b.y, (b.right() - e - self.px(18.0)).max(0), row), detail, with_alpha(fore, 150));
    }

    fn heading(&mut self, g: &mut Gfx, r: &mut Rect, text: &str) {
        let b = r.cut_top(self.px(30.0));
        g.text_in(Family::Ui, BOLD, self.cfg.small, rect(b.x + self.px(14.0), b.y + self.px(4.0), b.w - self.px(20.0), b.h - self.px(4.0)), text, self.color("sideBar.foreground"));
    }

    fn pio_view(&mut self, g: &mut Gfx, mut r: Rect) -> i32 {
        if self.projects.is_empty() {
            let pad = self.px(16.0);
            let mut b = rect(r.x + pad, r.y, r.w - 2 * pad, r.h);
            self.ui(g, b.cut_top(self.px(32.0)), "No platformio.ini in this folder.", self.color("sideBar.foreground"));
            self.push_button(g, b.cut_top(self.px(32.0)), "New Project…", true, |app| app.pio_new());
            b.cut_top(self.px(8.0));
            self.push_button(g, b.cut_top(self.px(32.0)), "Open Project Folder…", false, |app| app.run("workbench.action.files.openFolder"));
            b.cut_top(self.px(8.0));
            self.push_button(g, b.cut_top(self.px(32.0)), "PlatformIO Home", false, |app| app.pio_home());
            return b.y;
        }
        self.heading(g, &mut r, "Project");
        for i in 0..self.projects.len().min(12) {
            let name = file_name(&self.projects[i].dir);
            let on = i == self.pio_project;
            self.list_row(g, &mut r, if on { 0xeab2 } else { 0xea83 }, &name, "", move |app| (app.pio_project, app.pio_env) = (i, 0));
        }
        self.heading(g, &mut r, "Environment");
        let envs = self.projects[self.pio_project].envs.clone();
        let on = self.pio_env;
        self.list_row(g, &mut r, if on == 0 { 0xeab2 } else { 0xeabe }, "Default", "", |app| app.pio_env = 0);
        for (i, e) in envs.iter().enumerate().take(20) {
            self.list_row(g, &mut r, if on == i + 1 { 0xeab2 } else { 0xeabe }, &e.name, &e.board, move |app| app.pio_env = i + 1);
        }
        let port = self.pio_port.clone().unwrap_or("Automatic".into());
        self.list_row(g, &mut r, 0xeb2d, "Port", &port, |app| app.run("platformio.port"));
        self.heading(g, &mut r, "Tasks");
        for (name, icon, args) in pio::TASKS {
            self.list_row(g, &mut r, *icon, name, "", move |app| app.pio_task(name, args));
        }
        self.heading(g, &mut r, "More");
        self.list_row(g, &mut r, 0xea94, "Open platformio.ini", "", |app| {
            if let Some(p) = app.pio_current().map(|p| p.dir.join("platformio.ini")) {
                app.open(&p);
            }
        });
        self.list_row(g, &mut r, 0xea86, "Rebuild Code Completion", "", |app| app.pio_index());
        self.list_row(g, &mut r, 0xeb06, "PlatformIO Home", "boards, libraries", |app| app.pio_home());
        self.list_row(g, &mut r, 0xea60, "New Project…", "", |app| app.pio_new());
        self.list_row(g, &mut r, 0xea85, "PlatformIO Terminal", "", |app| {
            let dir = app.pio_current().map(|p| p.dir.clone());
            app.new_terminal(dir);
            if let (Some(t), Some(p)) = (app.terms.last(), pio::program().and_then(|p| Some(bg::show(Path::new(&p).parent()?)))) {
                // Makes `pio` a command in this shell.
                t.write(match t.title.as_str() {
                    "cmd" => format!("set PATH={p};%PATH%\r"),
                    "bash" => format!("PATH=\"$(cygpath '{p}'):$PATH\"\r"),
                    _ => format!("$env:PATH = '{p};' + $env:PATH\r"),
                });
            }
        });
        r.y
    }

    // --- AI agents ---

    fn agents_view(&mut self, g: &mut Gfx, mut r: Rect) -> i32 {
        let a = self.agents.clone();
        let fore = self.color("sideBar.foreground");
        let pad = self.px(14.0);
        let dir = self.folders.first().map(|f| file_name(f));
        let Some(dir) = dir else {
            self.small(g, rect(r.x + pad, r.y, r.w - 2 * pad, self.px(26.0)), "Agents work on the open folder.", with_alpha(fore, 190));
            r.cut_top(self.px(30.0));
            self.no_folder(g, r);
            return r.y;
        };
        self.small(g, rect(r.x + pad, r.y, r.w - 2 * pad, self.px(26.0)), &format!("They work on {dir}, in a terminal."), with_alpha(fore, 190));
        r.cut_top(self.px(26.0));
        self.heading(g, &mut r, "Model");
        let model = self.agent_model();
        let short = model.as_deref().map_or("Each Agent's Own Settings", |m| m.rsplit('/').next().unwrap_or(m)).to_string();
        self.list_row(g, &mut r, 0xec19, &short, if model.is_some() { "" } else { "change" }, |app| app.pick_model());
        self.heading(g, &mut r, "pi");
        if a.pi.is_some() {
            self.list_row(g, &mut r, 0xeb2c, "New Session", "", |app| app.start_agent("pi", ""));
            self.list_row(g, &mut r, 0xea82, "Continue the Last Session", "", |app| app.start_agent("pi", " --continue"));
            self.list_row(g, &mut r, 0xeb84, "Choose a Session", "", |app| app.start_agent("pi", " --resume"));
        } else {
            self.list_row(g, &mut r, 0xea74, if a.llama.is_some() { "pi was not found" } else { "Looking…" }, "", |app| app.find_agents());
        }
        self.heading(g, &mut r, "goose");
        if a.goose.is_some() {
            self.list_row(g, &mut r, 0xeb2c, "New Session", "", |app| app.start_agent("goose", ""));
            self.list_row(g, &mut r, 0xea82, "Continue the Last Session", "", |app| app.start_agent("goose", " --resume"));
        }
        if a.goose_app.is_some() {
            self.list_row(g, &mut r, 0xeb23, "Goose Window", "its own model", |app| app.goose_desktop());
        }
        if a.goose.is_none() && a.goose_app.is_none() {
            self.list_row(g, &mut r, 0xea74, if a.llama.is_some() { "goose was not found" } else { "Looking…" }, "", |app| app.find_agents());
        }
        self.heading(g, &mut r, "Tell the Running Agent");
        self.list_row(g, &mut r, 0xea7b, "About the Open File", "", |app| app.tell_agent(false));
        self.list_row(g, &mut r, 0xeb85, "The Selected Text", "", |app| app.tell_agent(true));
        self.heading(g, &mut r, "Model on This Computer");
        let state = match a.llama {
            Some(true) => "the server runs",
            Some(false) => "not running, click to start",
            None => "",
        };
        self.list_row(g, &mut r, 0xec4f, "llama-ui", state, |app| app.open_llama());
        self.hit_right(|app| { let m = app.llama_menu(); app.popup(m) });
        if a.llama == Some(true) {
            self.list_row(g, &mut r, 0xead7, "Stop the llama Server", "frees memory", |app| app.stop_llama(|_| ()));
        }
        r.y
    }

    // --- extensions ---

    fn extensions_view(&mut self, g: &mut Gfx, mut r: Rect) {
        let pad = self.px(12.0);
        let fore = self.color("sideBar.foreground");
        let b = r.cut_top(self.px(30.0));
        self.input(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), Field::Extensions, "Search Open VSX (Enter). @themes finds themes");
        r.cut_top(self.px(8.0));
        let row = self.px(66.0);
        let head = self.px(30.0);
        let query = self.inputs.get(&Field::Extensions).map(|i| i.get().to_lowercase()).unwrap_or_default();
        let market = self.market.clone();
        let query = if query.starts_with('@') { String::new() } else { query };
        let infos: Vec<_> = self.index.infos.iter().filter(|i| query.is_empty() || i.name.to_lowercase().contains(&query) || i.id.contains(&query)).cloned().collect();
        let (good, bad): (Vec<_>, Vec<_>) = infos.into_iter().partition(|i| !i.uses.is_empty());
        let sections = [("Supported", good), ("Not supported", bad)];
        let shown: usize = sections.iter().zip(self.ext_open).map(|(s, open)| if open { s.1.len() } else { 0 }).sum();
        let content = (market.len() + shown) as f32 * row as f32 + 3.0 * head as f32 + self.px(20.0) as f32;
        let top = self.area(r, Area::Extensions, content);
        let old = g.push_clip(r);
        let mut y = r.y - top as i32;
        if !market.is_empty() || !self.market_note.is_empty() {
            let t = if self.market_note.is_empty() { "Open VSX".to_string() } else { self.market_note.clone() };
            g.text_in(Family::Ui, BOLD, self.cfg.small, rect(r.x + pad, y, r.w - 2 * pad, head), &t, fore);
            y += head;
        }
        let text = |app: &App, g: &mut Gfx, b: Rect, name: &str, detail: &str, last: &str| {
            let h = app.px(20.0);
            let w = b.w - 2 * pad - app.px(74.0);
            g.text_in(Family::Ui, BOLD, app.cfg.ui, rect(b.x + pad, b.y + app.px(3.0), w, h), name, fore);
            app.small(g, rect(b.x + pad, b.y + app.px(23.0), b.w - 2 * pad, h), detail, with_alpha(fore, 200));
            app.small(g, rect(b.x + pad, b.y + app.px(42.0), b.w - 2 * pad, h), last, with_alpha(fore, 130));
        };
        for m in &market {
            let b = rect(r.x, y, r.w, row);
            y += row;
            if !g.is_visible(b) && (b.bottom() < r.y || b.y > r.bottom()) {
                continue;
            }
            let s = |k: &str| m[k].as_str().unwrap_or("").to_string();
            let (ns, name) = (s("namespace"), s("name"));
            let title = if s("displayName").is_empty() { name.clone() } else { s("displayName") };
            text(self, g, b, &title, &s("description"), &format!("{ns} · {} downloads", m["downloadCount"].as_u64().unwrap_or(0)));
            let has = self.index.infos.iter().any(|i| i.id == format!("{ns}.{name}").to_lowercase());
            let q = rect(b.right() - pad - self.px(70.0), b.y + self.px(2.0), self.px(70.0), self.px(23.0));
            if has {
                self.small(g, q, "Installed", with_alpha(fore, 150));
            } else if q.bottom() < r.bottom() && q.y > r.y {
                self.push_button(g, q, "Install", true, move |app| app.market_install(&ns, &name));
            }
        }
        let mut infos = vec![];
        for (k, (title, list)) in sections.into_iter().enumerate() {
            let (open, n) = (self.ext_open[k], list.len());
            infos.push((y, None, Some((k, title, n, open))));
            y += head;
            if open {
                for i in list {
                    infos.push((y, Some(i), None));
                    y += row;
                }
            }
        }
        for (y, i, title) in infos {
            if let Some((k, title, n, open)) = title {
                let b = rect(r.x, y, r.w, head).and(&r);
                if b.h > 0 {
                    self.section(g, rect(r.x, y, r.w, head), b, title, &format!("{n}{}", if k == 1 { " · need VS Code itself" } else { "" }), open, move |app| app.ext_open[k] = !app.ext_open[k]);
                }
            }
            let Some(i) = i else { continue };
            let b = rect(r.x, y, r.w, row);
            if b.bottom() < r.y || b.y > r.bottom() {
                continue;
            }
            let uses = if i.uses.is_empty() { "Needs VS Code itself".to_string() } else { format!("Used for: {}", i.uses) };
            let (id, dir) = (i.id.clone(), i.dir.clone());
            if self.hit(b.and(&r), &format!("{} {}", i.id, i.version), move |app| app.show_readme(&id, &dir)) {
                g.fill(b, self.color("list.hoverBackground"));
            }
            text(self, g, b, &i.name, &i.description, &uses);
            if i.own {
                let q = rect(b.right() - pad - self.px(26.0), b.y + self.px(2.0), self.px(26.0), self.px(26.0));
                let (dir, name) = (PathBuf::from(&i.dir), i.name.clone());
                self.button(g, q.and(&r), 0xea81, "Uninstall", fore, move |app| {
                    if win::ask(app.hwnd, &format!("Uninstall {name}?"), "", false) == Some(true) {
                        win::recycle(app.hwnd, &dir);
                        app.reload_extensions();
                    }
                });
            }
        }
        g.set_clip(old);
        self.bar(g, r, Area::Extensions, top, content);
    }

    fn show_readme(&mut self, id: &str, dir: &str) {
        let file = std::fs::read_dir(dir).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("readme.md"));
        match file {
            Some(f) => {
                self.open_at(&f.path(), None, true);
                // It belongs to the extension.
                if let Some(d) = self.view().map(|v| v.doc).and_then(|d| self.docs.get_mut(&d)) {
                    d.readonly = true;
                }
            }
            None => self.note(&format!("{id} has no description")),
        }
    }

    // --- the panel ---

    pub fn draw_panel(&mut self, g: &mut Gfx, mut r: Rect, p: Panel) {
        let mut head = r.cut_top(self.px(36.0));
        let (on, off) = (self.color("panelTitle.activeForeground"), self.color("panelTitle.inactiveForeground"));
        head.cut_left(self.px(10.0));
        head.cut_right(self.px(8.0));
        let (e, w) = self.problem_counts();
        let mut tabs = vec![(Panel::Problems, if e + w > 0 { format!("Problems ({})", e + w) } else { "Problems".into() })];
        if !self.refs.is_empty() {
            tabs.push((Panel::References, "References".into()));
        }
        tabs.push((Panel::Terminal, "Terminal".into()));
        for (t, name) in tabs {
            let w = g.measure(Family::Ui, 0, self.cfg.ui, &name) + self.px(20.0);
            let b = head.cut_left(w);
            let hot = self.hit(b, "", move |app| {
                app.panel = Some(t);
                if t == Panel::Terminal {
                    app.run("workbench.action.terminal.toggleTerminal");
                    app.panel = Some(t);
                }
            });
            self.ui(g, rect(b.x + self.px(10.0), b.y, w, b.h), &name, if p == t || hot { on } else { off });
            if p == t {
                g.fill(rect(b.x + self.px(10.0), b.bottom() - self.px(6.0), w - self.px(20.0), self.px(1.5).max(1)), self.color("panelTitle.activeBorder"));
            }
        }
        let bw = self.px(30.0);
        self.button(g, head.cut_right(bw), 0xea76, "Close panel (Ctrl+J)", on, |app| app.hide_panel());
        self.button(g, head.cut_right(bw), if self.panel_big { 0xeab4 } else { 0xeab7 }, "Panel size", on, |app| app.panel_big = !app.panel_big);
        match p {
            Panel::Terminal => {
                self.button(g, head.cut_right(bw), 0xea60, "New terminal", on, |app| app.new_terminal(None));
                head.cut_left(self.px(14.0));
                let n = self.terms.len();
                for i in 0..n {
                    let t = &self.terms[i];
                    let name = match t.ended {
                        Some(0) => format!("✓ {}", t.title),
                        Some(c) => format!("✗ {} ({c})", t.title),
                        None => t.title.clone(),
                    };
                    let w = (g.measure(Family::Ui, 0, self.cfg.small, &name) + self.px(56.0)).min(self.px(240.0));
                    if w > head.w {
                        break;
                    }
                    let b = head.cut_left(w);
                    let b = rect(b.x, b.y + self.px(5.0), b.w - self.px(4.0), b.h - self.px(10.0));
                    let cur = i == self.term;
                    let hot = self.hit(b, "", move |app| {
                        app.term = i;
                        app.focus = Focus::Terminal;
                        app.wake_caret();
                    });
                    if cur || hot {
                        g.round(b, self.px(4.0), with_alpha(on, if cur { 36 } else { 20 }));
                    }
                    g.icon(Family::Icons, self.cfg.small, rect(b.x + self.px(4.0), b.y, self.px(20.0), b.h), 0xea85, if cur { on } else { off });
                    self.small(g, rect(b.x + self.px(26.0), b.y, b.w - self.px(52.0), b.h), &name, if cur { on } else { off });
                    self.button(g, rect(b.right() - self.px(25.0), b.y, self.px(24.0), b.h), 0xea76, "Close terminal", if cur { on } else { off }, move |app| app.close_terminal(i));
                }
                self.draw_terminal(g, r);
            }
            Panel::Problems => self.problems_view(g, r),
            Panel::References => self.references_view(g, r),
        }
    }

    fn problems_view(&mut self, g: &mut Gfx, r: Rect) {
        let mut docs: Vec<(u32, String, Option<PathBuf>)> = self.docs.values().filter(|d| !d.problems.is_empty()).map(|d| (d.id, d.name.clone(), d.path.clone())).collect();
        docs.sort_by(|a, b| a.1.cmp(&b.1));
        let fore = self.color("foreground");
        if docs.is_empty() {
            self.ui(g, rect(r.x + self.px(20.0), r.y, r.w, self.px(34.0)), "No problems have been found in the open files.", with_alpha(fore, 180));
            return;
        }
        let row = self.row_h();
        let count: usize = docs.iter().map(|d| 1 + self.docs[&d.0].problems.len()).sum();
        let content = count as f32 * row as f32;
        let top = self.area(r, Area::Problems, content);
        let old = g.push_clip(r);
        let mut y = r.y - top as i32;
        for (id, name, path) in docs {
            let b = rect(r.x, y, r.w, row);
            let icon = self.icon_of(Path::new(&name));
            self.file_icon(g, rect(b.x + self.px(14.0), b.y, self.px(18.0), row), icon, fore);
            let n = self.docs[&id].problems.len();
            let e = self.ui(g, rect(b.x + self.px(38.0), b.y, b.w, row), &name, fore);
            self.badge(g, e + self.px(34.0), b, &n.to_string());
            y += row;
            let list: Vec<_> = self.docs[&id].problems.iter().map(|p| (p.start, p.severity, p.message.replace('\n', " "), p.source.clone())).collect();
            for (at, sev, msg, src) in list {
                let b = rect(r.x, y, r.w, row);
                y += row;
                if b.bottom() <= r.y || b.y >= r.bottom() {
                    continue;
                }
                let path = path.clone();
                let hot = self.hit(b.and(&r), "", move |app| {
                    if let Some(p) = &path {
                        app.open(p);
                    }
                    app.select(crate::doc::Sel::at(at), true);
                });
                if hot {
                    g.fill(b, self.color("list.hoverBackground"));
                }
                let (icon, c) = severity(sev);
                g.icon(Family::Icons, self.cfg.ui, rect(b.x + self.px(34.0), b.y, self.px(20.0), row), icon, self.color(c));
                let l = self.docs[&id].line_of(at);
                let e = self.ui(g, rect(b.x + self.px(60.0), b.y, b.w - self.px(260.0), row), &msg, fore);
                self.small(g, rect(e + self.px(10.0), b.y, (b.right() - e - self.px(12.0)).max(0), row), &format!("{src}  Ln {}", l + 1), with_alpha(fore, 150));
            }
        }
        g.set_clip(old);
        self.bar(g, r, Area::Problems, top, content);
    }

    fn references_view(&mut self, g: &mut Gfx, r: Rect) {
        let row = self.row_h();
        let refs = self.refs.clone();
        let count: usize = refs.iter().map(|x| 1 + x.1.len()).sum();
        let content = count as f32 * row as f32;
        let top = self.area(r, Area::References, content);
        let old = g.push_clip(r);
        let fore = self.color("foreground");
        let mut y = r.y - top as i32;
        for (path, hits) in refs {
            self.file_icon(g, rect(r.x + self.px(14.0), y, self.px(18.0), row), self.icon_of(&path), fore);
            self.name_and_dir(g, rect(r.x + self.px(38.0), y, r.w - self.px(50.0), row), &search::relative(&self.folders, &path, false).replace('\\', "/"), fore);
            y += row;
            for (l, col, text) in hits {
                let b = rect(r.x, y, r.w, row);
                y += row;
                if b.bottom() <= r.y || b.y >= r.bottom() {
                    continue;
                }
                let p = path.clone();
                if self.hit(b.and(&r), "", move |app| app.open_at(&p, Some((l, col)), app.clicks < 2)) {
                    g.fill(b, self.color("list.hoverBackground"));
                }
                self.small(g, rect(b.x + self.px(20.0), b.y, self.px(50.0), row), &(l + 1).to_string(), with_alpha(fore, 140));
                g.text_in(Family::Mono, 0, self.cfg.ui, rect(b.x + self.px(74.0), b.y, b.w - self.px(84.0), row), &text, fore);
            }
        }
        g.set_clip(old);
        self.bar(g, r, Area::References, top, content);
    }

    // --- the terminal ---

    fn term_color(&self, c: TermColor, back: bool, bold: bool) -> u32 {
        match c {
            TermColor::Spec(c) => u32::from_be_bytes([255, c.r, c.g, c.b]),
            TermColor::Indexed(i) => match i {
                0..=15 => self.color(ANSI[i as usize]),
                16..=231 => {
                    let i = i - 16;
                    let v = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
                    u32::from_be_bytes([255, v(i / 36), v(i / 6 % 6), v(i % 6)])
                }
                _ => {
                    let v = 8 + 10 * (i - 232);
                    u32::from_be_bytes([255, v, v, v])
                }
            },
            TermColor::Named(n) => match n as usize {
                n @ 0..=7 => self.color(ANSI[if bold { n + 8 } else { n }]),
                n @ 8..=15 => self.color(ANSI[n]),
                n if n == NamedColor::Background as usize => self.color("terminal.background"),
                n if n == NamedColor::Foreground as usize => self.color("terminal.foreground"),
                n if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&n) => self.color(ANSI[n - NamedColor::DimBlack as usize]),
                _ => self.color(if back { "terminal.background" } else { "terminal.foreground" }),
            },
        }
    }

    fn draw_terminal(&mut self, g: &mut Gfx, r: Rect) {
        let back = self.color("terminal.background") | 0xff000000;
        g.fill(r, back);
        let pad = self.px(12.0);
        let inner = rect(r.x + pad, r.y + self.px(4.0), r.w - pad - self.px(14.0), r.h - self.px(8.0));
        let size = self.cfg.term_font;
        let cw = g.advance(Family::Mono, size, '0');
        let lh = self.cfg.term_line;
        let grid = crate::term::Size { cols: ((inner.w as f32 / cw) as usize).max(2), rows: ((inner.h / lh) as usize).max(1) };
        let busy = matches!(self.drag, Some(Drag::PanelHeight | Drag::SideWidth));
        if self.term >= self.terms.len() {
            return;
        }
        // The program inside only hears of the new size when the mouse lets go.
        if !busy {
            for t in &mut self.terms {
                t.resize(grid);
            }
        }
        let t = &self.terms[self.term];
        let shared = t.term.clone();
        let ended = t.ended;
        let term = shared.lock();
        let (history, offset) = (term.grid().history_size(), term.grid().display_offset());
        let content = (history + grid.rows) as f32 * lh as f32;
        // Clamped to the last whole row, so that the bar ends at the bottom.
        let top = (history - offset) as f32 * lh as f32;
        self.areas.push((r, Area::Terminal));
        self.hit(r, "", |app| {
            app.focus = Focus::Terminal;
            app.wake_caret();
            app.terminal_click();
        });
        self.hit_right(|app| {
            app.focus = Focus::Terminal;
            let text = app.terms.get(app.term).and_then(|t| t.selected());
            let m = vec![
                entry("Copy", "Ctrl+C", move |app| {
                    if let Some(t) = &text {
                        app.set_clipboard(t, false);
                    }
                }),
                entry("Paste", "Ctrl+V", |app| {
                    if let (Some(t), Some((s, _))) = (app.terms.get(app.term), win::clipboard(app.hwnd)) {
                        t.paste(&s);
                    }
                }),
                line(),
                entry("Clear", "", |app| app.run("workbench.action.terminal.clear")),
                entry("New Terminal", "", |app| app.new_terminal(None)),
                entry("Close Terminal", "", |app| app.run("workbench.action.terminal.kill")),
            ];
            app.popup(m);
        });
        self.hit_cursor(win::Cursor::Text);
        let old = g.push_clip(r);
        let (asc, fh) = g.metrics(Family::Mono, size);
        let view = term.renderable_content();
        let cursor = view.cursor;
        let sel_color = self.color("terminal.selectionBackground");
        let selection = view.selection;
        for cell in view.display_iter {
            let row = cell.point.line.0 + offset as i32;
            let y = inner.y + row * lh;
            if y + lh <= g.clip().y || y >= g.clip().bottom() {
                continue;
            }
            let x0 = inner.x as f32 + cell.point.column.0 as f32 * cw;
            let wide = if cell.flags.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };
            let b = rect(x0.round() as i32, y, (x0 + cw * wide).round() as i32 - x0.round() as i32, lh);
            let bold = cell.flags.contains(Flags::BOLD);
            let (mut fg, mut bg) = (self.term_color(cell.fg, false, bold), self.term_color(cell.bg, true, false));
            if cell.flags.contains(Flags::INVERSE) {
                (fg, bg) = (bg | 0xff000000, fg);
            }
            if cell.flags.contains(Flags::DIM) {
                fg = with_alpha(fg, 150);
            }
            if bg | 0xff000000 != back {
                g.fill(b, bg);
            }
            if selection.is_some_and(|s| s.contains(cell.point)) {
                g.fill(b, sel_color);
            }
            let c = cell.c;
            if c != ' ' && !cell.flags.intersects(Flags::HIDDEN | Flags::WIDE_CHAR_SPACER) && !box_char(g, b, c, fg, self.px(1.0).max(1)) {
                let style = if bold { BOLD } else { 0 } | if cell.flags.contains(Flags::ITALIC) { ITALIC } else { 0 };
                let base = (y as f32 + (lh as f32 - fh) / 2.0 + asc).round() as i32;
                g.char(Family::Mono, style, size, x0, base, c, fg);
            }
            if cell.flags.intersects(Flags::ALL_UNDERLINES) {
                g.fill(rect(b.x, b.bottom() - self.px(3.0), b.w, self.px(1.0).max(1)), fg);
            }
            if cell.flags.contains(Flags::STRIKEOUT) {
                g.fill(rect(b.x, b.y + lh / 2, b.w, self.px(1.0).max(1)), fg);
            }
        }
        if ended.is_none() && cursor.shape != CursorShape::Hidden {
            let Point { line, column } = cursor.point;
            let row = line.0 + offset as i32;
            let c = rect((inner.x as f32 + column.0 as f32 * cw).round() as i32, inner.y + row * lh, cw.round() as i32, lh);
            let focus = self.focus == Focus::Terminal && self.active;
            let color = self.color("terminalCursor.foreground");
            if row >= 0 && (row as usize) < grid.rows {
                let c = match cursor.shape {
                    CursorShape::Beam => rect(c.x, c.y, self.px(1.6).max(1), c.h),
                    CursorShape::Underline => rect(c.x, c.bottom() - self.px(3.0), c.w, self.px(2.0)),
                    _ => c,
                };
                if focus {
                    self.caret = Some(c);
                    if self.caret_on {
                        g.fill(c, with_alpha(color, 170));
                    }
                } else {
                    g.frame(c, with_alpha(color, 130));
                }
            }
        }
        drop(term);
        g.set_clip(old);
        self.bar(g, r, Area::Terminal, top, content);
    }

    /// Column, row and whether the right half of the cell is meant.
    fn term_place(&mut self) -> Option<(usize, usize, bool)> {
        let r = self.areas.iter().find(|a| a.1 == Area::Terminal)?.0;
        let g = self.gfx.as_mut()?;
        let cw = g.advance(Family::Mono, self.cfg.term_font, '0');
        let x = (self.mouse.0 - r.x - self.px(12.0)).max(0) as f32 / cw;
        let y = (self.mouse.1 - r.y - self.px(4.0)).max(0) / self.cfg.term_line;
        let rows = self.terms.get(self.term)?.size.rows;
        Some((x as usize, (y as usize).min(rows - 1), x.fract() > 0.5))
    }

    fn terminal_click(&mut self) {
        let Some((col, row, right)) = self.term_place() else { return };
        let ctrl = self.mods.0;
        let clicks = self.clicks;
        let Some(t) = self.terms.get(self.term) else { return };
        if ctrl {
            let text = t.row_text(row);
            return self.open_from_text(&text, col);
        }
        t.select(col, row, right, clicks);
        self.drag = Some(Drag::Terminal);
    }

    pub fn terminal_drag(&mut self) {
        let Some((col, row, right)) = self.term_place() else { return };
        if let Some(t) = self.terms.get(self.term) {
            t.select_to(col, row, right);
        }
    }

    /// Opens a link or a `file:line:column` at a place in a line of output.
    fn open_from_text(&mut self, text: &str, at: usize) {
        let c: Vec<char> = text.chars().collect();
        let end = |c: &char| c.is_whitespace() || "\"'()<>[]|".contains(*c);
        let at = at.min(c.len().saturating_sub(1));
        let a = c[..at].iter().rposition(end).map_or(0, |i| i + 1);
        let b = c[at..].iter().position(end).map_or(c.len(), |i| at + i);
        let w: String = c[a..b.max(a)].iter().collect();
        let w = w.trim_end_matches([',', '.', ':', ';']);
        if w.starts_with("http://") || w.starts_with("https://") {
            return win::open_external(w);
        }
        let mut parts: Vec<&str> = w.split(':').collect();
        let mut nums = vec![];
        while parts.len() > 1
            && let Some(n) = parts.last().and_then(|p| p.parse::<usize>().ok())
        {
            nums.insert(0, n);
            parts.pop();
        }
        let file = PathBuf::from(parts.join(":"));
        let here = self.terms.get(self.term).and_then(|t| t.dir.clone());
        let dirs = here.into_iter().chain(self.pio_current().map(|p| p.dir.clone())).chain(self.folders.iter().cloned());
        let found = std::iter::once(file.clone()).filter(|f| f.is_absolute()).chain(dirs.map(|d| d.join(&file))).find(|f| f.is_file());
        if let Some(f) = found {
            let at = nums.first().map(|l| (l.saturating_sub(1), nums.get(1).map_or(0, |c| c.saturating_sub(1))));
            self.open_at(&f, at, false);
        }
    }
}

pub fn severity(s: Severity) -> (u32, &'static str) {
    match s {
        Severity::Error => (0xea87, "editorError.foreground"),
        Severity::Warning => (0xea6c, "editorWarning.foreground"),
        _ => (0xea74, "editorInfo.foreground"),
    }
}

/// Lines and blocks fill their cell, which glyphs would not. False for other characters.
fn box_char(g: &mut Gfx, b: Rect, c: char, color: u32, thin: i32) -> bool {
    // Arms to the left, right, up and down.
    let arms = match c {
        '─' | '━' | '╌' | '┄' => 0b1100,
        '│' | '┃' | '╎' | '┆' => 0b0011,
        '┌' | '┏' | '╭' => 0b0101,
        '┐' | '┓' | '╮' => 0b1001,
        '└' | '┗' | '╰' => 0b0110,
        '┘' | '┛' | '╯' => 0b1010,
        '├' | '┣' => 0b0111,
        '┤' | '┫' => 0b1011,
        '┬' | '┳' => 0b1101,
        '┴' | '┻' => 0b1110,
        '┼' | '╋' => 0b1111,
        '█' => {
            g.fill(b, color);
            return true;
        }
        '▀' => {
            g.fill(rect(b.x, b.y, b.w, b.h / 2), color);
            return true;
        }
        '▁'..='▇' => {
            let h = b.h * (c as i32 - '▁' as i32 + 1) / 8;
            g.fill(rect(b.x, b.bottom() - h, b.w, h), color);
            return true;
        }
        '▉'..='▏' => {
            g.fill(rect(b.x, b.y, b.w * ('▏' as i32 - c as i32 + 1) / 8, b.h), color);
            return true;
        }
        '▐' => {
            g.fill(rect(b.x + b.w / 2, b.y, b.w - b.w / 2, b.h), color);
            return true;
        }
        '░' | '▒' | '▓' => {
            g.fill(b, with_alpha(color, [64, 128, 192][(c as usize - '░' as usize).min(2)]));
            return true;
        }
        _ => return false,
    };
    let t = if "━┃┏┓┗┛┣┫┳┻╋".contains(c) { thin * 2 } else { thin };
    let (cx, cy) = (b.x + (b.w - t) / 2, b.y + (b.h - t) / 2);
    if arms & 8 != 0 {
        g.fill(rect(b.x, cy, cx - b.x, t), color);
    }
    if arms & 4 != 0 {
        g.fill(rect(cx + t, cy, b.right() - cx - t, t), color);
    }
    if arms & 2 != 0 {
        g.fill(rect(cx, b.y, t, cy - b.y), color);
    }
    if arms & 1 != 0 {
        g.fill(rect(cx, cy + t, t, b.bottom() - cy - t), color);
    }
    g.fill(rect(cx, cy, t, t), color);
    true
}
