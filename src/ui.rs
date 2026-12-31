//! The window around the text: title bar, side strips, tabs, status bar, menus, palette, and the mouse.

use crate::{
    app::*,
    bg,
    gfx::{Family, Gfx, Rect, rect},
    icons::Icon,
    keys, search,
    theme::{BOLD, ITALIC, over, with_alpha},
    web, win,
};
use std::{path::Path, rc::Rc};

pub const MENUS: &[(&str, &[&str])] = &[
    (
        "File",
        &[
            "workbench.action.files.newUntitledFile",
            "workbench.action.newWindow",
            "-",
            "workbench.action.files.openFile",
            "workbench.action.files.openFolder",
            "codeStudio.openProject",
            "codeStudio.view.projects",
            "git.clone",
            "workbench.action.addRootFolder",
            "workbench.action.saveWorkspaceAs",
            "-",
            "workbench.action.files.save",
            "workbench.action.files.saveAs",
            "workbench.action.files.saveAll",
            "workbench.action.toggleAutoSave",
            "-",
            "workbench.action.closeActiveEditor",
            "workbench.action.closeFolder",
            "workbench.action.quit",
        ],
    ),
    (
        "Edit",
        &[
            "undo",
            "redo",
            "-",
            "editor.action.clipboardCutAction",
            "editor.action.clipboardCopyAction",
            "editor.action.clipboardPasteAction",
            "-",
            "actions.find",
            "editor.action.startFindReplaceAction",
            "-",
            "workbench.view.search",
            "workbench.action.replaceInFiles",
            "-",
            "editor.action.rename",
            "editor.action.commentLine",
            "editor.action.formatDocument",
        ],
    ),
    (
        "View",
        &[
            "workbench.view.explorer",
            "workbench.view.scm",
            "codeStudio.view.projects",
            "codeStudio.view.media",
            "codeStudio.view.platformio",
            "codeStudio.view.agents",
            "codeStudio.openLlama",
            "workbench.view.extensions",
            "workbench.actions.view.problems",
            "-",
            "workbench.action.splitEditor",
            "markdown.showPreviewToSide",
            "codeStudio.openReadme",
            "-",
            "workbench.action.zoomIn",
            "workbench.action.zoomOut",
            "workbench.action.zoomReset",
            "-",
            "editor.action.toggleWordWrap",
            "editor.action.toggleMinimap",
        ],
    ),
    (
        "Run",
        &[
            "codeStudio.runFile",
            "codeStudio.debugFile",
            "codeStudio.runSettings",
            "workbench.action.tasks.runTask",
            "workbench.action.tasks.configure",
            "-",
            "platformio.build",
            "platformio.upload",
            "platformio.monitor",
        ],
    ),
    ("Terminal", &["workbench.action.terminal.new", "workbench.action.terminal.toggleTerminal", "workbench.action.terminal.clear", "workbench.action.terminal.kill", "-", "workbench.action.terminal.selectDefaultShell"]),
    ("Help", &["workbench.action.showCommands", "-", "codeStudio.restartServers", "workbench.action.reloadWindow"]),
];

/// Where the text of a text box was drawn.
pub struct TextBox {
    r: Rect,
    rows: Vec<(usize, usize)>,
    size: f32,
    line: i32,
}

/// Room for the cross that empties a text box.
pub const CLEAR: f32 = 20.0;

/// The icons at the left: name in the settings, view, icon, label, tip, and the command that also moves the keyboard there.
pub const BAR: [(&str, Option<Side>, u32, &str, &str, &str); 11] = [
    ("explorer", Some(Side::Files), 0xeaf0, "Explorer", "Explorer (Ctrl+Shift+E)", "workbench.view.explorer"),
    ("search", Some(Side::Search), 0xea6d, "Search", "Search (Ctrl+Shift+F)", "workbench.view.search"),
    ("git", Some(Side::Git), 0xea68, "Source Control", "Source Control (Ctrl+Shift+G)", "workbench.view.scm"),
    ("projects", Some(Side::Projects), 0xebdf, "Project Manager", "Project Manager (Ctrl+Alt+R)", "codeStudio.view.projects"),
    ("platformio", Some(Side::Pio), 0xec19, "PlatformIO", "PlatformIO (Ctrl+Alt+P)", "codeStudio.view.platformio"),
    ("agents", Some(Side::Agents), 0xec20, "AI Agents", "AI Agents (Ctrl+Alt+A)", "codeStudio.view.agents"),
    ("media", Some(Side::Media), 0xeaea, "Pictures and Videos", "Pictures and videos: make icons and GIFs", "codeStudio.view.media"),
    ("extensions", Some(Side::Extensions), 0xeae6, "Extensions", "Extensions (Ctrl+Shift+X)", "workbench.view.extensions"),
    ("llama", None, 0xec4f, "llama-ui", "llama-ui: chat with the model on this computer. Right click to stop its server", "codeStudio.openLlama"),
    ("github", None, 0xea84, "GitHub", "Your page on GitHub", "codeStudio.openGithub"),
    ("portfolio", None, 0xeaac, "Portfolio", "Your portfolio", "codeStudio.openPortfolio"),
];

/// The order of `BAR` with the names the user has put in order. One that is missing there comes after the one it usually follows.
pub fn bar_order(names: &[String]) -> Vec<usize> {
    let mut all: Vec<usize> = vec![];
    for i in names.iter().filter_map(|n| BAR.iter().position(|b| b.0 == n)) {
        if !all.contains(&i) {
            all.push(i);
        }
    }
    for i in 0..BAR.len() {
        if !all.contains(&i) {
            let at = i.checked_sub(1).and_then(|p| all.iter().position(|x| *x == p)).map_or(0, |p| p + 1);
            all.insert(at, i);
        }
    }
    all
}

pub fn cmd(id: &'static str) -> Run {
    Rc::new(move |app: &mut App| app.run(id))
}

/// Breaks text into rows of at most `w` pixels.
pub fn wrap(g: &mut Gfx, family: Family, size: f32, text: &str, w: i32) -> Vec<String> {
    let mut out = vec![];
    for line in text.split('\n') {
        let (mut row, mut width, mut gap) = (String::new(), 0.0, None);
        for c in line.chars() {
            let a = g.advance(family, size, if c == '\t' { ' ' } else { c });
            if width + a > w as f32 && !row.is_empty() {
                let rest = match gap {
                    Some(i) if i < row.len() => row.split_off(i),
                    _ => String::new(),
                };
                out.push(std::mem::replace(&mut row, rest));
                width = g.measure(family, 0, size, &row) as f32;
                gap = None;
            }
            row.push(if c == '\t' { ' ' } else { c });
            width += a;
            if c == ' ' {
                gap = Some(row.len());
            }
        }
        out.push(row);
    }
    out
}

impl App {
    // --- pieces that every part uses ---

    pub fn hovers(&self, r: Rect) -> bool {
        let (x, y) = self.mouse;
        r.has(x, y) && self.drag.is_none() && (self.floating || !self.over.iter().any(|o| o.has(x, y)))
    }

    /// Something that can be clicked. True while the mouse is on it.
    pub fn hit(&mut self, r: Rect, tip: &str, f: impl Fn(&mut App) + 'static) -> bool {
        self.hits.push(Hit { r, left: Some(Rc::new(f)), right: None, tip: tip.into(), cursor: win::Cursor::Arrow });
        self.hovers(r)
    }

    pub fn hit_right(&mut self, f: impl Fn(&mut App) + 'static) {
        if let Some(h) = self.hits.last_mut() {
            h.right = Some(Rc::new(f));
        }
    }

    pub fn hit_cursor(&mut self, c: win::Cursor) {
        if let Some(h) = self.hits.last_mut() {
            h.cursor = c;
        }
    }

    /// Keeps clicks from what is below.
    pub fn block(&mut self, r: Rect) {
        self.over_next.push(r);
        self.hits.push(Hit { r, left: None, right: None, tip: String::new(), cursor: win::Cursor::Arrow });
    }

    pub fn button(&mut self, g: &mut Gfx, r: Rect, icon: u32, tip: &str, color: u32, f: impl Fn(&mut App) + 'static) {
        if self.hit(r, tip, f) {
            g.round(r.inset(self.px(2.0)), self.px(5.0), with_alpha(color, 32));
        }
        let size = self.cfg.ui * 1.12;
        g.icon(Family::Icons, size, r, icon, color);
    }

    pub fn ui(&self, g: &mut Gfx, r: Rect, text: &str, color: u32) -> i32 {
        g.text_in(Family::Ui, 0, self.cfg.ui, r, text, color)
    }

    pub fn small(&self, g: &mut Gfx, r: Rect, text: &str, color: u32) -> i32 {
        g.text_in(Family::Ui, 0, self.cfg.small, r, text, color)
    }

    /// Text with some of its chars emphasised.
    pub fn marked(&self, g: &mut Gfx, r: Rect, text: &str, marks: &[usize], color: u32, strong: u32) -> i32 {
        if marks.is_empty() {
            return self.ui(g, r, text, color);
        }
        let (asc, h) = g.metrics(Family::Ui, self.cfg.ui);
        let base = (r.y as f32 + (r.h as f32 - h) / 2.0 + asc).round() as i32;
        let old = g.push_clip(r);
        let mut x = r.x as f32;
        for (i, c) in text.chars().enumerate() {
            let on = marks.contains(&i);
            x += g.char(Family::Ui, if on { BOLD } else { 0 }, self.cfg.ui, x, base, c, if on { strong } else { color });
        }
        g.set_clip(old);
        x.ceil() as i32
    }

    pub fn file_icon(&self, g: &mut Gfx, r: Rect, i: Option<Icon>, color: u32) {
        let size = self.px(17.0);
        match i {
            Some(Icon::Font(c, col, s)) => g.icon(Family::Files, self.cfg.ui * s.clamp(1.0, 1.5), r, c, col.unwrap_or(color)),
            Some(Icon::Picture(p)) => {
                if let Some(p) = g.picture(&p, size) {
                    g.draw(&p, r.x + (r.w - p.w) / 2, r.y + (r.h - p.h) / 2);
                }
            }
            None => {}
        }
    }

    pub fn icon_of(&self, p: &Path) -> Option<Icon> {
        let name = file_name(p);
        let lang = self.index.language_of(&name, "", self.settings.get("files.associations"));
        self.icons.file(&name, &lang, !self.reg.theme.dark)
    }

    pub fn badge(&self, g: &mut Gfx, right: i32, r: Rect, text: &str) -> i32 {
        let w = (g.measure(Family::Ui, 0, self.cfg.small, text) + self.px(10.0)).max(self.px(20.0));
        let h = self.px(19.0);
        let b = rect(right - w, r.y + (r.h - h) / 2, w, h);
        g.round(b, h / 2, self.color("badge.background"));
        let tw = g.measure(Family::Ui, 0, self.cfg.small, text);
        self.small(g, rect(b.x + (w - tw) / 2, b.y, w, h), text, self.color("badge.foreground"));
        b.x
    }

    /// A push button as wide as `r`.
    pub fn push_button(&mut self, g: &mut Gfx, r: Rect, text: &str, main: bool, f: impl Fn(&mut App) + 'static) {
        let hot = self.hit(r, "", f);
        let (b, t) = if main { (self.color(if hot { "button.hoverBackground" } else { "button.background" }), self.color("button.foreground")) } else { (self.color("button.secondaryBackground"), self.color("button.secondaryForeground")) };
        g.round(r, self.px(4.0), b);
        let w = g.measure(Family::Ui, 0, self.cfg.ui, text).min(r.w - self.px(8.0));
        self.ui(g, rect(r.x + (r.w - w) / 2, r.y, w + 2, r.h), text, t);
    }

    /// A button that can't be pressed now.
    pub fn dead_button(&mut self, g: &mut Gfx, r: Rect, text: &str) {
        self.block(r);
        g.round(r, self.px(4.0), with_alpha(self.color("button.background"), 110));
        let w = g.measure(Family::Ui, 0, self.cfg.ui, text).min(r.w - self.px(8.0));
        self.ui(g, rect(r.x + (r.w - w) / 2, r.y, w + 2, r.h), text, with_alpha(self.color("button.foreground"), 170));
    }

    // --- scrolling ---

    /// Notes a place that scrolls and says how far down it is.
    pub fn area(&mut self, r: Rect, a: Area, content: f32) -> f32 {
        self.areas.push((r, a));
        let top = self.scroll.entry(a).or_default();
        *top = top.min(content - r.h as f32).max(0.0);
        top.round()
    }

    pub fn bar(&mut self, g: &mut Gfx, track: Rect, a: Area, top: f32, content: f32) {
        if content <= track.h as f32 || track.h <= 0 {
            return;
        }
        let w = self.px(12.0);
        let t = rect(track.right() - w, track.y, w, track.h);
        let h = (track.h as f32 * track.h as f32 / content).max(self.px(28.0) as f32);
        let y = t.y as f32 + (t.h as f32 - h) * top / (content - track.h as f32);
        let thumb = rect(t.x, y.round() as i32, w, h as i32);
        let dragged = matches!(&self.drag, Some(Drag::Bar { area, .. }) if *area == a);
        let near = self.hovers(track);
        let hot = self.hit(t, "", move |app| {
            let my = app.mouse.1;
            let grab = if thumb.has(thumb.x, my) { my - thumb.y } else { thumb.h / 2 };
            app.drag = Some(Drag::Bar { area: a, grab, track: t, content });
            app.dragged();
        });
        if near || dragged || matches!(a, Area::Editor(_)) {
            let key = if dragged { "scrollbarSlider.activeBackground" } else if hot { "scrollbarSlider.hoverBackground" } else { "scrollbarSlider.background" };
            g.fill(thumb, self.color(key));
        }
    }

    pub fn scroll_by(&mut self, a: Area, by: f32) {
        match a {
            Area::Editor(i) => {
                let Some(g) = self.groups.get_mut(i) else { return };
                let (h, active, line) = (g.text.h as f32, g.active, self.cfg.line as f32);
                match g.tabs.get_mut(active).map(|t| &mut t.body) {
                    Some(Body::Text(v)) => {
                        let max = (v.rows() as f32 * line - line).max(0.0);
                        v.top = (v.top + by).clamp(0.0, max);
                    }
                    Some(Body::Diff(d)) => d.top = (d.top + by).clamp(0.0, (d.rows.len() as f32 * line - h / 2.0).max(0.0)),
                    _ => {}
                }
                self.tip = None;
            }
            Area::Terminal => {
                if let Some(t) = self.terms.get(self.term) {
                    self.wheel_rest -= by / self.cfg.term_line as f32;
                    let n = self.wheel_rest.trunc();
                    self.wheel_rest -= n;
                    t.scroll(n as i32);
                }
            }
            _ => *self.scroll.entry(a).or_default() += by,
        }
        self.redraw();
    }

    pub fn wheel(&mut self, x: i32, y: i32, notches: f32, across: bool) {
        self.mouse = (x, y);
        if self.menu.is_some() {
            return;
        }
        if self.mods.0 && !across {
            return self.run(if notches > 0.0 { "workbench.action.zoomIn" } else { "workbench.action.zoomOut" });
        }
        let Some((_, a)) = self.areas.iter().rev().find(|a| a.0.has(x, y)).copied() else { return };
        if let Area::Tabs(i) = a {
            let by = (if across { notches } else { -notches }) * self.px(120.0) as f32;
            if let Some(g) = self.groups.get_mut(i) {
                // The end is kept when the tabs are drawn.
                g.tab_scroll = (g.tab_scroll + by as i32).max(0);
            }
            return self.redraw();
        }
        let step = 3.0 * if a == Area::Terminal { self.cfg.term_line } else if matches!(a, Area::Editor(_)) { self.cfg.line } else { self.px(26.0) } as f32;
        if let (Area::Editor(i), true) = (a, across || self.mods.1) {
            let by = if across { notches } else { -notches } * step;
            let Some(g) = self.groups.get_mut(i) else { return };
            match g.tabs.get_mut(g.active).map(|t| &mut t.body) {
                Some(Body::Text(v)) => v.left = (v.left + by).max(0.0),
                Some(Body::Diff(d)) => d.across = (d.across + by).max(0.0),
                _ => {}
            }
            return self.redraw();
        }
        self.scroll_by(a, -notches * step);
    }

    // --- text boxes ---

    /// Draws a text box and returns its height.
    pub fn input(&mut self, g: &mut Gfx, r: Rect, f: Field, hint: &str) {
        let on = self.focus == Focus::Field(f);
        let pad = self.px(7.0);
        let line = self.px(22.0);
        let border = if on { self.color("focusBorder") } else { let b = self.color("input.border"); if b >> 24 == 0 { with_alpha(self.color("input.foreground"), 40) } else { b } };
        let back = self.color("input.background");
        let back = if back >> 24 == 255 { back } else { over(back, self.color("sideBar.background") | 0xff000000) };
        g.round_frame(r, self.px(4.0), border, back);
        let size = self.cfg.ui;
        let i = self.inputs.entry(f).or_default().clone();
        // At the right end: the switches of a search, and before them the cross that empties the box.
        let switches = if matches!(f, Field::Find | Field::Search) { self.px(76.0) } else { 0 };
        let clear = self.px(CLEAR);
        let inner = rect(r.x + pad, r.y, r.w - 2 * pad - switches - clear, r.h);
        let rows = if f == Field::Commit { self.input_rows(g, &i.text, inner.w) } else { vec![(0, i.text.len())] };
        let top = if f == Field::Commit { r.y + pad - self.px(2.0) } else { r.y + (r.h - line) / 2 };
        let old = g.push_clip(rect(inner.x - 1, r.y + 1, inner.w + 2, r.h - 2));
        let (asc, h) = g.metrics(Family::Ui, size);
        let (a, b) = i.range();
        if i.text.is_empty() {
            self.ui(g, rect(inner.x, top, inner.w, line), hint, self.color("input.placeholderForeground"));
        }
        let color = self.color("input.foreground");
        let mut scroll = i.scroll;
        if f != Field::Commit {
            // Keep the caret inside.
            let cx: f32 = i.text[..i.caret].iter().map(|c| g.advance(Family::Ui, size, *c)).sum();
            scroll = scroll.min(cx as i32).max(cx as i32 - inner.w + 2).max(0);
            if let Some(i) = self.inputs.get_mut(&f) {
                i.scroll = scroll;
            }
        }
        for (n, (from, to)) in rows.iter().enumerate() {
            let y = top + n as i32 * line;
            let base = (y as f32 + (line as f32 - h) / 2.0 + asc).round() as i32;
            let mut x = (inner.x - scroll) as f32;
            for k in *from..=*to {
                if on && k == i.caret && (k < *to || n + 1 == rows.len() || rows[n + 1].0 > *to) {
                    let c = rect(x as i32, y + self.px(2.0), self.px(1.4).max(1), line - self.px(4.0));
                    self.caret = Some(c);
                    if self.caret_on {
                        g.fill(c, color);
                    }
                }
                if k == *to {
                    break;
                }
                let c = i.text[k];
                let w = g.advance(Family::Ui, size, c);
                if on && k >= a && k < b {
                    g.fill(rect(x as i32, y, (x + w) as i32 - x as i32, line), self.color("editor.selectionBackground"));
                }
                g.char(Family::Ui, 0, size, x, base, c, color);
                x += w;
            }
        }
        g.set_clip(old);
        self.boxes.insert(f, TextBox { r: rect(inner.x, top, inner.w, r.h), rows, size, line });
        self.hit(r, "", move |app| {
            app.focus_field(f);
            let at = app.input_at(f);
            let shift = app.mods.1;
            let n = app.clicks;
            if let Some(i) = app.inputs.get_mut(&f) {
                i.caret = at;
                if !shift {
                    i.anchor = at;
                }
                if n == 2 {
                    let word = |c: &char| crate::doc::is_word(*c);
                    i.anchor = i.text[..at].iter().rposition(|c| !word(c)).map_or(0, |p| p + 1);
                    i.caret = i.text[at..].iter().position(|c| !word(c)).map_or(i.text.len(), |p| at + p);
                } else if n > 2 {
                    (i.anchor, i.caret) = (0, i.text.len());
                }
            }
            if n < 2 {
                app.drag = Some(Drag::Input(f));
            }
        });
        self.hit_cursor(win::Cursor::Text);
        if !i.text.is_empty() {
            let s = self.px(20.0);
            let b = rect(inner.right() + pad / 2, if f == Field::Commit { r.y + self.px(5.0) } else { r.y + (r.h - s) / 2 }, s, s);
            self.button(g, b, 0xea76, "Clear", with_alpha(color, if on { 200 } else { 130 }), move |app| {
                app.focus_field(f);
                if let Some(i) = app.inputs.get_mut(&f) {
                    (i.anchor, i.caret) = (0, i.text.len());
                }
                app.put(f, "");
                if f == Field::Extensions && !app.market.is_empty() {
                    app.market.clear();
                }
            });
        }
    }

    pub fn input_rows(&self, g: &mut Gfx, text: &[char], w: i32) -> Vec<(usize, usize)> {
        let mut rows = vec![];
        let (mut from, mut x, mut gap) = (0, 0.0, None);
        for (i, c) in text.iter().enumerate() {
            if *c == '\n' {
                rows.push((from, i));
                (from, x, gap) = (i + 1, 0.0, None);
                continue;
            }
            let a = g.advance(Family::Ui, self.cfg.ui, *c);
            if x + a > w as f32 && i > from {
                let cut = gap.filter(|g| *g > from).unwrap_or(i);
                rows.push((from, cut));
                x = text[cut..i].iter().map(|c| g.advance(Family::Ui, self.cfg.ui, *c)).sum();
                (from, gap) = (cut, None);
            }
            x += a;
            if *c == ' ' {
                gap = Some(i + 1);
            }
        }
        rows.push((from, text.len()));
        rows
    }

    /// The char under the mouse in a text box.
    fn input_at(&mut self, f: Field) -> usize {
        let (Some(b), Some(i), Some(g)) = (self.boxes.get(&f), self.inputs.get(&f), &mut self.gfx) else { return 0 };
        let row = ((self.mouse.1 - b.r.y) / b.line).clamp(0, b.rows.len() as i32 - 1) as usize;
        let (from, to) = b.rows[row];
        let mut x = (b.r.x - i.scroll) as f32;
        for k in from..to.min(i.text.len()) {
            let w = g.advance(Family::Ui, b.size, i.text[k]);
            if x + w / 2.0 > self.mouse.0 as f32 {
                return k;
            }
            x += w;
        }
        to.min(i.text.len())
    }

    // --- the frame ---

    pub fn paint(&mut self, dirty: Rect) {
        let Some(mut g) = self.gfx.take() else { return };
        let (w, h) = self.size;
        g.resize(w, h);
        g.set_clip(dirty);
        self.hits.clear();
        self.areas.clear();
        self.over_next.clear();
        self.tab_rects.clear();
        self.boxes.clear();
        self.floating = false;
        self.caret = None;
        let mut r = rect(0, 0, w, h);
        let title = r.cut_top(self.px(36.0));
        let status = r.cut_bottom(self.px(27.0));
        self.title_bar(&mut g, title);
        self.status_bar(&mut g, status);
        let strip = r.cut_left(self.px(50.0));
        self.activity(&mut g, strip);
        if let Some(s) = self.side {
            let w = self.px(self.side_w as f32).min(r.w - self.px(200.0)).max(self.px(120.0));
            let mut b = r.cut_left(w);
            let line = b.cut_right(1);
            g.fill(b, self.color("sideBar.background"));
            g.fill(line, over(self.edge("sideBar.border"), self.color("sideBar.background") | 0xff000000));
            self.side_bar(&mut g, b, s);
            self.splitter(rect(line.x - self.px(3.0), r.y, self.px(6.0), r.h), win::Cursor::Across, || Drag::SideWidth);
        }
        if let Some(p) = self.panel {
            let h = if self.panel_big { r.h } else { self.px(self.panel_h as f32).clamp(self.px(90.0), (r.h - self.px(100.0)).max(self.px(90.0))) };
            let mut b = r.cut_bottom(h);
            let edge = b.cut_top(1);
            g.fill(b, self.color("panel.background") | 0xff000000);
            g.fill(edge, over(self.color("panel.border"), self.color("panel.background") | 0xff000000));
            self.draw_panel(&mut g, b, p);
            self.splitter(rect(b.x, edge.y - self.px(3.0), b.w, self.px(6.0)), win::Cursor::UpDown, || Drag::PanelHeight);
        }
        self.draw_groups(&mut g, r);
        self.floating = true;
        self.draw_suggest(&mut g);
        self.draw_tip(&mut g);
        self.draw_palette(&mut g);
        self.draw_menu(&mut g);
        self.draw_notes(&mut g, status.y);
        self.draw_drag(&mut g);
        self.over = std::mem::take(&mut self.over_next);
        self.floating = false;
        self.gfx = Some(g);
        self.place_webs();
    }

    pub fn edge(&self, key: &str) -> u32 {
        let c = self.color(key);
        if c >> 24 == 0 { self.color("panel.border") } else { c }
    }

    pub fn splitter(&mut self, r: Rect, c: win::Cursor, f: impl Fn() -> Drag + 'static) {
        self.hit(r, "", move |app| app.drag = Some(f()));
        self.hit_cursor(c);
    }

    /// Pages are windows of their own and cover what is drawn here, so they leave the places of menus,
    /// notifications and the like free.
    fn place_webs(&mut self) {
        // They disappear for what is dragged over them, and while their size changes. A press on the text is no reason:
        // a PDF would flicker with every click beside it.
        let away = matches!(self.drag, Some(Drag::Tab { moved: true, .. } | Drag::File { moved: true, .. } | Drag::SideWidth | Drag::PanelHeight | Drag::Split(_)));
        let mut all = vec![];
        for g in &self.groups {
            for (i, t) in g.tabs.iter().enumerate() {
                if let Body::Web(w) = &t.body {
                    let covers = |o: &Rect| { let a = o.and(&g.text); a.w > 0 && a.h > 0 };
                    let holes: Vec<Rect> = self.over.iter().filter(|o| covers(o)).map(|o| o.and(&g.text)).collect();
                    all.push((w.id, g.text, i == g.active && !away, i != g.active, holes));
                }
            }
        }
        for (id, r, show, sleep, holes) in all {
            if show && self.webs().any(|w| w.id == id && w.wait) {
                bg::post(move |app| app.start_web(id));
            }
            let place = (r, show, sleep, holes);
            if self.web_at.get(&id) != Some(&place) {
                web::place(id, r, show, sleep, &place.3);
                self.web_at.insert(id, place);
            }
        }
    }

    fn title_bar(&mut self, g: &mut Gfx, mut r: Rect) {
        let (back, fore) = if self.active { ("titleBar.activeBackground", "titleBar.activeForeground") } else { ("titleBar.inactiveBackground", "titleBar.inactiveForeground") };
        let (back, fore) = (self.color(back) | 0xff000000, self.color(fore));
        g.fill(r, back);
        let line = self.color("titleBar.border");
        g.fill(rect(r.x, r.bottom() - 1, r.w, 1), line);
        let whole = r;
        let logo = r.cut_left(self.px(44.0));
        g.icon(Family::Icons, self.cfg.ui * 1.2, logo, 0xeac4, self.color("textLink.foreground"));
        self.bar_x.clear();
        for (i, (name, _)) in MENUS.iter().enumerate() {
            let w = g.measure(Family::Ui, 0, self.cfg.ui, name) + self.px(18.0);
            let b = r.cut_left(w);
            self.bar_x.push((b.x, b.right()));
            let hot = self.hit(b, "", move |app| {
                if app.menu_was != Some(i) {
                    app.open_bar(i);
                }
            });
            if hot || self.menu.as_ref().is_some_and(|m| m.bar == Some(i)) {
                g.round(b.inset(self.px(4.0)), self.px(4.0), with_alpha(fore, 32));
            }
            self.ui(g, rect(b.x + self.px(9.0), b.y, w, b.h), name, fore);
        }
        let big = crate::is_maximized(self.hwnd);
        let bw = self.px(46.0);
        let close = r.cut_right(bw);
        let max = r.cut_right(bw);
        let min = r.cut_right(bw);
        self.max_button = max;
        if self.hit(close, "", |app| crate::quit(app)) {
            g.fill(close, 0xffe81123);
            g.icon(Family::Icons, self.cfg.ui, close, 0xeab8, 0xffffffff);
        } else {
            g.icon(Family::Icons, self.cfg.ui, close, 0xeab8, fore);
        }
        for (b, icon) in [(max, if big { 0xeabb } else { 0xeab9 }), (min, 0xeaba)] {
            if self.hovers(b) {
                g.fill(b, with_alpha(fore, 32));
            }
            g.icon(Family::Icons, self.cfg.ui, b, icon, fore);
        }
        self.hit(min, "", |app| crate::minimize(app.hwnd));
        r.cut_right(self.px(8.0));
        let b = r.cut_right(self.px(32.0));
        self.button(g, b, if self.panel.is_some() { 0xebf2 } else { 0xec01 }, "Panel (Ctrl+J)", fore, |app| app.run("workbench.action.togglePanel"));
        // The title in the middle opens files, like in VS Code.
        let text = self.title();
        let w = (g.measure(Family::Ui, 0, self.cfg.ui, &text) + self.px(56.0)).max(self.px(260.0)).min(r.w - self.px(20.0));
        if w > self.px(120.0) {
            let x = (whole.w / 2 - w / 2).max(r.x + self.px(10.0)).min(r.right() - w);
            let b = rect(x, r.y + self.px(6.0), w, r.h - self.px(12.0));
            let hot = self.hit(b, "Go to file (Ctrl+P)", |app| app.palette(""));
            g.round_frame(b, self.px(5.0), over(with_alpha(fore, 50), back), over(with_alpha(fore, if hot { 30 } else { 14 }), back));
            let tw = g.measure(Family::Ui, 0, self.cfg.ui, &text).min(b.w - self.px(40.0));
            let x = b.x + (b.w - tw - self.px(22.0)) / 2;
            g.icon(Family::Icons, self.cfg.ui, rect(x, b.y, self.px(18.0), b.h), 0xea6d, with_alpha(fore, 180));
            self.ui(g, rect(x + self.px(22.0), b.y, tw + 1, b.h), &text, fore);
        }
    }

    pub fn open_bar(&mut self, i: usize) {
        let items = MENUS[i].1.iter().map(|id| if *id == "-" { MenuItem { label: String::new(), key: String::new(), run: None } } else { self.menu_cmd(id) }).collect();
        let x = self.bar_x.get(i).map_or(0, |b| b.0);
        self.menu = Some(Menu { items, at: (x, self.px(34.0)), sel: None, bar: Some(i) });
        self.redraw();
    }

    pub fn menu_cmd(&self, id: &'static str) -> MenuItem {
        let title = keys::COMMANDS.iter().find(|c| c.0 == id).map_or(id, |c| c.1);
        let mut label = title.split_once(": ").map_or(title, |t| t.1).to_string();
        if let Some(on) = self.state_of(id) {
            label += if on { ": Enabled" } else { ": Disabled" };
        }
        MenuItem { label, key: self.key_of(id), run: Some(cmd(id)) }
    }

    /// Opens a menu at the mouse.
    pub fn popup(&mut self, items: Vec<MenuItem>) {
        self.menu = Some(Menu { items, at: self.mouse, sel: None, bar: None });
        self.redraw();
    }

    fn activity(&mut self, g: &mut Gfx, mut r: Rect) {
        g.fill(r, self.color("activityBar.background") | 0xff000000);
        g.fill(rect(r.right() - 1, r.y, 1, r.h), self.color("activityBar.border"));
        let changes = self.repos.iter().map(|r| r.changes.len() + r.staged.len() + r.conflicts.len()).sum::<usize>();
        let foot = r.cut_bottom(self.px(48.0));
        self.hit(r, "", |_| ());
        self.hit_right(|app| app.bar_menu(None));
        self.icon_rects.clear();
        for item in self.cfg.bar.clone() {
            let (_, side, icon, _, tip, _) = BAR[item];
            let dragged = matches!(self.drag, Some(Drag::Icon { item: i, moved: true, .. }) if i == item);
            // One that is hidden still shows where one is.
            if self.cfg.bar_hidden.contains(&item) && (side.is_none() || self.side != side) {
                continue;
            }
            let b = r.cut_top(self.px(48.0));
            self.icon_rects.push((b, item));
            // A page is no view of the side bar, so it has no line at its left.
            let (on, page) = match side {
                Some(_) => (self.side == side, false),
                None => (false, self.tab().is_some_and(|t| t.title == BAR[item].3 && matches!(&t.body, Body::Web(_)))),
            };
            let n = if side == Some(Side::Git) { changes } else { 0 };
            let hot = self.hit(b, tip, move |app| app.drag = Some(Drag::Icon { item, y: app.mouse.1, moved: false })) || page || dragged;
            self.hit_right(move |app| app.bar_menu(Some(item)));
            if dragged {
                g.fill(b, self.color("list.hoverBackground"));
            }
            if on {
                g.fill(b, self.color("activityBar.activeBackground"));
                g.fill(rect(b.x, b.y, self.px(2.0), b.h), self.color("activityBar.activeBorder"));
            }
            g.icon(Family::Icons, 24.0 * self.scale * self.zoom, b, icon, self.color(if on || hot { "activityBar.foreground" } else { "activityBar.inactiveForeground" }));
            if n > 0 {
                let t = if n > 99 { "99+".to_string() } else { n.to_string() };
                let size = self.cfg.small * 0.8;
                let tw = g.measure(Family::Ui, 0, size, &t);
                let w = (tw + self.px(8.0)).max(self.px(17.0));
                let h = self.px(17.0);
                let q = rect(b.right() - w - self.px(5.0), b.bottom() - h - self.px(5.0), w, h);
                g.round(q, h / 2, self.color("activityBarBadge.background"));
                g.text_in(Family::Ui, 0, size, rect(q.x + (w - tw) / 2, q.y, w, h), &t, self.color("activityBarBadge.foreground"));
            }
        }
        let b = foot;
        let hot = self.hit(b, "Settings", |app| {
            let items = ["workbench.action.openSettings", "codeStudio.openProjectSettings", "workbench.action.openGlobalKeybindings", "codeStudio.openSnippets", "codeStudio.runSettings", "codeStudio.structureIgnore", "-", "workbench.action.selectTheme", "workbench.action.selectIconTheme", "-", "workbench.action.toggleAutoSave", "codeStudio.toggleStartup"];
            let items: Vec<MenuItem> = items.iter().map(|i| if *i == "-" { MenuItem { label: String::new(), key: String::new(), run: None } } else { app.menu_cmd(i) }).collect();
            app.popup(items);
        });
        g.icon(Family::Icons, 24.0 * self.scale * self.zoom, b, 0xeb51, self.color(if hot { "activityBar.foreground" } else { "activityBar.inactiveForeground" }));
    }

    /// What a click on an icon of the bar at the left does.
    fn bar_click(&mut self, item: usize) {
        let (_, side, _, _, _, id) = BAR[item];
        if side.is_some() && self.side == side { self.run("workbench.action.toggleSidebarVisibility") } else { self.run(id) }
    }

    /// Hides or shows an icon of the bar at the left.
    fn bar_toggle(&mut self, item: usize) {
        let mut hidden = self.cfg.bar_hidden.clone();
        let hide = !hidden.contains(&item);
        if hide { hidden.push(item) } else { hidden.retain(|i| *i != item) }
        self.setting("codeStudio.sideBarHidden", hidden.iter().map(|i| BAR[*i].0).collect());
        // The view goes with its icon.
        if hide && BAR[item].1.is_some() && self.side == BAR[item].1 {
            match self.cfg.bar.iter().find(|i| BAR[**i].1.is_some() && !hidden.contains(i)).map(|i| BAR[*i].5) {
                Some(id) => self.run(id),
                None => self.side = None,
            }
        }
    }

    /// The menu of an icon at the left, or of the empty place below them.
    pub fn bar_menu(&mut self, item: Option<usize>) {
        let line = || MenuItem { label: String::new(), key: String::new(), run: None };
        let mut m = vec![];
        if let Some(i) = item {
            if BAR[i].1.is_none() {
                m = if BAR[i].0 == "llama" { self.llama_menu() } else { self.page_menu(BAR[i].3) };
                m.push(line());
            }
            if !self.cfg.bar_hidden.contains(&i) {
                m.push(MenuItem { label: format!("Hide “{}”", BAR[i].3), key: String::new(), run: Some(Rc::new(move |app| app.bar_toggle(i))) });
                m.push(line());
            }
        }
        for i in self.cfg.bar.clone() {
            let mark = if self.cfg.bar_hidden.contains(&i) { "     " } else { "✓  " };
            m.push(MenuItem { label: format!("{mark}{}", BAR[i].3), key: String::new(), run: Some(Rc::new(move |app| app.bar_toggle(i))) });
        }
        m.push(line());
        let reset = |app: &mut App| {
            app.setting("codeStudio.sideBarOrder", serde_json::json!([]));
            app.setting("codeStudio.sideBarHidden", serde_json::json!([]));
        };
        m.push(MenuItem { label: "Reset Order and Show All".into(), key: String::new(), run: Some(Rc::new(reset)) });
        self.popup(m);
    }

    fn status_bar(&mut self, g: &mut Gfx, mut r: Rect) {
        let none = self.folders.is_empty();
        let (b, f) = if none { ("statusBar.noFolderBackground", "statusBar.noFolderForeground") } else { ("statusBar.background", "statusBar.foreground") };
        let (back, fore) = (self.color(b) | 0xff000000, self.color(f));
        g.fill(r, back);
        g.fill(rect(r.x, r.y, r.w, 1), self.color("statusBar.border"));
        let pad = self.px(8.0);
        r.cut_left(self.px(4.0));
        r.cut_right(self.px(8.0));
        let mut item = |app: &mut App, g: &mut Gfx, right: bool, icon: u32, text: &str, tip: &str, run: Run| {
            let iw = if icon > 0 { app.px(20.0) } else { 0 };
            let tw = if text.is_empty() { 0 } else { g.measure(Family::Ui, 0, app.cfg.small, text) };
            let w = iw + tw + 2 * pad - if text.is_empty() { app.px(4.0) } else { 0 };
            if w > r.w {
                return;
            }
            let b = if right { r.cut_right(w) } else { r.cut_left(w) };
            if app.hit(b, tip, move |app| run(app)) {
                g.fill(b, app.color("statusBarItem.hoverBackground"));
            }
            if icon > 0 {
                g.icon(Family::Icons, app.cfg.small * 1.1, rect(b.x + pad - app.px(3.0), b.y, app.px(18.0), b.h), icon, fore);
            }
            app.small(g, rect(b.x + pad + iw, b.y, tw + 1, b.h), text, fore);
        };
        if let Some(repo) = self.repos.get(self.repo) {
            let text = format!("{}{}{}", repo.branch, if repo.changes.is_empty() && repo.conflicts.is_empty() { "" } else { "*" }, if repo.staged.is_empty() { "" } else { "+" });
            let sync = if repo.upstream.is_some() { format!("{}↓ {}↑", repo.behind, repo.ahead) } else { String::new() };
            let (icon, tip) = if repo.upstream.is_some() { (0xea77, "Pull and push") } else { (0xeac3, "Publish this branch") };
            item(self, g, false, 0xec6f, &text, "Switch branch", cmd("git.checkout"));
            if self.git_locked { item(self, g, false, icon, &sync, "Git is at work", Rc::new(|_| ())) } else { item(self, g, false, icon, &sync, tip, cmd("git.sync")) }
        }
        if let Some(t) = self.git_task.clone() {
            item(self, g, false, 0xeb19, &format!("{t}…"), "", Rc::new(|_| ()));
        }
        if let Some(p) = &self.packing {
            use std::sync::atomic::Ordering::Relaxed;
            let part = (p.done.load(Relaxed) * 100 / p.all.load(Relaxed).max(1)).min(100);
            let stop = p.stop.clone();
            item(self, g, false, 0xeb19, &format!("Compressing {}: {part}%", p.name), "Stop", Rc::new(move |_| stop.store(true, Relaxed)));
        }
        let (e, w) = self.problem_counts();
        item(self, g, false, 0xea87, &e.to_string(), "Problems", cmd("workbench.actions.view.problems"));
        item(self, g, false, 0xea6c, &w.to_string(), "Problems", cmd("workbench.actions.view.problems"));
        if let Some(p) = self.pio_current() {
            let env = self.pio_env.checked_sub(1).and_then(|i| p.envs.get(i)).map_or("Default".to_string(), |e| e.name.clone());
            let name = file_name(&p.dir);
            let port = self.pio_port.clone().unwrap_or("Auto".into());
            for (icon, tip, id) in [(0xeab2, "PlatformIO: Build", "platformio.build"), (0xea9c, "PlatformIO: Upload", "platformio.upload"), (0xea81, "PlatformIO: Clean", "platformio.clean"), (0xeb2d, "PlatformIO: Serial Monitor", "platformio.monitor")] {
                item(self, g, false, icon, "", tip, cmd(id));
            }
            item(self, g, false, 0xeabe, &format!("{env} ({name})"), "PlatformIO environment", cmd("platformio.env"));
            item(self, g, false, 0, &port, "Serial port", cmd("platformio.port"));
        }
        if let Some(c) = self.chord.clone() {
            item(self, g, false, 0, &format!("{} was pressed, waiting for the next key", keys::pretty(&c)), "", Rc::new(|_| ()));
        }
        let size = format!("Zoom: {:.0}%", self.zoom * 100.0);
        item(self, g, true, 0, &size, "Size of the whole window. Click for 100%, Ctrl+= and Ctrl+- change it", cmd("workbench.action.zoomReset"));
        if let Some(Tab { body: Body::Web(w), .. }) = self.tab() {
            let id = w.id;
            let size = format!("Page: {:.0}%", self.web_zoom.get(&id).copied().unwrap_or(1.0) * 100.0);
            item(self, g, true, 0, &size, "Size of this page. Click for 100%, Ctrl and the mouse wheel change it", Rc::new(move |_| web::zoom(id, 1.0)));
        }
        if matches!(self.tab(), Some(Tab { body: Body::Web(w), .. }) if w.kind == WebKind::Diagram) {
            let (ui, dark) = self.drawio_look();
            item(self, g, true, 0xeac6, &format!("draw.io: {ui}{}", if dark { ", dark" } else { "" }), "Change the look of draw.io", cmd("codeStudio.drawioTheme"));
        }
        let Some((d, v)) = self.doc().zip(self.view()) else { return };
        let id = d.id;
        let lang = self.index.language_name(&d.lang).to_string();
        let indent = if d.spaces { format!("Spaces: {}", d.tab) } else { format!("Tab: {}", d.tab) };
        let eol = if d.crlf { "CRLF" } else { "LF" };
        let enc = match d.encoding {
            crate::doc::Encoding::Utf8 => "UTF-8",
            crate::doc::Encoding::Utf8Bom => "UTF-8 BOM",
            crate::doc::Encoding::Utf16Le => "UTF-16 LE",
            crate::doc::Encoding::Utf16Be => "UTF-16 BE",
            crate::doc::Encoding::Latin1 => "Latin-1",
        };
        let m = v.main();
        let line = d.line_of(m.head);
        let mut place = format!("Ln {}, Col {}", line + 1, m.head - d.line_start(line) + 1);
        if v.sels.len() > 1 {
            place = format!("{} selections", v.sels.len());
        } else if !m.is_empty() {
            place += &format!(" ({} selected)", m.end() - m.start());
        }
        let server = self.server_name(id).map(|(n, p)| if p.is_empty() { n.to_string() } else { format!("{n}: {}", p.chars().take(40).collect::<String>()) });
        if let Some(s) = server {
            item(self, g, true, 0xea86, &s, "Restart the language server", cmd("codeStudio.restartServers"));
        }
        item(self, g, true, 0, &lang, "Language", cmd("workbench.action.editor.changeLanguageMode"));
        item(self, g, true, 0, eol, "End of line", cmd("workbench.action.editor.changeEOL"));
        item(self, g, true, 0, enc, "Encoding", cmd("workbench.action.editor.changeEncoding"));
        item(self, g, true, 0, &indent, "Indentation", cmd("editor.action.changeIndentation"));
        item(self, g, true, 0, &place, "Go to line", cmd("workbench.action.gotoLine"));
    }

    // --- groups and tabs ---

    fn draw_groups(&mut self, g: &mut Gfx, r: Rect) {
        let total: f32 = self.groups.iter().map(|g| g.weight).sum();
        let n = self.groups.len();
        let mut rest = r;
        for i in 0..n {
            let w = if i + 1 == n { rest.w } else { (r.w as f32 * self.groups[i].weight / total) as i32 };
            let mut b = rest.cut_left(w);
            if i + 1 < n {
                let line = b.cut_right(1);
                g.fill(line, self.color("editorGroup.border") | 0xff000000);
            }
            self.groups[i].rect = b;
            let tabs = b.cut_top(self.px(38.0));
            self.tabs(g, tabs, i);
            self.groups[i].text = b;
            self.draw_body(g, b, i);
        }
        for i in 1..n {
            let x = self.groups[i].rect.x;
            self.splitter(rect(x - self.px(3.0), r.y, self.px(6.0), r.h), win::Cursor::Across, move || Drag::Split(i));
        }
    }

    fn tabs(&mut self, g: &mut Gfx, mut r: Rect, gi: usize) {
        let back = self.color("editorGroupHeader.tabsBackground") | 0xff000000;
        g.fill(r, back);
        g.fill(rect(r.x, r.bottom() - 1, r.w, 1), self.color("editorGroupHeader.tabsBorder"));
        let fore = self.color("icon.foreground");
        // Buttons for the active tab.
        let g0 = &self.groups[gi];
        let run = self.docs.get(&match g0.tabs.get(g0.active).map(|t| &t.body) { Some(Body::Text(v)) => v.doc, _ => 0 }).filter(|d| d.path.is_some() && crate::tools::can_run(&d.lang, &self.settings)).map(|d| ["latex", "tex"].contains(&d.lang.as_str()));
        let (text, diff, can) = match g0.tabs.get(g0.active).map(|t| (&t.body, &t.path)) {
            Some((Body::Text(v), p)) => (true, false, (self.docs.get(&v.doc).is_some_and(|d| ["markdown", "html", "latex"].contains(&d.lang.as_str()) || d.name.ends_with(".svg")), p.as_ref().is_some_and(|p| self.git_kinds.contains_key(&path_key(p))))),
            Some((Body::Diff(d), _)) => (false, d.file.is_some(), (false, false)),
            _ => (false, false, (false, false)),
        };
        // A diagram and its text show the way to each other.
        let as_text = match g0.tabs.get(g0.active) {
            Some(Tab { body: Body::Web(w), path: Some(p), .. }) if w.kind == WebKind::Diagram && can_be_text(&file_name(p)) => Some(true),
            Some(Tab { body: Body::Text(_), path: Some(p), .. }) if is_diagram(&file_name(p)) => Some(false),
            _ => None,
        };
        let (page, office) = match g0.tabs.get(g0.active) {
            Some(Tab { body: Body::Web(w), path: Some(p), .. }) => (matches!(w.kind, WebKind::Preview(_)), Some(p.clone()).filter(|_| w.kind == WebKind::Office)),
            _ => (false, None),
        };
        let bw = self.px(32.0);
        let mut act = |app: &mut App, icon, tip: &str, id: &'static str| {
            let b = r.cut_right(bw);
            app.button(g, b, icon, tip, fore, move |app| {
                app.group = gi;
                app.run(id)
            });
        };
        if let Some((_, true)) = self.versions(gi) {
            act(self, if diff { 0xeaea } else { 0xeac4 }, if diff { "Compare as picture" } else { "Compare as text" }, "codeStudio.compareAsText");
        }
        if page {
            act(self, 0xea94, "Open the text of this page", "markdown.showPreviewToSide");
        }
        if let Some(on) = as_text {
            act(self, if on { 0xeac4 } else { 0xeaea }, if on { "Show this diagram as text" } else { "Show this text as a diagram" }, "codeStudio.reopenDiagram");
        }
        if text {
            act(self, 0xeb56, "Split editor (Ctrl+\\)", "workbench.action.splitEditor");
            if can.0 {
                act(self, 0xeb28, "Preview (Ctrl+Shift+V)", "markdown.showPreviewToSide");
            }
            if can.1 {
                act(self, 0xeae1, "Show changes", "git.openChange");
            }
            if let Some(tex) = run {
                act(self, 0xeb2c, if tex { "Build and show the PDF (Ctrl+F5)" } else { "Run this file (Ctrl+F5)" }, "codeStudio.runFile");
            }
        }
        if diff {
            let b = r.cut_right(bw);
            self.button(g, b, 0xea94, "Open the file", fore, move |app| {
                app.group = gi;
                if let Some(p) = app.path() {
                    app.open(&p);
                }
            });
        }
        if let Some(p) = office {
            let b = r.cut_right(bw);
            self.button(g, b, 0xeb14, "Open in its own program", fore, move |_| win::open_external(&bg::show(&p)));
        }
        self.areas.push((r, Area::Tabs(gi)));
        let old = g.push_clip(r);
        let n = self.groups[gi].tabs.len();
        let widths: Vec<i32> = (0..n)
            .map(|i| {
                let t = &self.groups[gi].tabs[i];
                (g.measure(Family::Ui, if t.preview { ITALIC } else { 0 }, self.cfg.ui, &t.title) + self.px(66.0)).clamp(self.px(90.0), self.px(320.0))
            })
            .collect();
        let total: i32 = widths.iter().sum();
        let grp = &mut self.groups[gi];
        let room = std::mem::replace(&mut grp.tab_room, r.w);
        if std::mem::take(&mut grp.show_tab) || room != r.w {
            let x: i32 = widths[..grp.active.min(n)].iter().sum();
            let w = widths.get(grp.active).copied().unwrap_or(0);
            grp.tab_scroll = grp.tab_scroll.min(x).max(x + w - r.w);
        }
        grp.tab_scroll = grp.tab_scroll.min(total - r.w).max(0);
        let mut x = r.x - grp.tab_scroll;
        for (ti, w) in widths.into_iter().enumerate() {
            let full = rect(x, r.y, w, r.h);
            x += w;
            let b = full.and(&r);
            if b.w <= 0 {
                continue;
            }
            self.tab_rects.push((b, gi, ti));
            let t = &self.groups[gi].tabs[ti];
            let on = self.groups[gi].active == ti;
            let dirty = self.is_dirty(t);
            let (title, path, preview) = (t.title.clone(), t.path.clone(), t.preview);
            let icon = match &t.body {
                Body::Welcome => None,
                Body::Web(w) if w.kind == WebKind::Site => None,
                _ => path.as_deref().or(Some(Path::new(&title))).and_then(|p| self.icon_of(p)),
            };
            let tip = path.as_ref().map(|p| bg::show(p)).unwrap_or_default();
            let hot = self.hit(b, &tip, move |app| {
                app.group = gi;
                app.groups[gi].active = ti;
                if app.clicks == 2 {
                    app.groups[gi].tabs[ti].preview = false;
                }
                app.shown();
                app.drag = Some(Drag::Tab { group: gi, tab: ti, x: app.mouse.0, moved: false });
            });
            self.hit_right(move |app| app.tab_menu(gi, ti));
            let key = if on { "tab.activeBackground" } else if hot { "tab.hoverBackground" } else { "tab.inactiveBackground" };
            g.fill(full, self.color(key));
            g.fill(rect(full.right() - 1, full.y, 1, full.h), self.color("tab.border"));
            let here = on && gi == self.group;
            if on {
                g.fill(rect(full.x, full.y, full.w, self.px(1.6).max(1)), if here { self.color("tab.activeBorderTop") } else { with_alpha(self.color("tab.activeBorderTop"), 80) });
                g.fill(rect(full.x, full.bottom() - self.px(1.6).max(1), full.w, self.px(1.6).max(1)), self.color("tab.activeBorder"));
            }
            let mut color = self.color(if on { "tab.activeForeground" } else { "tab.inactiveForeground" });
            if let Some(k) = path.as_ref().and_then(|p| self.git_kinds.get(&path_key(p))) {
                let c = self.color(k.color());
                color = if on { c } else { with_alpha(c, 180) };
            }
            let has = icon.is_some();
            self.file_icon(g, rect(full.x + self.px(10.0), full.y, self.px(20.0), full.h), icon, fore);
            let left = if has { self.px(34.0) } else { self.px(14.0) };
            g.text_in(Family::Ui, if preview { ITALIC } else { 0 }, self.cfg.ui, rect(full.x + left, full.y, full.w - left - self.px(28.0), full.h), &title, color);
            let c = rect(full.right() - self.px(29.0), full.y + (full.h - self.px(24.0)) / 2, self.px(24.0), self.px(24.0));
            let c2 = c.and(&r);
            let hot_c = self.hovers(c2);
            if on || hot || dirty {
                self.hit(c2, "Close (Ctrl+W)", move |app| _ = app.close_tab(gi, ti));
                if hot_c {
                    g.round(c, self.px(4.0), with_alpha(fore, 40));
                }
                g.icon(Family::Icons, self.cfg.ui, c, if dirty && !hot_c { 0xea71 } else { 0xea76 }, color);
            }
        }
        g.set_clip(old);
    }

    fn tab_menu(&mut self, gi: usize, ti: usize) {
        let Some(t) = self.groups[gi].tabs.get(ti) else { return };
        let path = t.path.clone();
        let item = |label: &str, key: &str, f: Run| MenuItem { label: label.into(), key: key.into(), run: Some(f) };
        let line = || MenuItem { label: String::new(), key: String::new(), run: None };
        let mut m = vec![
            item("Close", &self.key_of("workbench.action.closeActiveEditor"), Rc::new(move |app| _ = app.close_tab(gi, ti))),
            item("Close Others", "", Rc::new(move |app| app.close_others(gi, ti))),
            item("Close All", "", cmd("workbench.action.closeAllEditors")),
        ];
        if let Some(p) = path {
            let (a, b, c) = (p.clone(), p.clone(), p.clone());
            let made = self.media_entries(&p);
            if !made.is_empty() {
                m.push(line());
                m.extend(made);
            }
            m.push(line());
            m.push(item("Copy Path", "", Rc::new(move |app| app.set_clipboard(&bg::show(&a), false))));
            m.push(item("Copy Relative Path", "", Rc::new(move |app| app.set_clipboard(&search::relative(&app.folders, &b, false), false))));
            m.push(item("Reveal in File Explorer", "", Rc::new(move |_| win::reveal(&c))));
            m.push(line());
            m.push(item("Split", "", Rc::new(move |app| {
                (app.group, app.groups[gi].active) = (gi, ti);
                app.split();
            })));
        }
        self.popup(m);
    }

    // --- floating things ---

    fn card(&mut self, g: &mut Gfx, r: Rect, back: u32, border: u32) {
        g.shadow(r, self.color("widget.shadow"));
        let back = back | 0xff000000;
        g.round_frame(r, self.px(5.0), if border >> 24 == 0 { 0 } else { over(border, back) }, back);
        self.block(r);
    }

    fn draw_menu(&mut self, g: &mut Gfx) {
        let Some(m) = &self.menu else { return };
        let (row, gap) = (self.px(29.0), self.px(9.0));
        let labels: Vec<(String, String, Option<Run>)> = m.items.iter().map(|i| (i.label.clone(), i.key.clone(), i.run.clone())).collect();
        let (at, sel) = (m.at, m.sel);
        let lw = labels.iter().map(|l| g.measure(Family::Ui, 0, self.cfg.ui, &l.0)).max().unwrap_or(0);
        let kw = labels.iter().map(|l| g.measure(Family::Ui, 0, self.cfg.small, &l.1)).max().unwrap_or(0);
        let w = (lw + kw + self.px(if kw > 0 { 74.0 } else { 46.0 })).min(self.size.0 - 10);
        let h: i32 = labels.iter().map(|l| if l.2.is_none() { gap } else { row }).sum::<i32>() + self.px(8.0);
        let x = at.0.min(self.size.0 - w - 4).max(0);
        let y = if at.1 + h > self.size.1 { (at.1 - h).max(4) } else { at.1 };
        let r = rect(x, y, w, h);
        self.menu_rect = r;
        let (back, fore) = (self.color("menu.background"), self.color("menu.foreground"));
        let border = self.color("menu.border");
        self.card(g, r, back, border);
        let mut y = r.y + self.px(4.0);
        for (i, (label, key, run)) in labels.into_iter().enumerate() {
            let Some(run) = run else {
                g.fill(rect(r.x + self.px(6.0), y + gap / 2, r.w - self.px(12.0), 1), self.color("menu.separatorBackground"));
                y += gap;
                continue;
            };
            let b = rect(r.x + self.px(4.0), y, r.w - self.px(8.0), row);
            let hot = self.hit(b, "", move |app| run(app));
            let on = hot || sel == Some(i) && !self.hovers(r);
            if on {
                g.round(b, self.px(4.0), self.color("menu.selectionBackground"));
            }
            let c = if on { self.color("menu.selectionForeground") } else { fore };
            self.ui(g, rect(b.x + self.px(16.0), y, lw + 2, row), &label, c);
            let w = g.measure(Family::Ui, 0, self.cfg.small, &key);
            self.small(g, rect(b.right() - w - self.px(12.0), y, w + 2, row), &key, with_alpha(c, 170));
            y += row;
        }
    }

    fn draw_palette(&mut self, g: &mut Gfx) {
        let Some(p) = self.palette.take() else { return };
        let row = self.px(30.0);
        let w = self.px(660.0).min(self.size.0 - 20);
        let list = (p.shown.len() as i32 * row).min((self.size.1 - self.px(140.0)).min(row * 14)).max(0);
        let head = self.px(46.0);
        let r = rect((self.size.0 - w) / 2, self.px(5.0), w, head + list + if list > 0 { self.px(6.0) } else { 0 });
        let (back, fore) = (self.color("quickInput.background"), self.color("quickInput.foreground"));
        let border = self.color("editorWidget.border");
        self.card(g, r, back, border);
        let hint = if p.kind == Pick::Text { format!("{} (Enter to confirm)", p.hint) } else { p.hint.clone() };
        self.input(g, rect(r.x + self.px(8.0), r.y + self.px(8.0), r.w - self.px(16.0), self.px(31.0)), Field::Palette, &hint);
        let l = rect(r.x + self.px(5.0), r.y + head, r.w - self.px(10.0), list);
        let content = p.shown.len() as f32 * row as f32;
        let top = self.area(l, Area::Palette, content);
        let old = g.push_clip(l);
        let first = (top / row as f32) as usize;
        for (n, (i, marks)) in p.shown.iter().enumerate().skip(first).take((list / row + 2) as usize) {
            let item = &p.items[*i];
            let b = rect(l.x, l.y + n as i32 * row - top as i32, l.w, row);
            let hot = self.hit(b.and(&l), "", move |app| {
                if let Some(p) = &mut app.palette {
                    p.sel = n;
                }
                app.palette_done();
            });
            let on = n == p.sel;
            if on || hot {
                g.round(b, self.px(4.0), self.color(if on { "quickInputList.focusBackground" } else { "list.hoverBackground" }));
            }
            let color = if on { self.color("quickInputList.focusForeground") } else { fore };
            let mut b = b;
            if p.remove.as_ref().is_some_and(|r| r.0 == item.icon) {
                // Beside the scroll bar, not below it.
                b.cut_right(self.px(14.0));
                let c = b.cut_right(self.px(28.0));
                self.button(g, c.and(&l), 0xea76, "Remove from this list", with_alpha(color, if on || hot { 255 } else { 120 }), move |app| app.palette_remove(n));
            }
            let mut x = b.x + self.px(10.0);
            if item.icon == u32::MAX {
                self.file_icon(g, rect(x, b.y, self.px(20.0), row), self.icon_of(Path::new(&item.data)), color);
                x += self.px(26.0);
            } else if item.icon > 0 {
                g.icon(Family::Icons, self.cfg.ui * 1.05, rect(x, b.y, self.px(20.0), row), item.icon, color);
                x += self.px(26.0);
            }
            let kw = if item.hint.is_empty() { 0 } else { g.measure(Family::Ui, 0, self.cfg.small, &item.hint) + self.px(10.0) };
            let end = self.marked(g, rect(x, b.y, b.right() - x - kw - self.px(10.0), row), &item.label, marks, color, if on { color } else { self.color("list.highlightForeground") });
            let d = rect(end + self.px(10.0), b.y, b.right() - end - kw - self.px(24.0), row);
            if d.w > self.px(30.0) {
                self.small(g, d, &item.detail, with_alpha(color, 160));
            }
            self.small(g, rect(b.right() - kw - self.px(4.0), b.y, kw, row), &item.hint, with_alpha(color, 180));
        }
        g.set_clip(old);
        self.bar(g, l, Area::Palette, top, content);
        self.palette = Some(p);
    }

    fn draw_notes(&mut self, g: &mut Gfx, bottom: i32) {
        let mut y = bottom - self.px(10.0);
        let w = self.px(430.0).min(self.size.0 - 20);
        let line = self.px(22.0);
        for i in (0..self.notes.len()).rev() {
            let rows = wrap(g, Family::Ui, self.cfg.ui, &self.notes[i].0, w - self.px(60.0));
            let h = rows.len().min(8) as i32 * line + self.px(18.0);
            y -= h;
            let r = rect(self.size.0 - w - self.px(12.0), y, w, h);
            let (back, fore, border) = (self.color("notifications.background"), self.color("notifications.foreground"), self.color("notifications.border"));
            self.card(g, r, back, border);
            for (n, t) in rows.iter().take(8).enumerate() {
                self.ui(g, rect(r.x + self.px(14.0), r.y + self.px(9.0) + n as i32 * line, w - self.px(50.0), line), t, fore);
            }
            self.button(g, rect(r.right() - self.px(34.0), r.y + self.px(6.0), self.px(28.0), self.px(28.0)), 0xea76, "", fore, move |app| {
                if i < app.notes.len() {
                    app.notes.remove(i);
                    app.redraw();
                }
            });
            y -= self.px(8.0);
        }
    }

    fn draw_tip(&mut self, g: &mut Gfx) {
        let Some(t) = &self.tip else { return };
        let (family, size) = if t.mono { (Family::Mono, self.cfg.font * 0.92) } else { (Family::Ui, self.cfg.small) };
        let line = (size * 1.4) as i32;
        let pad = self.px(9.0);
        let rows = wrap(g, family, size, &t.text, self.px(640.0).min(self.size.0 - 60));
        let rows = &rows[..rows.len().min(((self.size.1 / 2) / line).max(3) as usize)];
        let w = rows.iter().map(|r| g.measure(family, 0, size, r)).max().unwrap_or(0) + 2 * pad;
        let h = rows.len() as i32 * line + pad;
        let x = t.at.0.min(self.size.0 - w - 6).max(4);
        let above = t.at.1 - h - self.px(4.0);
        let below = t.at.1 + self.px(if t.mono { 26.0 } else { 20.0 });
        let y = if t.below && below + h < self.size.1 || above < self.px(4.0) { below } else { above };
        let r = rect(x, y, w, h);
        let strong = t.strong;
        let (back, fore, border) = (self.color("editorHoverWidget.background"), self.color("editorHoverWidget.foreground"), self.color("editorHoverWidget.border"));
        g.shadow(r, self.color("widget.shadow"));
        g.round_frame(r, self.px(4.0), over(border, back | 0xff000000), back | 0xff000000);
        if t.mono {
            self.over_next.push(r);
        }
        let hi = self.color("list.highlightForeground");
        let (asc, fh) = g.metrics(family, size);
        let mut n = 0;
        for (i, row) in rows.iter().enumerate() {
            let base = (r.y as f32 + pad as f32 / 2.0 + i as f32 * line as f32 + (line as f32 - fh) / 2.0 + asc).round() as i32;
            let mut x = (r.x + pad) as f32;
            for c in row.chars() {
                let on = n >= strong.0 && n < strong.1;
                x += g.char(family, if on { BOLD } else { 0 }, size, x, base, c, if on { hi } else { fore });
                n += 1;
            }
        }
    }

    fn draw_drag(&mut self, g: &mut Gfx) {
        let (mx, my) = self.mouse;
        let label = match &self.drag {
            Some(Drag::File { path, moved: true, .. }) => file_name(path),
            Some(Drag::Tab { group, tab, moved: true, .. }) => {
                let t = self.groups[*group].tabs.get(*tab).map(|t| t.title.clone()).unwrap_or_default();
                if let Some((r, _)) = self.drop_place() {
                    g.fill(r, self.color("editorGroup.dropBackground"));
                }
                t
            }
            _ => return,
        };
        let w = g.measure(Family::Ui, 0, self.cfg.ui, &label) + self.px(16.0);
        let r = rect(mx + self.px(12.0), my + self.px(8.0), w, self.px(26.0));
        g.round(r, self.px(4.0), self.color("list.activeSelectionBackground") | 0xff000000);
        self.ui(g, rect(r.x + self.px(8.0), r.y, w, r.h), &label, self.color("list.activeSelectionForeground"));
    }

    /// Where a dragged tab would go: a group, and whether a new one opens beside it.
    fn drop_place(&self) -> Option<(Rect, (usize, bool))> {
        let (x, y) = self.mouse;
        let (i, g) = self.groups.iter().enumerate().find(|(_, g)| g.text.has(x, y))?;
        let r = g.text;
        if x > r.x + r.w * 2 / 3 { Some((rect(r.x + r.w / 2, r.y, r.w / 2, r.h), (i, true))) } else { Some((r, (i, false))) }
    }

    // --- the mouse ---

    pub fn top_hit(&self) -> Option<&Hit> {
        let (x, y) = self.mouse;
        self.hits.iter().rev().find(|h| h.r.has(x, y))
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        if (x, y) == self.mouse {
            return;
        }
        self.mouse = (x, y);
        if self.drag.is_some() {
            return self.dragged();
        }
        if self.menu.as_ref().is_some_and(|m| m.bar.is_some()) && y < self.px(36.0) {
            let i = self.bar_x.iter().position(|b| x >= b.0 && x < b.1);
            if let Some(i) = i.filter(|i| self.menu.as_ref().is_some_and(|m| m.bar != Some(*i))) {
                self.open_bar(i);
            }
        }
        let hot = self.top_hit().map(|h| h.r);
        self.cursor = self.top_hit().map_or(win::Cursor::Arrow, |h| h.cursor);
        let area = self.areas.iter().rev().find(|a| a.0.has(x, y)).map(|a| a.0);
        let key = hot.or(area);
        if key != self.hot {
            self.hot = key;
            self.redraw();
        }
        if let Some(a) = self.tip.as_ref().and_then(|t| t.area)
            && !a.has(x, y)
            && !(self.tip.as_ref().is_some_and(|t| t.mono) && self.over.iter().any(|o| o.has(x, y)))
        {
            self.tip = None;
            self.redraw();
        }
        if self.tip.is_none() && self.menu.is_none() {
            self.later(Later::Hover, 500);
        }
    }

    pub fn mouse_left(&mut self) {
        if self.drag.is_none() {
            self.mouse = (-1, -1);
            self.hot = None;
            self.later.retain(|l| l.1 != Later::Hover);
            if self.tip.as_ref().is_some_and(|t| t.area.is_some()) {
                self.tip = None;
            }
            self.redraw();
        }
    }

    /// The mouse rests: explain what is under it.
    pub fn hover_now(&mut self) {
        if self.tip.is_some() || self.menu.is_some() || self.drag.is_some() || self.mouse.0 < 0 {
            return;
        }
        let Some(h) = self.top_hit() else { return };
        if !h.tip.is_empty() {
            self.tip = Some(Tip { text: h.tip.clone(), at: (self.mouse.0, self.mouse.1), strong: (0, 0), below: true, area: Some(h.r), mono: false });
            return self.redraw();
        }
        if h.cursor == win::Cursor::Text {
            self.hover_text();
        }
    }

    pub fn mouse_down(&mut self, x: i32, y: i32, clicks: u32) {
        self.mouse = (x, y);
        self.clicks = clicks;
        self.tip = None;
        self.later.retain(|l| l.1 != Later::Hover);
        self.redraw();
        self.menu_was = None;
        let run = self.top_hit().and_then(|h| h.left.clone());
        if let Some(m) = self.menu.take() {
            self.menu_was = m.bar;
            let bar = y < self.px(36.0) && self.bar_x.iter().any(|b| x >= b.0 && x < b.1);
            if !bar && !self.menu_rect.has(x, y) {
                self.back_to_page();
                return;
            }
        } else if self.palette.is_some() && !self.over.iter().any(|o| o.has(x, y)) {
            return self.cancel_palette();
        }
        if !matches!(self.focus, Focus::Editor) || self.top_hit().is_none_or(|h| h.cursor != win::Cursor::Text) {
            self.suggest = self.suggest.take().filter(|_| self.over.iter().any(|o| o.has(x, y)));
        }
        if self.files.edit.is_some() && self.boxes.get(&Field::FileName).is_none_or(|b| !b.r.has(x, y)) {
            self.finish_name();
        }
        if let Some(f) = run {
            f(self);
        }
    }

    pub fn mouse_right(&mut self, x: i32, y: i32) {
        self.mouse = (x, y);
        self.tip = None;
        self.menu = None;
        self.redraw();
        if let Some(f) = self.hits.iter().rev().find(|h| h.r.has(x, y)).and_then(|h| h.right.clone()) {
            f(self);
        }
    }

    pub fn mouse_middle(&mut self, x: i32, y: i32) {
        if let Some((_, g, t)) = self.tab_rects.iter().find(|t| t.0.has(x, y)).copied() {
            self.close_tab(g, t);
        }
    }

    pub fn dragged(&mut self) {
        let (x, y) = self.mouse;
        let k = self.scale * self.zoom;
        let near = self.px(5.0);
        match &mut self.drag {
            Some(Drag::Bar { area, grab, track, content }) => {
                let (a, content, track) = (*area, *content, *track);
                let h = (track.h as f32 * track.h as f32 / content).max(28.0 * k);
                let t = ((y - *grab - track.y) as f32 / (track.h as f32 - h).max(1.0)).clamp(0.0, 1.0);
                let to = t * (content - track.h as f32);
                match a {
                    Area::Editor(i) => {
                        if let Some(g) = self.groups.get_mut(i) {
                            match g.tabs.get_mut(g.active).map(|t| &mut t.body) {
                                Some(Body::Text(v)) => v.top = to,
                                Some(Body::Diff(d)) => d.top = to,
                                _ => {}
                            }
                        }
                    }
                    Area::Terminal => {
                        if let Some(t) = self.terms.get(self.term) {
                            use alacritty_terminal::grid::{Dimensions, Scroll};
                            let mut term = t.term.lock();
                            let want = term.grid().history_size() as i32 - (to / self.cfg.term_line as f32).round() as i32;
                            let now = term.grid().display_offset() as i32;
                            term.scroll_display(Scroll::Delta(want - now));
                        }
                    }
                    _ => _ = self.scroll.insert(a, to),
                }
            }
            Some(Drag::SideWidth) => self.side_w = (((x - (50.0 * k) as i32) as f32 / k) as i32).clamp(160, 900),
            Some(Drag::PanelHeight) => {
                self.panel_big = false;
                self.panel_h = (((self.size.1 - (27.0 * k) as i32 - y) as f32 / k) as i32).clamp(90, 1500);
            }
            Some(Drag::HistoryHeight) => self.history_h = (((self.size.1 - (27.0 * k) as i32 - y) as f32 / k) as i32).clamp(110, 1500),
            Some(Drag::TimelineHeight) => self.timeline_h = (((self.size.1 - (27.0 * k) as i32 - y) as f32 / k) as i32).clamp(80, 1500),
            Some(Drag::Split(i)) => {
                let i = *i;
                let (a, b) = (self.groups[i - 1].rect, self.groups[i].rect);
                let sum = self.groups[i - 1].weight + self.groups[i].weight;
                let t = ((x - a.x) as f32 / (b.right() - a.x) as f32).clamp(0.15, 0.85);
                (self.groups[i - 1].weight, self.groups[i].weight) = (sum * t, sum * (1.0 - t));
            }
            Some(Drag::Input(f)) => {
                let f = *f;
                let at = self.input_at(f);
                if let Some(i) = self.inputs.get_mut(&f) {
                    i.caret = at;
                }
            }
            Some(Drag::Tab { group, tab, x: from, moved }) => {
                *moved |= (x - *from).abs() > near;
                if *moved {
                    let (g, t) = (*group, *tab);
                    if let Some((_, g2, t2)) = self.tab_rects.iter().find(|r| r.0.has(x, y)).copied()
                        && g2 == g
                        && t2 != t
                    {
                        let tab = self.groups[g].tabs.remove(t);
                        self.groups[g].tabs.insert(t2, tab);
                        self.groups[g].active = t2;
                        self.drag = Some(Drag::Tab { group: g, tab: t2, x: x + 2 * near, moved: true });
                    }
                }
            }
            Some(Drag::Icon { item, y: from, moved }) => {
                *moved |= (y - *from).abs() > near;
                let i = *item;
                if *moved
                    && let Some((_, to)) = self.icon_rects.iter().find(|r| y >= r.0.y && y < r.0.bottom()).copied()
                    && to != i
                {
                    let bar = &mut self.cfg.bar;
                    let at = |i: usize| bar.iter().position(|x| *x == i);
                    if let (Some(a), Some(b)) = (at(i), at(to)) {
                        bar.remove(a);
                        bar.insert(b, i);
                    }
                }
            }
            Some(Drag::File { y: from, moved, .. }) => *moved |= (y - *from).abs() > near,
            Some(Drag::Text { group }) => {
                let g = *group;
                self.drag_text(g);
                self.later(Later::DragScroll, 40);
            }
            Some(Drag::Terminal) => self.terminal_drag(),
            Some(Drag::Map { group, grab, y0, len, max }) => {
                let to = ((y - *grab - *y0) as f32 / *len as f32).clamp(0.0, 1.0) * *max;
                let g = &mut self.groups[*group];
                if let Some(Body::Text(v)) = g.tabs.get_mut(g.active).map(|t| &mut t.body) {
                    v.top = to;
                }
            }
            None => {}
        }
        self.redraw();
    }

    /// The mouse is held outside the text: keep scrolling.
    pub fn drag_scroll(&mut self) {
        let Some(Drag::Text { group }) = self.drag else { return };
        let r = self.groups[group].text;
        let y = self.mouse.1;
        let by = if y < r.y { y - r.y } else if y > r.bottom() { y - r.bottom() } else { return };
        self.scroll_by(Area::Editor(group), by as f32);
        self.drag_text(group);
        self.later(Later::DragScroll, 40);
    }

    pub fn mouse_up(&mut self) {
        let Some(d) = self.drag.take() else { return };
        self.redraw();
        let (x, y) = self.mouse;
        match d {
            Drag::Tab { group, tab, moved: true, .. } => {
                let bar = self.tab_rects.iter().find(|r| r.0.has(x, y) && r.1 != group).map(|r| (r.1, false));
                let Some((to, new)) = bar.or(self.drop_place().map(|p| p.1)) else { return };
                if to == group && (!new || self.groups[group].tabs.len() < 2) {
                    return;
                }
                let t = self.groups[group].tabs.remove(tab);
                let old = &mut self.groups[group];
                old.active = old.active.min(old.tabs.len().saturating_sub(1));
                let mut to = to;
                if new {
                    let w = self.groups[to].weight / 2.0;
                    self.groups[to].weight = w;
                    to += 1;
                    self.groups.insert(to, Group { weight: w, ..Default::default() });
                }
                self.groups[to].tabs.push(t);
                self.groups[to].active = self.groups[to].tabs.len() - 1;
                self.group = to;
                if let Some(e) = self.groups.iter().position(|g| g.tabs.is_empty()).filter(|_| self.groups.len() > 1) {
                    self.groups.remove(e);
                    if self.group > e {
                        self.group -= 1;
                    }
                }
                self.shown();
            }
            Drag::Icon { item, moved: false, .. } => self.bar_click(item),
            Drag::Icon { .. } => {
                let names = self.cfg.bar.iter().map(|i| BAR[*i].0).collect();
                self.setting("codeStudio.sideBarOrder", names);
            }
            Drag::File { path, moved, .. } => {
                if !moved {
                    return;
                }
                let area = self.areas.iter().rev().find(|a| a.0.has(x, y)).map(|a| a.1);
                match area {
                    Some(Area::Files) => {
                        if let Some(dir) = self.row_at(y).map(|r| if r.dir { r.path } else { r.path.parent().map(Into::into).unwrap_or(r.path) }) {
                            let same = path.parent() == Some(&*dir) || dir.starts_with(&path);
                            let ask = !same && self.settings.bool("explorer.confirmDragAndDrop", true);
                            if !ask || win::ask(self.hwnd, &format!("Move {} to {}?", file_name(&path), file_name(&dir)), "", false) == Some(true) {
                                self.move_file(&path, &dir);
                            }
                        }
                    }
                    Some(Area::Terminal) => {
                        if let Some(t) = self.terms.get(self.term) {
                            t.paste(&format!("\"{}\"", path.display()));
                        }
                    }
                    _ => {
                        if let Some(g) = self.groups.iter().position(|g| g.rect.has(x, y)) {
                            self.group = g;
                            self.open(&path);
                        }
                    }
                }
            }
            Drag::SideWidth | Drag::PanelHeight | Drag::HistoryHeight | Drag::TimelineHeight | Drag::Split(_) => self.later(Later::Session, 1000),
            Drag::Terminal => self.terminal_drag(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_of_the_bar() {
        let order = |l: &[&str]| bar_order(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>()).iter().map(|i| BAR[*i].0).collect::<Vec<_>>();
        let usual: Vec<&str> = BAR.iter().map(|b| b.0).collect();
        assert_eq!(order(&[]), usual);
        // Unknown and repeated names don't count, and missing ones follow their usual neighbour.
        assert_eq!(order(&["llama", "git", "nonsense", "git", "explorer"]), ["llama", "github", "portfolio", "git", "projects", "platformio", "agents", "media", "extensions", "explorer", "search"]);
    }
}
