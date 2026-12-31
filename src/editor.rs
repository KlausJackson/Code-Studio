//! What is inside a tab: text, differences, pictures and the welcome page.

use crate::{
    app::*,
    bg,
    doc::{Doc, Mark, Sel, Severity, brackets, cell_width},
    gfx::{Family, Gfx, Rect, bitmap_file, rect},
    git,
    side::severity,
    theme::{BOLD, ITALIC, STRIKE, UNDERLINE, over, with_alpha},
    ui::cmd,
    view::View,
    win,
};
use std::rc::Rc;

/// One after the other for the sections of a LaTeX file, so that neighbours look different.
const SECTIONS: [u32; 8] = [0xff3b9eff, 0xffff9f1c, 0xff2ec27e, 0xffe0559b, 0xff9b6bff, 0xffd9b400, 0xff16b8c4, 0xfff0563c];
const BRACKETS: [&str; 3] = ["editorBracketHighlight.foreground1", "editorBracketHighlight.foreground2", "editorBracketHighlight.foreground3"];

/// Where one row of text is drawn.
struct Place {
    x: f32,
    cw: f32,
    h: i32,
    base: i32,
}

impl App {
    pub fn draw_body(&mut self, g: &mut Gfx, r: Rect, gi: usize) {
        let back = self.color("editor.background") | 0xff000000;
        g.fill(r, back);
        self.groups[gi].gutter = 0;
        let active = self.groups[gi].active;
        let Some(t) = self.groups[gi].tabs.get_mut(active) else {
            self.hit(r, "", move |app| app.group = gi);
            return;
        };
        match &mut t.body {
            Body::Text(v) => {
                let mut v = std::mem::take(v);
                let id = v.doc;
                if let Some(mut d) = self.docs.remove(&id) {
                    self.draw_text(g, r, gi, &mut v, &mut d);
                    self.docs.insert(id, d);
                }
                if let Body::Text(old) = &mut self.groups[gi].tabs[active].body {
                    *old = v;
                }
                if self.find.open && gi == self.group {
                    self.draw_find(g, r);
                }
            }
            Body::Diff(_) => {
                let Body::Diff(mut d) = std::mem::replace(&mut t.body, Body::Welcome) else { return };
                self.draw_diff(g, r, gi, &mut d);
                self.groups[gi].tabs[active].body = Body::Diff(d);
            }
            Body::Picture { pic, size, shown } => {
                let want = (r.w, r.h);
                if *shown != want
                    && let Some(p) = &t.path
                {
                    *shown = want;
                    if let Some((p, s)) = bitmap_file(p, r.w - 40, r.h - 80) {
                        (*pic, *size) = (Some(Rc::new(p)), s);
                    }
                }
                let (pic, size) = (pic.clone(), *size);
                let fore = self.color("descriptionForeground");
                let mut text = "This picture can't be shown".to_string();
                if let Some(p) = pic {
                    let (x, y) = (r.x + (r.w - p.w) / 2, r.y + (r.h - p.h) / 2);
                    g.fill(rect(x, y, p.w, p.h), over(0x20808080, back));
                    g.draw(&p, x, y);
                    text = format!("{} × {}", size.0, size.1);
                }
                self.small(g, rect(r.x + self.px(16.0), r.bottom() - self.px(30.0), r.w, self.px(24.0)), &text, fore);
                if let Some(p) = self.groups[gi].tabs[active].path.clone() {
                    self.hit(r, "", move |app| app.group = gi);
                    self.hit_right(move |app| {
                        let m = app.media_entries(&p);
                        if !m.is_empty() {
                            app.popup(m);
                        }
                    });
                }
            }
            Body::Web(w) => {
                let text = if !w.why.is_empty() {
                    w.why.clone()
                } else if crate::web::ready(w.id) {
                    String::new()
                } else {
                    "Loading…".to_string()
                };
                let c = self.color("descriptionForeground");
                let w = r.w - self.px(40.0);
                for (i, t) in crate::ui::wrap(g, crate::gfx::Family::Ui, self.cfg.ui, &text, w).iter().enumerate() {
                    self.ui(g, rect(r.x + self.px(20.0), r.y + self.px(12.0) + i as i32 * self.px(24.0), w, self.px(30.0)), t, c);
                }
            }
            Body::Welcome => self.welcome(g, r),
        }
    }

    // --- text ---

    /// Draws a row of a line. `cells` receives the cell of each char.
    #[allow(clippy::too_many_arguments)]
    fn line_text(&self, g: &mut Gfx, d: &Doc, line: usize, from: usize, to: usize, first_cell: u32, p: &Place, cells: &mut Vec<u32>) {
        let text: String = d.text.line(line).chars().filter(|c| *c != '\n').collect();
        let tokens = d.tokens(line);
        let mut colours: Vec<(usize, u32)> = vec![];
        if self.cfg.bracket_colors && text.len() < 20_000 {
            brackets(&text, &tokens, &self.reg, d.depth_before(line), |i, _, depth| colours.push((i, self.color(BRACKETS[depth as usize % 3]))));
        }
        let clip = g.clip();
        let size = self.cfg.font;
        let base_style = self.reg.theme.base;
        let (mut t, mut b) = (0, 0);
        let mut at = first_cell;
        cells.clear();
        for (i, (byte, c)) in text.char_indices().enumerate() {
            if i >= to {
                break;
            }
            if i < from {
                continue;
            }
            cells.push(at - first_cell);
            let x = p.x + (at - first_cell) as f32 * p.cw;
            at += cell_width(c, at, d.tab);
            if x > clip.right() as f32 {
                continue;
            }
            while tokens.get(t + 1).is_some_and(|n| n.start as usize <= byte) {
                t += 1;
            }
            if c == ' ' || c == '\t' {
                continue;
            }
            let style = tokens.get(t).filter(|t| t.start as usize <= byte).map_or(base_style, |t| self.reg.scopes.style(t.scope));
            while colours.get(b).is_some_and(|c| c.0 < byte) {
                b += 1;
            }
            let fg = colours.get(b).filter(|c| c.0 == byte).map_or(style.fg, |c| c.1);
            if x + p.cw * 2.0 >= clip.x as f32 {
                g.char(Family::Mono, style.font & (BOLD | ITALIC), size, x, p.base, c, fg);
                if style.font & (UNDERLINE | STRIKE) != 0 {
                    let y = if style.font & UNDERLINE != 0 { p.base + self.px(2.0) } else { p.base - (size * 0.3) as i32 };
                    g.fill(rect(x as i32, y, p.cw.ceil() as i32, self.px(1.0).max(1)), fg);
                }
            }
        }
        cells.push(at - first_cell);
    }

    fn draw_text(&mut self, g: &mut Gfx, r: Rect, gi: usize, v: &mut View, d: &mut Doc) {
        let line = self.cfg.line;
        let cw = g.advance(Family::Mono, self.cfg.font, '0');
        let digits = d.line_count().to_string().len().max(3) as f32;
        let gutter = if self.cfg.numbers { self.px(14.0) + (digits * cw) as i32 + self.px(26.0) } else { self.px(26.0) };
        self.groups[gi].gutter = gutter;
        let side = self.px(14.0);
        let map = if self.cfg.map && r.w > self.px(480.0) { self.px(90.0).min(r.w / 7) } else { 0 };
        let inner = rect(r.x + gutter, r.y, (r.w - gutter - side - map).max(10), r.h);
        let wrap = self.cfg.wrap || ["markdown", "plaintext"].contains(&d.lang.as_str()) && self.settings.lang(&d.lang, "editor.wordWrap") == "on";
        v.width = if wrap { ((inner.w as f32 / cw) as u32).saturating_sub(1).max(20) } else { 0 };
        v.page = (r.h / line - 1).max(1) as u32;
        v.clamp(d);
        v.update(d);
        let main = v.main();
        let here = gi == self.group;
        if let Some(middle) = self.groups[gi].reveal.take() {
            let (row, cell) = v.place(d, main.head);
            let y = row as f32 * line as f32;
            let h = r.h as f32;
            let room = if self.find.open { line as f32 } else { 0.0 } + line as f32;
            if y < v.top + room || y + 2.0 * line as f32 > v.top + h {
                if middle && (y < v.top || y > v.top + h) { v.top = y - h / 2.0 } else if y < v.top + room { v.top = y - room } else { v.top = y + 2.0 * line as f32 - h }
            }
            let x = cell as f32 * cw;
            if wrap { v.left = 0.0 } else if x < v.left { v.left = (x - 4.0 * cw).max(0.0) } else if x + 4.0 * cw > v.left + inner.w as f32 { v.left = x + 4.0 * cw - inner.w as f32 }
        }
        v.top = v.top.clamp(0.0, ((v.rows().saturating_sub(1)) as f32 * line as f32).max(0.0)).round();
        if v.left > 0.0 {
            let widest = (0..d.line_count()).map(|l| d.cells(l)).max().unwrap_or(0) as f32 * cw;
            v.left = if wrap { 0.0 } else { v.left.min((widest + 10.0 * cw - inner.w as f32).max(0.0)).round() };
        }
        let first = (v.top / line as f32) as u32;
        let last = ((v.top + r.h as f32) / line as f32).ceil() as u32;
        let last_line = v.row(d, last.min(v.rows() - 1)).line;
        let mapped = if map > 0 { v.line_of_row(((self.map_top(v, r.h) + r.h) / self.map_line()) as u32) } else { 0 };
        if !d.colour(&mut self.reg, &self.index, last_line.max(mapped), 25) {
            self.later(Later::Colour, 10);
        }

        // What the mouse can do here. Pieces drawn later lie above it.
        let content = (v.rows() - 1) as f32 * line as f32 + r.h as f32;
        self.areas.push((r, Area::Editor(gi)));
        self.hit(r, "", move |app| app.text_click(gi));
        self.hit_right(move |app| app.text_menu(gi));
        self.hit_cursor(win::Cursor::Text);
        let gut = rect(r.x, r.y, gutter, r.h);
        let in_gutter = self.hit(gut, "", move |app| app.gutter_click(gi));

        // Whatever is the same for all rows.
        let fore = self.color("editor.foreground");
        let focus = here && self.focus == Focus::Editor && self.active;
        let caret_line = d.line_of(main.head);
        let sel_color = self.color(if focus || self.focus != Focus::Editor { "editor.selectionBackground" } else { "editor.inactiveSelectionBackground" });
        let (hi, hi_edge) = (self.color("editor.lineHighlightBackground"), self.color("editor.lineHighlightBorder"));
        let guide = self.color("editorIndentGuide.background1");
        let (num, num_on) = (self.color("editorLineNumber.foreground"), self.color("editorLineNumber.activeForeground"));
        let find = if here && self.find.open && self.find.key == (d.id, d.version) { std::mem::take(&mut self.find.matches) } else { vec![] };
        let same: Option<Vec<char>> = (v.sels.len() == 1 && !main.is_empty() && main.end() - main.start() < 200 && d.line_of(main.start()) == d.line_of(main.end())).then(|| d.slice(main.range()).chars().collect::<Vec<_>>()).filter(|t| t.iter().any(|c| !c.is_whitespace()));
        let pair = focus.then(|| d.matching(&self.reg, main.head).map(|o| (main.head, o)).or_else(|| { let p = main.head.checked_sub(1)?; Some((p, d.matching(&self.reg, p)?)) })).flatten();
        if self.conflicts.0 != (d.id, d.version) {
            self.conflicts = ((d.id, d.version), if self.git_kinds.values().any(|k| *k == git::Kind::Conflict) || d.len() < 2_000_000 { git::conflicts(&d.text) } else { vec![] });
        }
        let conflicts = self.conflicts.1.clone();
        let sections = if self.cfg.section_colors && ["latex", "tex"].contains(&d.lang.as_str()) {
            if self.sections.0 != (d.id, d.version) {
                self.sections = ((d.id, d.version), crate::latex::sections(d.text.lines().map(|l| l.to_string())));
            }
            self.sections.1.clone()
        } else {
            vec![]
        };
        let mut problems: Vec<(usize, usize, Severity, String)> = {
            let (a, b) = (d.line_start(v.row(d, first.min(v.rows() - 1)).line), d.line_end(last_line));
            d.problems.iter().filter(|p| p.end >= a && p.start <= b).map(|p| (p.start, p.end, p.severity, p.message.clone())).collect()
        };
        problems.sort_by_key(|p| p.2 as u8);

        let (asc, fh) = g.metrics(Family::Mono, self.cfg.font);
        let mut cells = vec![];
        let old = g.push_clip(r);
        let mut drawn = vec![];
        let mut carets = vec![];
        for n in first..=last.min(v.rows() - 1) {
            let row = v.row(d, n);
            let y = r.y + n as i32 * line - v.top as i32;
            let start = d.line_start(row.line);
            // Carets and buttons are found again with every paint, however little of the window it covers.
            let needed = v.sels.iter().any(|s| s.head >= start + row.from && s.head <= start + row.to) || conflicts.iter().any(|c| c.start == row.line);
            if !needed && !g.is_visible(rect(r.x, y, r.w, line)) {
                continue;
            }
            let full = rect(inner.x, y, r.right() - inner.x, line);
            if let Some(i) = sections.partition_point(|s| s.0 <= row.line).checked_sub(1).filter(|i| row.line < sections[*i].1) {
                let c = SECTIONS[i % SECTIONS.len()];
                g.fill(full, with_alpha(c, if row.line == sections[i].0 { 90 } else { 26 }));
                g.fill(rect(inner.x - self.px(4.0), y, self.px(3.0), line), c);
            }
            if row.line == caret_line && here && main.is_empty() {
                g.fill(rect(r.x, y, r.w, line), hi);
                if hi >> 24 == 0 {
                    g.fill(rect(full.x, y, full.w, 1), hi_edge);
                    g.fill(rect(full.x, y + line - 1, full.w, 1), hi_edge);
                }
            }
            let conflict = conflicts.iter().find(|c| row.line >= c.start && row.line <= c.end).copied();
            if let Some(c) = conflict {
                let key = if row.line == c.start {
                    "merge.currentHeaderBackground"
                } else if row.line == c.end {
                    "merge.incomingHeaderBackground"
                } else if row.line < c.base.unwrap_or(c.middle) {
                    "merge.currentContentBackground"
                } else if row.line > c.middle {
                    "merge.incomingContentBackground"
                } else {
                    ""
                };
                if !key.is_empty() {
                    g.fill(full, self.color(key));
                }
            }
            let worst = problems.iter().find(|p| d.line_of(p.0) == row.line && p.2 != Severity::Hint).cloned();
            if let (true, Some(w)) = (self.cfg.inline_problems, &worst) {
                g.fill(full, with_alpha(self.color(severity(w.2).1), 22));
            }

            // Text is drawn last, but its cells are needed for everything else, so it is measured first.
            let clip = g.push_clip(inner);
            let x0 = inner.x as f32 - v.left + row.indent as f32 * cw;
            cells.clear();
            let mut at = row.cell;
            for c in d.text.line(row.line).chars().skip(row.from).take(row.to - row.from) {
                cells.push(at - row.cell);
                at += cell_width(c, at, d.tab);
            }
            cells.push(at - row.cell);
            let span = |a: usize, b: usize| -> Option<Rect> {
                let (a, b) = (a.max(start + row.from), b.min(start + row.to));
                let i = |p: usize| x0 + cells[(p - start - row.from).min(cells.len() - 1)] as f32 * cw;
                (a < b).then(|| rect(i(a).round() as i32, y, (i(b).round() - i(a).round()) as i32, line))
            };
            if let Some(w) = &same {
                let t: Vec<char> = d.text.line(row.line).chars().collect();
                let c = self.color("editor.selectionHighlightBackground");
                let edge = with_alpha(if c >> 24 == 0 { fore } else { c }, 170);
                let mut i = row.from;
                while i + w.len() <= t.len().min(row.to) {
                    if t[i..i + w.len()] == w[..] && start + i != main.start() {
                        if let Some(s) = span(start + i, start + i + w.len()) {
                            g.fill(s, c);
                            g.frame(s, edge);
                        }
                        i += w.len();
                    } else {
                        i += 1;
                    }
                }
            }
            for m in find[find.partition_point(|m| m.1 <= start + row.from)..].iter().take_while(|m| m.0 < start + row.to) {
                if let Some(s) = span(m.0, m.1) {
                    let on = *m == (main.start(), main.end());
                    g.fill(s, self.color(if on { "editor.findMatchBackground" } else { "editor.findMatchHighlightBackground" }));
                }
            }
            for s in &v.sels {
                if s.is_empty() || s.start() > start + row.to || s.end() < start + row.from {
                    continue;
                }
                let mut b = span(s.start(), s.end()).unwrap_or_else(|| rect((x0 + cells[(s.start().max(start + row.from) - start - row.from).min(cells.len() - 1)] as f32 * cw) as i32, y, 0, line));
                if row.last && s.end() > start + row.to {
                    b.w += (cw / 2.0) as i32;
                }
                g.fill(b, sel_color);
            }
            if let Some((a, b)) = pair {
                for p in [a, b] {
                    if let Some(s) = span(p, p + 1) {
                        g.fill(s, self.color("editorBracketMatch.background"));
                        g.frame(s, self.color("editorBracketMatch.border"));
                    }
                }
            }
            for c in &self.cfg.rulers {
                g.fill(rect((inner.x as f32 - v.left + *c as f32 * cw) as i32, y, 1, line), self.color("editorRuler.foreground"));
            }
            if self.cfg.guides && row.from == 0 {
                let mut l = row.line;
                let blank = |l: usize| d.text.line(l).chars().all(char::is_whitespace);
                while blank(l) && l + 1 < d.line_count() && l < row.line + 30 {
                    l += 1;
                }
                let level = d.text.line(l).chars().take_while(|c| *c == ' ' || *c == '\t').fold(0, |a, c| a + cell_width(c, a, d.tab));
                for k in (0..level).step_by(d.tab.max(1) as usize) {
                    g.fill(rect((x0 + k as f32 * cw) as i32, y, 1, line), guide);
                }
            }
            let place = Place { x: x0, cw, h: line, base: (y as f32 + (line as f32 - fh) / 2.0 + asc).round() as i32 };
            self.line_text(g, d, row.line, row.from, row.to, row.cell, &place, &mut drawn);
            let end_x = x0 + *cells.last().unwrap_or(&0) as f32 * cw;
            for p in problems.iter().rev() {
                // An empty range still shows something.
                let s = span(p.0, p.1.max(p.0 + 1)).or_else(|| (row.last && p.0 == start + row.to).then(|| rect(end_x as i32, y, cw as i32, line)));
                if let Some(s) = s {
                    let c = self.color(severity(p.2).1);
                    if p.2 == Severity::Hint { g.fill(rect(s.x, y + line - self.px(3.0), self.px(10.0), 1), c) } else { g.squiggle(s.x, y + line - self.px(5.0), s.w, c, self.px(1.0)) }
                }
            }
            let mut after = end_x + 2.0 * cw;
            if row.last && v.is_folded(row.line) {
                let b = rect(end_x as i32 + self.px(6.0), y + self.px(4.0), self.px(26.0), line - self.px(8.0));
                g.round(b, self.px(3.0), with_alpha(fore, 40));
                g.icon(Family::Icons, self.cfg.ui, b, 0xea7c, fore);
                after += b.w as f32;
            }
            if let (true, true, Some(w)) = (self.cfg.inline_problems, row.last, &worst) {
                let msg = w.3.lines().next().unwrap_or("");
                let b = rect(after as i32, y, inner.right() - after as i32, line);
                if b.w > self.px(60.0) {
                    g.text_in(Family::Mono, ITALIC, self.cfg.font * 0.9, b, msg, with_alpha(self.color(severity(w.2).1), 210));
                }
            }
            for s in &v.sels {
                let i = s.head.wrapping_sub(start + row.from);
                if s.head >= start + row.from && i < cells.len() && (s.head < start + row.to || row.last) {
                    carets.push((rect((x0 + cells[i] as f32 * cw).round() as i32 - 1, y + self.px(1.0), self.px(1.7).max(2), line - self.px(2.0)), *s == main));
                }
            }
            g.set_clip(clip);
            if let Some(c) = conflict.filter(|c| c.start == row.line) {
                let mut x = inner.right();
                for (label, ours, theirs) in [("Accept Both", true, true), ("Accept Incoming", false, true), ("Accept Current", true, false)] {
                    let w = g.measure(Family::Ui, 0, self.cfg.small, label) + self.px(16.0);
                    x -= w + self.px(6.0);
                    let b = rect(x, y + 1, w, line - 2);
                    let hot = self.hit(b, "", move |app| {
                        app.group = gi;
                        app.resolve_conflict(c, ours, theirs);
                    });
                    g.round(b, self.px(4.0), self.color(if hot { "button.hoverBackground" } else { "button.background" }));
                    self.small(g, rect(b.x + self.px(8.0), b.y, w, b.h), label, self.color("button.foreground"));
                }
            }

            // Left of the text.
            if row.from == 0 {
                if self.cfg.numbers {
                    let t = (row.line + 1).to_string();
                    let w = (t.len() as f32 * cw) as i32;
                    let right = r.x + self.px(14.0) + (digits * cw) as i32;
                    g.text_at(Family::Mono, 0, self.cfg.font, right - w, place.base, &t, if row.line == caret_line && here { num_on } else { num });
                }
                let folded = v.is_folded(row.line);
                if (in_gutter || folded) && d.can_fold(row.line) {
                    g.icon(Family::Icons, self.cfg.ui, rect(inner.x - self.px(20.0), y, self.px(16.0), line), if folded { 0xeab6 } else { 0xeab4 }, num_on);
                }
            }
            let mark = d.marks.iter().find(|m| row.line >= m.0 && row.line < m.0 + m.1.max(1));
            if let Some(m) = mark {
                let x = inner.x - self.px(24.0);
                match m.2 {
                    Mark::Added => g.fill(rect(x, y, self.px(3.0), line), self.color("editorGutter.addedBackground")),
                    Mark::Changed => g.fill(rect(x, y, self.px(3.0), line), self.color("editorGutter.modifiedBackground")),
                    Mark::Deleted => g.fill(rect(x, y - self.px(2.0), self.px(8.0), self.px(4.0)), self.color("editorGutter.deletedBackground")),
                }
            }
        }
        let caret_color = self.color("editorCursor.foreground");
        if here && (focus || matches!(self.focus, Focus::Field(_))) {
            let many = carets.len() > 1;
            for (c, m) in &carets {
                if *m && focus {
                    self.caret = Some(if many { r } else { *c });
                }
                if self.caret_on && focus {
                    g.fill(*c, caret_color);
                }
            }
        }
        g.set_clip(old);
        if v.top > 0.0 {
            for i in 0..self.px(4.0) {
                g.fill(rect(inner.x, r.y + i, r.w - gutter, 1), with_alpha(self.color("widget.shadow"), (40 - i * 40 / self.px(4.0).max(1)) as u8));
            }
        }
        if map > 0 {
            self.draw_map(g, rect(inner.right(), r.y, map, r.h), gi, v, d, same.as_deref());
        }
        // The scroll bar, with marks for what is where.
        let bar = rect(r.right() - side, r.y, side, r.h);
        let rows = v.rows().max(r.h as u32 / line as u32) as f32;
        let mut tick = |row: u32, x: i32, w: i32, c: u32| g.fill(rect(bar.x + x, bar.y + (row as f32 / rows * bar.h as f32) as i32, w, self.px(3.0)), c);
        for m in d.marks.iter().take(500) {
            let c = self.color(match m.2 {
                Mark::Added => "editorGutter.addedBackground",
                Mark::Changed => "editorGutter.modifiedBackground",
                Mark::Deleted => "editorGutter.deletedBackground",
            });
            tick(v.place(d, d.line_start(m.0.min(d.line_count() - 1))).0, 0, self.px(3.0), c);
        }
        for m in find.iter().take(1000) {
            tick(v.place(d, m.0).0, self.px(4.0), self.px(5.0), with_alpha(self.color("editor.findMatchHighlightBackground"), 200));
        }
        for p in d.problems.iter().filter(|p| p.severity != Severity::Hint).take(500) {
            tick(v.place(d, p.start).0, self.px(9.0), self.px(5.0), self.color(severity(p.severity).1));
        }
        if !find.is_empty() {
            self.find.matches = find;
        }
        self.bar(g, r, Area::Editor(gi), v.top, content);
    }

    // --- the code map ---

    /// Height of a row on the map.
    fn map_line(&self) -> i32 {
        self.px(2.0).max(2)
    }

    /// How far the map of a long text is scrolled.
    fn map_top(&self, v: &View, h: i32) -> i32 {
        let more = v.rows() as f32 * self.map_line() as f32 - h as f32;
        let max = (v.rows() - 1) as f32 * self.cfg.line as f32;
        if more > 0.0 && max > 0.0 { (v.top / max * more) as i32 } else { 0 }
    }

    /// The whole text small, to see where one is and to go elsewhere.
    fn draw_map(&mut self, g: &mut Gfx, r: Rect, gi: usize, v: &View, d: &Doc, same: Option<&[char]>) {
        let (lh, line, rows) = (self.map_line(), self.cfg.line, v.rows() as i32);
        let off = self.map_top(v, r.h);
        let max = (rows - 1) as f32 * line as f32;
        let len = ((rows - 1) * lh - (rows * lh - r.h).max(0)).max(1);
        let shown = rect(r.x, r.y + (v.top / line as f32 * lh as f32) as i32 - off, r.w, (r.h as f32 / line as f32 * lh as f32) as i32);
        let hot = self.hit(r, "", move |app| {
            let y = app.mouse.1;
            let mut grab = y - shown.y;
            if !shown.has(shown.x, y) {
                let top = (((y - r.y + off) / lh * line) as f32 - r.h as f32 / 2.0).clamp(0.0, max);
                grab = y - r.y - (top / max.max(1.0) * len as f32) as i32;
            }
            app.group = gi;
            app.drag = Some(Drag::Map { group: gi, grab, y0: r.y, len, max });
            app.dragged();
        });
        if !g.is_visible(r) {
            return;
        }
        let old = g.push_clip(r);
        g.fill(r, self.color("editor.background") | 0xff000000);
        let cell = self.px(1.0).max(1);
        let base = self.reg.theme.base;
        let mark = self.color("editor.selectionHighlightBackground");
        let sections = if self.cfg.section_colors && self.sections.0 == (d.id, d.version) { self.sections.1.clone() } else { vec![] };
        for n in off / lh..=((off + r.h) / lh).min(rows - 1) {
            let l = v.line_of_row(n as u32);
            // Finding the parts of a very long line takes too long.
            if d.cells(l) > 3000 {
                continue;
            }
            let row = v.row(d, n as u32);
            let y = r.y + n * lh - off;
            if let Some(i) = sections.iter().position(|s| l >= s.0 && l < s.1) {
                let c = SECTIONS[i % SECTIONS.len()];
                g.fill(rect(r.x, y, r.w, lh), with_alpha(c, if l == sections[i].0 { 110 } else { 34 }));
            }
            let tokens = d.tokens(l);
            let (mut t, mut byte, mut at) = (0, 0, row.cell);
            let left = r.x + self.px(4.0) + row.indent as i32 * cell;
            // Neighbours of one colour are one piece.
            let mut piece = (left, left, 0u32);
            for (i, c) in d.text.line(l).chars().enumerate().take(row.to) {
                while tokens.get(t + 1).is_some_and(|n| n.start as usize <= byte) {
                    t += 1;
                }
                byte += c.len_utf8();
                if i < row.from {
                    continue;
                }
                let x = left + (at - row.cell) as i32 * cell;
                at += cell_width(c, at, d.tab);
                if x > r.right() {
                    break;
                }
                let color = if c.is_whitespace() { 0 } else { with_alpha(tokens.get(t).map_or(base, |t| self.reg.scopes.style(t.scope)).fg, 140) };
                if color != piece.2 {
                    g.fill(rect(piece.0, y, piece.1 - piece.0, lh - 1), piece.2);
                    piece = (x, x, color);
                }
                piece.1 = x + cell;
            }
            g.fill(rect(piece.0, y, piece.1 - piece.0, lh - 1), piece.2);
            // The same text as the selected.
            if let Some(w) = same {
                let t: Vec<char> = d.text.line(l).chars().take(row.to).collect();
                let mut i = row.from;
                while i + w.len() <= t.len() {
                    if t[i..i + w.len()] != *w {
                        i += 1;
                        continue;
                    }
                    let to = t[..i].iter().fold(0, |a, c| a + cell_width(*c, a, d.tab));
                    let x = left + (to - row.cell) as i32 * cell;
                    g.fill(rect(x, y, (w.len() as i32 * cell).max(self.px(5.0)), lh), with_alpha(mark, 230));
                    i += w.len();
                }
            }
        }
        let dragged = matches!(self.drag, Some(Drag::Map { group, .. }) if group == gi);
        g.fill(shown, with_alpha(self.color("editor.foreground"), if dragged { 60 } else if hot { 44 } else { 26 }));
        g.set_clip(old);
    }

    /// Visual row and cell under the mouse.
    fn text_place(&mut self, gi: usize) -> (u32, f32) {
        let gr = &self.groups[gi];
        let Some(Body::Text(v)) = gr.tabs.get(gr.active).map(|t| &t.body) else { return (0, 0.0) };
        let cw = self.gfx.as_mut().map_or(8.0, |g| g.advance(Family::Mono, self.cfg.font, '0'));
        let y = (self.mouse.1 - gr.text.y) as f32 + v.top;
        let x = (self.mouse.0 - gr.text.x - gr.gutter) as f32 + v.left;
        ((y.max(0.0) / self.cfg.line as f32) as u32, x.max(0.0) / cw)
    }

    fn text_click(&mut self, gi: usize) {
        self.group = gi;
        self.focus = Focus::Editor;
        self.suggest = None;
        self.palette = None;
        let (row, cell) = self.text_place(gi);
        let (ctrl, shift, alt) = self.mods;
        let clicks = self.clicks;
        let mut grip = (0, 0);
        self.view_only(|v, d| {
            v.column = None;
            v.stops.clear();
            let p = v.at(d, row, cell);
            grip = (p, p);
            if alt && shift {
                v.column = Some((row, cell.round() as u32));
                v.set(Sel::at(p));
            } else if alt && !ctrl {
                match v.sels.iter().position(|s| s.head == p) {
                    Some(i) if v.sels.len() > 1 => _ = v.sels.remove(i),
                    _ => v.sels.push(Sel::at(p)),
                }
            } else if shift {
                let a = v.main().anchor;
                v.set(Sel::new(a, p));
                grip = (a, a);
            } else if clicks == 2 {
                let w = d.word_at(p);
                grip = (w.start, w.end);
                v.set(Sel::new(w.start, w.end));
            } else if clicks > 2 {
                let l = d.line_of(p);
                grip = (d.line_start(l), if l + 1 < d.line_count() { d.line_start(l + 1) } else { d.len() });
                v.set(Sel::new(grip.0, grip.1));
            } else {
                v.set(Sel::at(p));
            }
        });
        self.grip = grip;
        self.groups[gi].reveal = None;
        if ctrl && !shift && !alt {
            return self.definition();
        }
        if !alt || shift {
            self.drag = Some(Drag::Text { group: gi });
        }
    }

    pub fn drag_text(&mut self, gi: usize) {
        if gi >= self.groups.len() || gi != self.group {
            return;
        }
        let (row, cell) = self.text_place(gi);
        let (grip, clicks) = (self.grip, self.clicks);
        self.view_only(|v, d| {
            if let Some(c) = v.column {
                return v.select_column(d, c, (row, cell.round() as u32));
            }
            let p = v.at(d, row, cell);
            let (a, b) = match clicks {
                2 => {
                    let w = d.word_at(p);
                    if w.contains(&p) { (w.start, w.end) } else { (p, p) }
                }
                n if n > 2 => {
                    let l = d.line_of(p);
                    (d.line_start(l), if l + 1 < d.line_count() { d.line_start(l + 1) } else { d.len() })
                }
                _ => (p, p),
            };
            v.set(if p < grip.0 { Sel::new(grip.1, a) } else { Sel::new(grip.0, b.max(grip.1)) });
        });
        self.groups[gi].reveal = None;
    }

    fn gutter_click(&mut self, gi: usize) {
        self.group = gi;
        self.focus = Focus::Editor;
        let (row, _) = self.text_place(gi);
        let x = self.mouse.0 - self.groups[gi].text.x;
        let gutter = self.groups[gi].gutter;
        let (fold, mark) = (x > gutter - self.px(20.0), x > gutter - self.px(27.0));
        let mut changes = false;
        self.view_only(|v, d| {
            let l = v.row(d, row.min(v.rows() - 1)).line;
            if fold {
                return v.toggle_fold(d, l);
            }
            if mark && d.marks.iter().any(|m| l >= m.0 && l < m.0 + m.1.max(1)) {
                changes = true;
                return;
            }
            let end = if l + 1 < d.line_count() { d.line_start(l + 1) } else { d.len() };
            v.set(Sel::new(d.line_start(l), end));
        });
        self.groups[gi].reveal = None;
        if changes {
            self.run("git.openChange");
        }
    }

    fn text_menu(&mut self, gi: usize) {
        self.group = gi;
        self.focus = Focus::Editor;
        let (row, cell) = self.text_place(gi);
        self.view_only(|v, d| {
            let p = v.at(d, row, cell);
            if !v.sels.iter().any(|s| !s.is_empty() && s.range().contains(&p)) {
                v.set(Sel::at(p));
            }
        });
        self.groups[gi].reveal = None;
        let mut ids = vec!["editor.action.revealDefinition", "editor.action.goToReferences", "editor.action.rename", "editor.action.quickFix", "editor.action.formatDocument", "-"];
        if self.doc().is_none_or(|d| self.server_name(d.id).is_none()) {
            ids = vec!["editor.action.rename", "editor.action.formatDocument", "-"];
        }
        ids.extend(["editor.action.clipboardCutAction", "editor.action.clipboardCopyAction", "editor.action.clipboardPasteAction", "-", "codeStudio.runFile", "git.openChange", "git.fileHistory"]);
        if self.terms.iter().any(|t| t.agent.is_some() && t.ended.is_none()) {
            ids.extend(["-", "codeStudio.agent.file", "codeStudio.agent.selection"]);
        }
        let m = ids.into_iter().map(|i| if i == "-" { MenuItem { label: String::new(), key: String::new(), run: None } } else { self.menu_cmd(i) }).collect();
        self.popup(m);
    }

    // --- hover ---

    pub fn hover_text(&mut self) {
        let (x, y) = self.mouse;
        if self.over.iter().any(|o| o.has(x, y)) {
            return;
        }
        let Some(gi) = self.groups.iter().position(|g| g.text.has(x, y) && x > g.text.x + g.gutter) else { return };
        let (row, cell) = self.text_place(gi);
        let gr = &self.groups[gi];
        let Some(Body::Text(v)) = gr.tabs.get(gr.active).map(|t| &t.body) else { return };
        let Some(d) = self.docs.get(&v.doc) else { return };
        if row >= v.rows() {
            return;
        }
        let p = v.at(d, row, cell - 0.5);
        let r = v.row(d, row);
        if cell > (r.indent + d.cells(r.line).saturating_sub(r.cell)) as f32 + 0.5 {
            return;
        }
        let y0 = gr.text.y + row as i32 * self.cfg.line - v.top as i32;
        let id = v.doc;
        self.show_hover(id, p, (x, y0), false);
    }

    /// Problems and what the language server knows about a place.
    pub fn show_hover(&mut self, id: u32, p: usize, at: (i32, i32), stay: bool) {
        let Some(d) = self.docs.get(&id) else { return };
        let problems: Vec<String> = d.problems.iter().filter(|x| x.start <= p && p <= x.end.max(x.start + 1)).map(|x| if x.source.is_empty() { x.message.clone() } else { format!("{} [{}]", x.message, x.source) }).collect();
        let own = problems.join("\n");
        let cw = (self.cfg.font * 0.6) as i32;
        let area = (!stay).then(|| rect(at.0 - 4 * cw, at.1, 8 * cw, self.cfg.line));
        let show = move |app: &mut App, text: String| {
            if text.trim().is_empty() || !stay && area.is_some_and(|a| !a.has(app.mouse.0, app.mouse.1)) {
                return;
            }
            app.tip = Some(Tip { text, at, strong: (0, 0), below: false, area, mono: true });
            app.redraw();
        };
        let empty = d.word_at(p).is_empty();
        if !own.is_empty() {
            show(self, own.clone());
        }
        if empty {
            return;
        }
        self.ask_hover(id, p, move |app, t| {
            let all = if own.is_empty() { t } else if t.is_empty() { own.clone() } else { format!("{own}\n\n{t}") };
            show(app, all)
        });
    }

    // --- things that float over the text ---

    pub fn draw_suggest(&mut self, g: &mut Gfx) {
        let Some(s) = self.suggest.take() else { return };
        let caret = self.caret.filter(|_| self.focus == Focus::Editor);
        let at = self.view().filter(|v| v.doc == s.doc).map(|v| v.main().head);
        let (Some(c), Some(at)) = (caret, at) else { return };
        let row = self.cfg.line;
        let cw = g.advance(Family::Mono, self.cfg.font, '0');
        let shown = s.shown.len().min(10) as i32;
        let size = self.cfg.font * 0.95;
        let widest = s.shown.iter().take(60).map(|x| { let i = &s.items[x.0]; (i.label.chars().count() + i.detail.chars().count().min(40) + 3) as f32 * cw }).fold(0.0, f32::max);
        let w = (widest as i32 + self.px(40.0)).clamp(self.px(280.0), self.px(640.0)).min(self.size.0 - 20);
        let h = shown * row + 2;
        let x = (c.x - ((at - s.start) as f32 * cw) as i32 - self.px(30.0)).clamp(4, (self.size.0 - w - 4).max(4));
        let y = if c.bottom() + h + self.px(30.0) > self.size.1 { c.y - h - self.px(2.0) } else { c.bottom() + self.px(2.0) };
        let r = rect(x, y, w, h);
        let back = self.color("editorSuggestWidget.background") | 0xff000000;
        g.shadow(r, self.color("widget.shadow"));
        g.round_frame(r, self.px(4.0), over(self.color("editorSuggestWidget.border"), back), back);
        self.block(r);
        let l = r.inset(1);
        let content = s.shown.len() as f32 * row as f32;
        let top = self.area(l, Area::Completion, content);
        let old = g.push_clip(l);
        let (fore, hi) = (self.color("editorSuggestWidget.foreground"), self.color("editorSuggestWidget.highlightForeground"));
        let (asc, fh) = g.metrics(Family::Mono, size);
        for (n, (i, marks)) in s.shown.iter().enumerate().skip((top / row as f32) as usize).take(12) {
            let item = &s.items[*i];
            let b = rect(l.x, l.y + n as i32 * row - top as i32, l.w, row);
            let hot = self.hit(b.and(&l), "", move |app| {
                if let Some(s) = &mut app.suggest {
                    s.sel = n;
                }
                app.accept();
            });
            if n == s.sel || hot {
                g.fill(b, if n == s.sel { self.color("editorSuggestWidget.selectedBackground") } else { self.color("list.hoverBackground") });
            }
            g.icon(Family::Icons, self.cfg.ui, rect(b.x + self.px(4.0), b.y, self.px(20.0), row), crate::cmd::completion_icon(item.kind), if item.kind == 15 { fore } else { hi });
            let base = (b.y as f32 + (row as f32 - fh) / 2.0 + asc).round() as i32;
            let mut x = (b.x + self.px(29.0)) as f32;
            for (k, ch) in item.label.chars().enumerate() {
                x += g.char(Family::Mono, if marks.contains(&k) { BOLD } else { 0 }, size, x, base, ch, if marks.contains(&k) { hi } else { fore });
            }
            let room = b.right() - x as i32 - self.px(30.0);
            if room > self.px(50.0) && !item.detail.is_empty() {
                let dw = g.measure(Family::Ui, 0, self.cfg.small, &item.detail).min(room);
                self.small(g, rect(b.right() - dw - self.px(14.0), b.y, dw + 1, row), &item.detail, with_alpha(fore, 150));
            }
        }
        g.set_clip(old);
        self.bar(g, l, Area::Completion, top, content);
        self.suggest = Some(s);
    }

    fn draw_find(&mut self, g: &mut Gfx, r: Rect) {
        self.update_find();
        let row = self.px(38.0);
        let w = self.px(500.0).min(r.w - self.px(20.0));
        if w < self.px(200.0) {
            return;
        }
        let b = rect(r.right() - w - self.px(18.0), r.y, w, row * (1 + self.find.replace as i32));
        let back = self.color("editorWidget.background") | 0xff000000;
        g.shadow(b, self.color("widget.shadow"));
        g.round_frame(b, self.px(5.0), over(self.color("editorWidget.border"), back), back);
        self.block(b);
        let fore = self.color("editorWidget.foreground");
        let pad = self.px(5.0);
        let bw = self.px(28.0);
        let h = self.px(28.0);
        let mut line = rect(b.x + pad, b.y + pad, b.w - 2 * pad, h);
        let open = self.find.replace;
        self.button(g, line.cut_left(self.px(22.0)), if open { 0xeab4 } else { 0xeab6 }, "Replace", fore, |app| app.find.replace = !app.find.replace);
        self.button(g, line.cut_right(bw), 0xea76, "Close (Esc)", fore, |app| {
            app.find.open = false;
            app.focus = Focus::Editor;
        });
        self.button(g, line.cut_right(bw), 0xea9a, "Next (Enter)", fore, |app| app.find_next(1));
        self.button(g, line.cut_right(bw), 0xeaa1, "Previous (Shift+Enter)", fore, |app| app.find_next(-1));
        let label = line.cut_right(self.px(100.0));
        self.input(g, line, Field::Find, "Find");
        let q = self.find.q.clone();
        self.switches(g, line, &q, |app, i| {
            let q = &mut app.find.q;
            match i {
                0 => q.regex = !q.regex,
                1 => q.word = !q.word,
                _ => q.case = !q.case,
            }
            app.find.key = (0, 0);
        });
        let at = self.view().map(|v| v.main()).and_then(|s| self.find.matches.iter().position(|m| *m == (s.start(), s.end())));
        let (text, color) = match self.find.matches.len() {
            _ if self.find.error => ("Bad expression".to_string(), self.color("errorForeground")),
            0 if self.find.q.text.is_empty() => (String::new(), fore),
            0 => ("No results".into(), self.color("errorForeground")),
            n => (format!("{} of {n}", at.map_or("?".into(), |a| (a + 1).to_string())), fore),
        };
        self.small(g, rect(label.x + self.px(8.0), label.y, label.w - self.px(8.0), label.h), &text, color);
        if open {
            let mut line = rect(b.x + pad + self.px(22.0), b.y + row + self.px(1.0), b.w - 2 * pad - self.px(22.0), h);
            line.cut_right(self.px(100.0) + bw);
            let all = line.cut_right(bw);
            let one = line.cut_right(bw);
            self.input(g, line, Field::Replace, "Replace");
            self.button(g, one, 0xeb3d, "Replace (Enter)", fore, |app| app.replace_next(false));
            self.button(g, all, 0xeb3c, "Replace all (Ctrl+Enter)", fore, |app| app.replace_next(true));
        }
    }

    // --- differences ---

    fn draw_diff(&mut self, g: &mut Gfx, r: Rect, gi: usize, d: &mut DiffTab) {
        let line = self.cfg.line;
        let cw = g.advance(Family::Mono, self.cfg.font, '0');
        let content = d.rows.len() as f32 * line as f32 + r.h as f32 / 2.0;
        d.top = d.top.clamp(0.0, (content - r.h as f32).max(0.0)).round();
        self.areas.push((r, Area::Editor(gi)));
        self.hit(r, "", move |app| {
            app.group = gi;
            app.focus = Focus::Editor;
            if app.clicks == 2 {
                app.open_from_diff();
            }
        });
        let first = (d.top / line as f32) as usize;
        let last = (first + (r.h / line) as usize + 2).min(d.rows.len());
        let upto = |right: bool| d.rows[first.min(last)..last].iter().rev().find_map(|x| if right { x.1 } else { x.0 }).unwrap_or(0);
        let (a, b) = (upto(false), upto(true));
        if !d.left.colour(&mut self.reg, &self.index, a, 20) | !d.right.colour(&mut self.reg, &self.index, b, 20) {
            self.later(Later::Colour, 10);
        }
        let half = (r.w - self.px(14.0)) / 2;
        let digits = d.left.line_count().max(d.right.line_count()).to_string().len().max(3) as f32;
        let gutter = (digits * cw) as i32 + self.px(20.0);
        let (asc, fh) = g.metrics(Family::Mono, self.cfg.font);
        let num = self.color("editorLineNumber.foreground");
        let old = g.push_clip(r);
        let mut cells = vec![];
        for n in first..last {
            let (l, rt, changed) = d.rows[n];
            let y = r.y + n as i32 * line - d.top as i32;
            // What is really different within a changed line.
            let inner = l.zip(rt).filter(|_| changed).map(|(l, r)| {
                let (a, b): (Vec<char>, Vec<char>) = (d.left.line_text(l).chars().collect(), d.right.line_text(r).chars().collect());
                let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
                let tail = a[same..].iter().rev().zip(b[same..].iter().rev()).take_while(|(x, y)| x == y).count();
                (same, a.len() - tail, b.len() - tail)
            });
            for (side, doc, at) in [(0, &d.left, l), (1, &d.right, rt)] {
                let x = r.x + side * half;
                let b = rect(x, y, half - 1, line);
                let clip = g.push_clip(b);
                match at {
                    Some(l) => {
                        let (whole, part) = if side == 0 { ("diffEditor.removedLineBackground", "diffEditor.removedTextBackground") } else { ("diffEditor.insertedLineBackground", "diffEditor.insertedTextBackground") };
                        if changed {
                            g.fill(b, self.color(whole));
                        }
                        let base = (y as f32 + (line as f32 - fh) / 2.0 + asc).round() as i32;
                        let t = (l + 1).to_string();
                        g.text_at(Family::Mono, 0, self.cfg.font, x + gutter - self.px(12.0) - (t.len() as f32 * cw) as i32, base, &t, num);
                        g.push_clip(rect(x + gutter, y, half - gutter, line));
                        let place = Place { x: (x + gutter) as f32 - d.across, cw, h: line, base };
                        if let Some((from, ae, be)) = inner {
                            let to = if side == 0 { ae } else { be };
                            let mut at = 0;
                            let mut span = (0, 0);
                            for (i, c) in doc.text.line(l).chars().enumerate() {
                                if i == from {
                                    span.0 = at;
                                }
                                if i == to {
                                    span.1 = at;
                                }
                                at += cell_width(c, at, doc.tab);
                            }
                            if to > from {
                                let e = if span.1 > span.0 { span.1 } else { at };
                                g.fill(rect((place.x + span.0 as f32 * cw) as i32, y, ((e - span.0) as f32 * cw) as i32, place.h), self.color(part));
                            }
                        }
                        self.line_text(g, doc, l, 0, usize::MAX, 0, &place, &mut cells);
                    }
                    None => g.fill(b, with_alpha(num, 22)),
                }
                g.set_clip(clip);
            }
        }
        g.fill(rect(r.x + half - 1, r.y, 1, r.h), self.color("editorGroup.border"));
        if d.rows.iter().all(|x| !x.2) {
            let c = self.color("descriptionForeground");
            self.ui(g, rect(r.x + half + self.px(20.0), r.bottom() - self.px(40.0), half, self.px(30.0)), "The texts are the same", c);
        }
        g.set_clip(old);
        let bar = rect(r.right() - self.px(14.0), r.y, self.px(14.0), r.h);
        for (i, x) in d.rows.iter().enumerate().filter(|x| x.1.2) {
            let c = self.color(if x.1.is_none() { "editorGutter.deletedBackground" } else if x.0.is_none() { "editorGutter.addedBackground" } else { "editorGutter.modifiedBackground" });
            g.fill(rect(bar.x, bar.y + (i as f32 / d.rows.len() as f32 * bar.h as f32) as i32, self.px(4.0), self.px(2.0)), c);
        }
        self.bar(g, r, Area::Editor(gi), d.top, content);
    }

    fn open_from_diff(&mut self) {
        let (y, line) = (self.mouse.1 - self.groups[self.group].text.y, self.cfg.line);
        let Some(Tab { body: Body::Diff(d), .. }) = self.tab() else { return };
        let n = ((y as f32 + d.top) / line as f32) as usize;
        let l = d.rows[..=n.min(d.rows.len().saturating_sub(1))].iter().rev().find_map(|r| r.1).unwrap_or(0);
        if let Some(p) = d.file.clone() {
            self.open_at(&p, Some((l, 0)), false);
        }
    }

    // --- welcome ---

    fn welcome(&mut self, g: &mut Gfx, r: Rect) {
        let w = self.px(560.0).min(r.w - self.px(40.0));
        let mut b = rect(r.x + (r.w - w) / 2, r.y + (r.h / 9).max(self.px(20.0)), w, r.h);
        let old = g.push_clip(r);
        let (fore, dim, link) = (self.color("foreground"), self.color("descriptionForeground"), self.color("textLink.foreground"));
        let t = b.cut_top(self.px(50.0));
        g.text_in(Family::Ui, 0, self.cfg.ui * 2.1, t, "Code Studio", fore);
        b.cut_top(self.px(16.0));
        for (icon, id) in [(0xea7f, "workbench.action.files.newUntitledFile"), (0xea94, "workbench.action.files.openFile"), (0xeaf7, "workbench.action.files.openFolder"), (0xea82, "codeStudio.openProject"), (0xeb3e, "git.clone"), (0xeac6, "workbench.action.selectTheme")] {
            let l = b.cut_top(self.px(32.0));
            let m = self.menu_cmd(id);
            let run = cmd(id);
            let hot = self.hit(l, "", move |app| run(app));
            if hot {
                g.round(l, self.px(4.0), self.color("list.hoverBackground"));
            }
            g.icon(Family::Icons, self.cfg.ui * 1.15, rect(l.x + self.px(6.0), l.y, self.px(22.0), l.h), icon, link);
            self.ui(g, rect(l.x + self.px(38.0), l.y, l.w, l.h), &m.label, link);
            let kw = g.measure(Family::Ui, 0, self.cfg.small, &m.key);
            self.small(g, rect(l.right() - kw - self.px(8.0), l.y, kw + 1, l.h), &m.key, dim);
        }
        if !self.recent.is_empty() {
            b.cut_top(self.px(18.0));
            g.text_in(Family::Ui, BOLD, self.cfg.ui, b.cut_top(self.px(32.0)), "Recent", fore);
            for p in self.recent.clone().into_iter().take(8) {
                let l = b.cut_top(self.px(29.0));
                if l.bottom() > r.bottom() {
                    break;
                }
                let q = p.clone();
                let hot = self.hit(l, "", move |app| app.open_any(&q));
                if hot {
                    g.round(l, self.px(4.0), self.color("list.hoverBackground"));
                }
                let l = rect(l.x, l.y, l.w - self.px(28.0), l.h);
                if hot {
                    let q = p.clone();
                    self.button(g, rect(l.right(), l.y, self.px(26.0), l.h), 0xea76, "Remove from this list", fore, move |app| app.forget_recent(&q));
                }
                let e = self.ui(g, rect(l.x + self.px(8.0), l.y, l.w - self.px(16.0), l.h), file_name(&p).trim_end_matches(".code-workspace"), link);
                let dir = p.parent().map(bg::show).unwrap_or_default();
                self.small(g, rect(e + self.px(12.0), l.y, (l.right() - e - self.px(20.0)).max(0), l.h), &dir, dim);
            }
        }
        g.set_clip(old);
    }
}
