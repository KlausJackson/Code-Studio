//! One editor's look at a document: carets, folding, line wrapping, and everything the keyboard does to text.

use crate::{
    doc::{Doc, Sel, cell_width, is_word, shift},
    grammar::{COMMENT, Registry, STRING},
    lang::Config,
};
use std::ops::Range;

/// Edits made: place, old length, new length. Other views of the text move along with these.
pub type Moves = Vec<(usize, usize, usize)>;

#[derive(Default, Clone)]
pub struct Layout {
    key: (i32, u32, u32),
    /// First visual row of each line, and one more for the end.
    starts: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    Home,
    End,
    PageUp,
    PageDown,
    Top,
    Bottom,
}

#[derive(Default)]
pub struct View {
    pub doc: u32,
    pub sels: Vec<Sel>,
    /// Pixels scrolled.
    pub top: f32,
    pub left: f32,
    folds: Vec<usize>,
    fold_gen: u32,
    layout: Layout,
    /// Cells per row, 0 when lines do not wrap.
    pub width: u32,
    pub page: u32,
    /// Tab stops of an inserted snippet that are still to come.
    pub stops: Vec<(u32, Vec<(usize, usize)>)>,
    /// Column selection starts here.
    pub column: Option<(u32, u32)>,
}

/// One visual row: chars of the line, and the cell its first char has there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    pub from: usize,
    pub to: usize,
    pub cell: u32,
    /// Empty cells before a wrapped part.
    pub indent: u32,
    pub last: bool,
}

fn wraps(text: impl Iterator<Item = char>, width: u32, tab: u32) -> (Vec<(usize, u32)>, u32) {
    let mut rows = vec![(0, 0)];
    if width == 0 {
        return (rows, 0);
    }
    let (mut at, mut start, mut indent, mut leading) = (0u32, 0u32, 0u32, true);
    let mut gap: Option<(usize, u32)> = None;
    let mut before = ' ';
    for (i, c) in text.enumerate() {
        if c == '\n' {
            break;
        }
        let w = cell_width(c, at, tab);
        if leading {
            if c == ' ' || c == '\t' { indent = (at + w).min(width / 2) } else { leading = false }
        }
        if !leading && (before == ' ' || before == '\t' || (!is_word(before) && is_word(c) && !".,'\"".contains(before))) && at > start {
            gap = Some((i, at));
        }
        let room = if rows.len() == 1 { width } else { width - indent };
        if at + w - start > room && c != ' ' {
            let (i, a) = gap.take().unwrap_or((i, at));
            rows.push((i, a));
            start = a;
        }
        at += w;
        before = c;
    }
    (rows, indent)
}

impl View {
    pub fn new(doc: u32) -> View {
        View { doc, sels: vec![Sel::at(0)], page: 20, ..Default::default() }
    }

    pub fn main(&self) -> Sel {
        *self.sels.last().unwrap_or(&Sel::at(0))
    }

    pub fn set(&mut self, s: Sel) {
        self.sels = vec![s];
    }

    // --- rows ---

    pub fn update(&mut self, doc: &Doc) {
        let key = (doc.version, self.width, self.fold_gen);
        if self.layout.key == key && !self.layout.starts.is_empty() {
            return;
        }
        let n = doc.line_count();
        let mut starts = Vec::with_capacity(n + 1);
        let mut row = 0;
        let mut hidden_to = 0;
        let mut folds = self.folds.iter().peekable();
        for l in 0..n {
            starts.push(row);
            while folds.next_if(|f| **f < l).is_some() {}
            if l >= hidden_to {
                row += if self.width > 0 && doc.cells(l) > self.width { wraps(doc.text.line(l).chars(), self.width, doc.tab).0.len() as u32 } else { 1 };
                if folds.peek() == Some(&&l)
                    && let Some(r) = doc.fold_range(l)
                {
                    hidden_to = r.end;
                }
            }
        }
        starts.push(row);
        self.layout = Layout { key, starts };
    }

    pub fn rows(&self) -> u32 {
        *self.layout.starts.last().unwrap_or(&1)
    }

    pub fn line_of_row(&self, row: u32) -> usize {
        self.layout.starts.partition_point(|x| *x <= row).saturating_sub(1).min(self.layout.starts.len().saturating_sub(2))
    }

    pub fn row(&self, doc: &Doc, row: u32) -> Row {
        let s = &self.layout.starts;
        // The table may be missing or old: the view was not drawn yet, or another one changed the text.
        let line = s.partition_point(|x| *x <= row).saturating_sub(1).min(doc.line_count() - 1);
        let part = row.saturating_sub(s.get(line).copied().unwrap_or(row)) as usize;
        let len = doc.line_end(line) - doc.line_start(line);
        if self.width == 0 || doc.cells(line) <= self.width {
            return Row { line, from: 0, to: len, cell: 0, indent: 0, last: true };
        }
        let (w, indent) = wraps(doc.text.line(line).chars(), self.width, doc.tab);
        let part = part.min(w.len() - 1);
        Row { line, from: w[part].0, to: w.get(part + 1).map_or(len, |n| n.0), cell: w[part].1, indent: if part > 0 { indent } else { 0 }, last: part + 1 == w.len() }
    }

    /// Visual row and cell of a place in the text.
    pub fn place(&self, doc: &Doc, p: usize) -> (u32, u32) {
        let line = doc.line_of(p);
        let col = p.min(doc.len()) - doc.line_start(line);
        let first = self.layout.starts.get(line).copied().unwrap_or(0);
        let (w, indent) = if self.width == 0 || doc.cells(line) <= self.width { (vec![(0, 0)], 0) } else { wraps(doc.text.line(line).chars(), self.width, doc.tab) };
        let part = w.partition_point(|x| x.0 <= col) - 1;
        let mut at = w[part].1;
        for c in doc.text.line(line).chars().skip(w[part].0).take(col - w[part].0) {
            at += cell_width(c, at, doc.tab);
        }
        (first + part as u32, at - w[part].1 + if part > 0 { indent } else { 0 })
    }

    /// The place in the text nearest to a visual row and cell.
    pub fn at(&self, doc: &Doc, row: u32, cell: f32) -> usize {
        let r = self.row(doc, row.min(self.rows().saturating_sub(1)));
        let want = (cell - r.indent as f32).max(0.0) + r.cell as f32;
        let start = doc.line_start(r.line);
        let mut at = r.cell;
        for (i, c) in doc.text.line(r.line).chars().enumerate().skip(r.from).take(r.to - r.from) {
            let w = cell_width(c, at, doc.tab);
            if want < at as f32 + w as f32 / 2.0 && w > 0 {
                return start + i;
            }
            at += w;
        }
        // The end of a wrapped row belongs to the next one.
        start + if r.last { r.to } else { r.to.saturating_sub(1).max(r.from) }
    }

    // --- folding ---

    pub fn is_folded(&self, line: usize) -> bool {
        self.folds.binary_search(&line).is_ok()
    }

    pub fn toggle_fold(&mut self, doc: &Doc, line: usize) {
        match self.folds.binary_search(&line) {
            Ok(i) => {
                self.folds.remove(i);
            }
            Err(i) => {
                let Some(hidden) = doc.fold_range(line) else { return };
                self.folds.insert(i, line);
                let (a, b) = (doc.line_start(hidden.start), doc.line_end(hidden.end - 1));
                let end = doc.line_end(line);
                for s in &mut self.sels {
                    if (a..=b).contains(&s.head) || (a..=b).contains(&s.anchor) {
                        *s = Sel::at(end);
                    }
                }
            }
        }
        self.fold_gen += 1;
    }

    pub fn fold_all(&mut self, doc: &Doc, fold: bool) {
        self.folds.clear();
        if fold {
            let mut l = 0;
            while l < doc.line_count() {
                match doc.fold_range(l) {
                    Some(r) => {
                        self.folds.push(l);
                        l = r.end;
                    }
                    None => l += 1,
                }
            }
            let line = doc.line_of(self.main().head);
            self.set(Sel::at(doc.line_start(self.folds.iter().rev().find(|f| **f <= line).copied().unwrap_or(line))));
        }
        self.fold_gen += 1;
    }

    /// Opens every fold that hides one of the carets.
    pub fn unfold_carets(&mut self, doc: &Doc) {
        if self.folds.is_empty() {
            return;
        }
        let lines: Vec<usize> = self.sels.iter().map(|s| doc.line_of(s.head)).collect();
        let n = self.folds.len();
        self.folds.retain(|f| doc.fold_range(*f).is_some_and(|r| !lines.iter().any(|l| r.contains(l))));
        if self.folds.len() != n {
            self.fold_gen += 1;
        }
    }

    /// Follows edits another view or the program made.
    pub fn follow(&mut self, moves: &Moves, doc: &Doc) {
        for (at, old, new) in moves {
            for s in &mut self.sels {
                s.anchor = shift(s.anchor, *at, *old, *new);
                s.head = shift(s.head, *at, *old, *new);
            }
        }
        self.clamp(doc);
    }

    pub fn clamp(&mut self, doc: &Doc) {
        for s in &mut self.sels {
            s.anchor = s.anchor.min(doc.len());
            s.head = s.head.min(doc.len());
        }
        self.folds.retain(|f| *f < doc.line_count());
    }

    // --- moving ---

    fn step(&self, doc: &Doc, s: Sel, m: Move) -> (usize, Option<u32>) {
        let p = s.head;
        let vertical = |by: i64| {
            let (row, cell) = self.place(doc, p);
            let goal = s.goal.unwrap_or(cell);
            let to = row as i64 + by;
            if to < 0 {
                return (0, Some(goal));
            }
            if to >= self.rows() as i64 {
                return (doc.len(), Some(goal));
            }
            (self.at(doc, to as u32, goal as f32), Some(goal))
        };
        let to = match m {
            Move::Up => return vertical(-1),
            Move::Down => return vertical(1),
            Move::PageUp => return vertical(-(self.page as i64)),
            Move::PageDown => return vertical(self.page as i64),
            Move::Left => {
                let mut to = p.saturating_sub(1);
                while to > 0 && doc.char(to).is_some_and(joins) {
                    to -= 1;
                }
                to
            }
            Move::Right => {
                let mut to = (p + 1).min(doc.len());
                while doc.char(to).is_some_and(joins) {
                    to += 1;
                }
                to
            }
            Move::WordLeft => {
                let mut i = p;
                let at = |i: usize| doc.char(i).unwrap_or(' ');
                while i > 0 && at(i - 1).is_whitespace() {
                    i -= 1;
                }
                if i > 0 {
                    let w = is_word(at(i - 1));
                    while i > 0 && !at(i - 1).is_whitespace() && is_word(at(i - 1)) == w {
                        i -= 1;
                    }
                }
                i
            }
            Move::WordRight => {
                let mut i = p;
                let at = |i: usize| doc.char(i).unwrap_or(' ');
                while i < doc.len() && at(i).is_whitespace() {
                    i += 1;
                }
                if i < doc.len() {
                    let w = is_word(at(i));
                    while i < doc.len() && !at(i).is_whitespace() && is_word(at(i)) == w {
                        i += 1;
                    }
                }
                i
            }
            Move::Home => {
                let (row, _) = self.place(doc, p);
                let r = self.row(doc, row);
                let start = doc.line_start(r.line);
                let text = start + doc.indent_of(r.line).chars().count();
                if r.from > 0 {
                    start + r.from
                } else if p == text {
                    start
                } else {
                    text
                }
            }
            Move::End => {
                let (row, _) = self.place(doc, p);
                self.at(doc, row, 1e9)
            }
            Move::Top => 0,
            Move::Bottom => doc.len(),
        };
        (to, None)
    }

    pub fn go(&mut self, doc: &Doc, m: Move, select: bool) {
        self.column = None;
        for i in 0..self.sels.len() {
            let s = self.sels[i];
            // Left and right first drop a selection.
            if !select && !s.is_empty() && matches!(m, Move::Left | Move::Right) {
                self.sels[i] = Sel::at(if m == Move::Left { s.start() } else { s.end() });
                continue;
            }
            let (to, goal) = self.step(doc, s, m);
            self.sels[i] = Sel { anchor: if select { s.anchor } else { to }, head: to, goal };
        }
        self.merge();
    }

    /// Brings carets back to where they can be, and joins those that met. Every edit starts with this.
    pub fn settle(&mut self, doc: &Doc) {
        self.clamp(doc);
        self.merge();
        self.update(doc);
    }

    /// Joins selections that touch. The newest stays last.
    pub fn merge(&mut self) {
        if self.sels.len() < 2 {
            return;
        }
        let main = self.main();
        let mut all = std::mem::take(&mut self.sels);
        all.sort_by_key(|s| (s.start(), s.end()));
        let mut out: Vec<Sel> = vec![];
        for s in all {
            match out.last_mut() {
                Some(l) if s.start() < l.end() || s.start() == l.start() || (s.is_empty() && s.head == l.end()) => {
                    let (a, b) = (l.start(), l.end().max(s.end()));
                    let back = if s == main { s.head < s.anchor } else { l.head < l.anchor };
                    *l = if back { Sel::new(b, a) } else { Sel::new(a, b) };
                }
                _ => out.push(s),
            }
        }
        if let Some(i) = out.iter().position(|s| s.start() <= main.head && main.head <= s.end()) {
            let m = out.remove(i);
            out.push(m);
        }
        self.sels = out;
    }

    /// Selects the rectangle between two places on screen.
    pub fn select_column(&mut self, doc: &Doc, from: (u32, u32), to: (u32, u32)) {
        self.column = Some(from);
        let rows: Vec<u32> = if from.0 <= to.0 { (from.0..=to.0).collect() } else { (to.0..=from.0).rev().collect() };
        self.sels = rows.into_iter().map(|r| Sel::new(self.at(doc, r, from.1 as f32), self.at(doc, r, to.1 as f32))).collect();
    }

    pub fn add_caret(&mut self, doc: &Doc, down: bool) {
        let edge = if down { self.sels.iter().max_by_key(|s| s.head) } else { self.sels.iter().min_by_key(|s| s.head) }.copied().unwrap_or_default();
        let (to, goal) = self.step(doc, edge, if down { Move::Down } else { Move::Up });
        if self.place(doc, to).0 != self.place(doc, edge.head).0 {
            self.sels.push(Sel { anchor: to, head: to, goal });
        }
    }

    /// Ctrl+D: selects the word, then its next occurrences.
    pub fn select_next(&mut self, doc: &Doc) {
        let s = self.main();
        if s.is_empty() {
            let w = doc.word_at(s.head);
            if !w.is_empty() {
                self.sels.pop();
                self.sels.push(Sel::new(w.start, w.end));
            }
            return;
        }
        let want = doc.slice(s.range());
        let hay = doc.text.to_string();
        let from = doc.text.char_to_byte(s.end());
        let hit = hay[from..].find(&want).map(|i| i + from).or_else(|| hay.find(&want));
        if let Some(b) = hit {
            let a = doc.text.byte_to_char(b);
            let new = Sel::new(a, a + want.chars().count());
            if !self.sels.iter().any(|s| s.start() == new.start()) {
                self.sels.push(new);
            }
        }
    }

    pub fn select_all_like(&mut self, doc: &Doc) {
        let s = self.main();
        let r = if s.is_empty() { doc.word_at(s.head) } else { s.range() };
        if r.is_empty() {
            return;
        }
        let want = doc.slice(r.clone());
        let n = want.chars().count();
        self.sels = doc.text.to_string().match_indices(&want).map(|(b, _)| doc.text.byte_to_char(b)).map(|a| Sel::new(a, a + n)).collect();
        if let Some(i) = self.sels.iter().position(|s| s.start() == r.start) {
            let m = self.sels.remove(i);
            self.sels.push(m);
        }
    }

    pub fn select_line(&mut self, doc: &Doc) {
        for s in &mut self.sels {
            let (a, b) = (doc.line_of(s.start()), doc.line_of(s.end()));
            *s = Sel::new(doc.line_start(a), if b + 1 < doc.line_count() { doc.line_start(b + 1) } else { doc.len() });
        }
        self.merge();
    }

    // --- editing ---

    /// Replaces ranges that do not overlap and puts a caret after each new text.
    pub fn change(&mut self, doc: &mut Doc, mut edits: Vec<(Range<usize>, String)>, typing: bool) -> Moves {
        if doc.readonly {
            return vec![];
        }
        edits.sort_by_key(|e| e.0.start);
        // Two carets in one place, or in one word, ask for the same thing twice.
        let mut last: Option<(Range<usize>, String)> = None;
        edits.retain(|e| {
            let keep = last.as_ref().is_none_or(|l| e.0.start >= l.0.end && e != l);
            if keep {
                last = Some(e.clone());
            }
            keep
        });
        let before = self.sels.clone();
        let main = self.main().head;
        doc.begin(&before, typing);
        let mut moves = vec![];
        for (r, text) in edits.iter().rev() {
            doc.replace(r.clone(), text);
            moves.push((r.start, r.len(), text.chars().filter(|c| *c != '\r').count()));
        }
        let mut by = 0i64;
        let mut main_at = edits.len().saturating_sub(1);
        self.sels = edits
            .iter()
            .enumerate()
            .map(|(i, (r, text))| {
                if r.start <= main && main <= r.end {
                    main_at = i;
                }
                let n = text.chars().filter(|c| *c != '\r').count();
                let at = (r.start as i64 + by) as usize + n;
                by += n as i64 - r.len() as i64;
                Sel::at(at)
            })
            .collect();
        if self.sels.is_empty() {
            self.sels = before;
        } else {
            let m = self.sels.remove(main_at);
            self.sels.push(m);
        }
        doc.end(&self.sels);
        for (_, ranges) in &mut self.stops {
            for r in ranges {
                for (at, old, new) in &moves {
                    let empty_here = r.0 == *at && *old == 0;
                    let start = if empty_here { r.0 } else { shift(r.0, *at, *old, *new) };
                    *r = (start, shift(r.1, *at, *old, *new));
                }
            }
        }
        self.fold_gen += !self.folds.is_empty() as u32;
        moves
    }

    /// The same, but keeps the selections where they are in the text.
    pub fn change_around(&mut self, doc: &mut Doc, edits: Vec<(Range<usize>, String)>) -> Moves {
        let keep = self.sels.clone();
        let moves = self.change(doc, edits, false);
        self.sels = keep;
        self.follow(&moves, doc);
        doc.end(&self.sels);
        moves
    }

    pub fn insert(&mut self, doc: &mut Doc, text: &str) -> Moves {
        let edits = self.sels.iter().map(|s| (s.range(), text.to_string())).collect();
        self.change(doc, edits, false)
    }

    /// One piece of text per caret when the numbers fit, as after copying from many carets.
    pub fn paste(&mut self, doc: &mut Doc, text: &str, whole_line: bool) -> Moves {
        let text = text.replace("\r\n", "\n");
        let lines: Vec<&str> = text.split('\n').collect();
        if whole_line && self.sels.len() == 1 && self.main().is_empty() {
            let at = doc.line_start(doc.line_of(self.main().head));
            return self.change_around(doc, vec![(at..at, text)]);
        }
        if self.sels.len() > 1 && lines.len() == self.sels.len() {
            let mut order: Vec<_> = self.sels.clone();
            order.sort_by_key(|s| s.start());
            let edits = order.iter().zip(lines).map(|(s, l)| (s.range(), l.to_string())).collect();
            return self.change(doc, edits, false);
        }
        self.insert(doc, &text)
    }

    /// A typed char, with automatic closing brackets.
    pub fn type_char(&mut self, doc: &mut Doc, c: char, cfg: &Config, reg: &Registry, auto: bool) -> Moves {
        let typed = c.to_string();
        if auto
            && self.sels.iter().any(|s| !s.is_empty())
            && let Some((a, b)) = cfg.surround.iter().find(|p| p.0 == typed)
        {
            let keep = self.sels.clone();
            let n = a.chars().count();
            let edits = self.sels.iter().map(|s| (s.range(), format!("{a}{}{b}", doc.slice(s.range())))).collect();
            let moves = self.change(doc, edits, false);
            let mut order: Vec<usize> = (0..keep.len()).collect();
            order.sort_by_key(|i| keep[*i].start());
            self.sels = keep;
            for (nth, i) in order.into_iter().enumerate() {
                let by = nth * (n + b.chars().count()) + n;
                self.sels[i].anchor += by;
                self.sels[i].head += by;
            }
            doc.end(&self.sels);
            return moves;
        }
        if auto && self.sels.iter().all(Sel::is_empty) {
            // Typing the closing bracket that is already there steps over it.
            let closes = cfg.close.iter().any(|p| p.1 == typed);
            if closes && self.sels.iter().all(|s| doc.char(s.head) == Some(c)) && self.sels.iter().all(|s| !matches!(c, '"' | '\'' | '`') || doc.kind_at(reg, s.head) & STRING != 0 || s.head > 0 && doc.char(s.head - 1) == Some(c)) {
                for s in &mut self.sels {
                    *s = Sel::at(s.head + 1);
                }
                doc.close_group();
                return vec![];
            }
            let pair = cfg.close.iter().filter(|p| p.0.ends_with(c)).max_by_key(|p| {
                let n = p.0.chars().count() - 1;
                if self.sels.iter().all(|s| s.head >= n && doc.slice(s.head - n..s.head) == p.0[..p.0.len() - c.len_utf8()]) { n + 1 } else { 0 }
            });
            if let Some((open, close, skip)) = pair {
                let n = open.chars().count() - 1;
                let fits = self.sels.iter().all(|s| {
                    let next = doc.char(s.head).unwrap_or(' ');
                    let quote = matches!(c, '"' | '\'' | '`');
                    let before = s.head.checked_sub(1).and_then(|p| doc.char(p)).unwrap_or(' ');
                    let inside = doc.kind_at(reg, s.head) & (STRING | COMMENT) != 0;
                    s.head >= n
                        && doc.slice(s.head - n..s.head) == open[..open.len() - c.len_utf8()]
                        && (next.is_whitespace() || ")]};,>:".contains(next))
                        && !(quote && (is_word(before) || before == c))
                        && !((*skip || quote) && inside)
                });
                if fits {
                    let edits = self.sels.iter().map(|s| (s.range(), format!("{c}{close}"))).collect();
                    let moves = self.change(doc, edits, true);
                    let back = close.chars().count();
                    for s in &mut self.sels {
                        *s = Sel::at(s.head - back);
                    }
                    doc.end(&self.sels);
                    return moves;
                }
            }
        }
        let edits = self.sels.iter().map(|s| (s.range(), typed.clone())).collect();
        let mut moves = self.change(doc, edits, true);
        // A closing bracket typed on an empty line moves out one level.
        if auto && matches!(c, '}' | ')' | ']') && self.sels.len() == 1 {
            let p = self.main().head;
            let line = doc.line_of(p);
            if doc.slice(doc.line_start(line)..p - 1).chars().all(char::is_whitespace)
                && let Some(open) = doc.matching(reg, p - 1)
            {
                let want = doc.indent_of(doc.line_of(open));
                let start = doc.line_start(line);
                if want != doc.slice(start..p - 1) {
                    moves.extend(self.change_around(doc, vec![(start..p - 1, want)]));
                }
            }
        }
        moves
    }

    pub fn enter(&mut self, doc: &mut Doc, cfg: &Config) -> Moves {
        let mut back = vec![];
        let mut sorted = self.sels.clone();
        sorted.sort_by_key(|s| s.start());
        let edits = sorted
            .iter()
            .map(|s| {
                let line = doc.line_of(s.start());
                let before = doc.slice(doc.line_start(line)..s.start());
                let after = doc.slice(s.end()..doc.line_end(doc.line_of(s.end())));
                let own: String = before.chars().take_while(|c| c.is_whitespace()).collect();
                let one = doc.one_indent();
                let last = before.trim_end().chars().last();
                let next = after.trim_start().chars().next();
                let open = matches!(last, Some('{' | '[' | '('));
                let pair = matches!((last, next), (Some('{'), Some('}')) | (Some('['), Some(']')) | (Some('('), Some(')')));
                let less = |s: &str| s.strip_suffix(&one).or(s.strip_suffix('\t')).unwrap_or(s).to_string();
                let rule = cfg.on_enter(&before, &after);
                let text = if pair {
                    back.push(own.chars().count() + 1);
                    return (s.range(), format!("\n{own}{one}\n{own}"));
                } else if let Some(r) = rule {
                    match r.action.as_str() {
                        "indent" => format!("\n{own}{one}{}", r.append),
                        "outdent" => format!("\n{}{}", less(&own), r.append),
                        "indentOutdent" => {
                            back.push(own.chars().count() + 1);
                            return (s.range(), format!("\n{own}{one}\n{own}"));
                        }
                        _ => format!("\n{own}{}", r.append),
                    }
                } else if open || cfg.indent_more.as_ref().is_some_and(|r| r.find(&before).is_some()) {
                    format!("\n{own}{one}")
                } else {
                    format!("\n{own}")
                };
                back.push(0);
                (s.range(), text)
            })
            .collect();
        let moves = self.change(doc, edits, false);
        let main = self.main().head;
        self.sels.sort_by_key(|s| s.head);
        let at = self.sels.iter().position(|s| s.head == main).unwrap_or(0);
        for (s, b) in self.sels.iter_mut().zip(back) {
            *s = Sel::at(s.head - b);
        }
        let m = self.sels.remove(at);
        self.sels.push(m);
        doc.end(&self.sels);
        moves
    }

    pub fn delete(&mut self, doc: &mut Doc, m: Move, cfg: &Config) -> Moves {
        let edits: Vec<_> = self
            .sels
            .iter()
            .map(|s| {
                if !s.is_empty() {
                    return s.range();
                }
                let p = s.head;
                if m == Move::Left {
                    let line = doc.line_of(p);
                    let before = doc.slice(doc.line_start(line)..p);
                    // Backspace in the indentation removes one level of it.
                    if doc.spaces && !before.is_empty() && before.chars().all(|c| c == ' ') {
                        let n = before.len();
                        let by = if n % doc.tab as usize == 0 { doc.tab as usize } else { n % doc.tab as usize };
                        return p - by..p;
                    }
                    // Between a fresh pair of brackets it removes both.
                    let around = p.checked_sub(1).and_then(|q| doc.char(q)).zip(doc.char(p));
                    if around.is_some_and(|(a, b)| cfg.close.iter().any(|c| c.0 == a.to_string() && c.1 == b.to_string())) {
                        return p - 1..p + 1;
                    }
                    // One accent at a time is what people expect of Backspace.
                    return p.saturating_sub(1)..p;
                }
                let (to, _) = self.step(doc, *s, m);
                p.min(to)..p.max(to)
            })
            .map(|r| (r, String::new()))
            .collect();
        let mut clean: Vec<(Range<usize>, String)> = vec![];
        let mut sorted = edits;
        sorted.sort_by_key(|e| e.0.start);
        for (r, t) in sorted {
            match clean.last_mut() {
                Some(l) if r.start < l.0.end => l.0.end = l.0.end.max(r.end),
                _ => clean.push((r, t)),
            }
        }
        self.change(doc, clean, true)
    }

    fn lines(&self, doc: &Doc) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = vec![];
        let mut sels = self.sels.clone();
        sels.sort_by_key(|s| s.start());
        for s in sels {
            let a = doc.line_of(s.start());
            let mut b = doc.line_of(s.end());
            if b > a && doc.line_start(b) == s.end() {
                b -= 1;
            }
            match out.last_mut() {
                Some(l) if a < l.end => l.end = l.end.max(b + 1),
                _ => out.push(a..b + 1),
            }
        }
        out
    }

    pub fn indent(&mut self, doc: &mut Doc, more: bool) -> Moves {
        let one = doc.one_indent();
        let mut edits = vec![];
        for l in self.lines(doc).into_iter().flatten() {
            let start = doc.line_start(l);
            if more {
                if doc.line_end(l) > start {
                    edits.push((start..start, one.clone()));
                }
            } else {
                let i = doc.indent_of(l);
                let n = if i.starts_with('\t') { 1 } else { i.chars().take(doc.tab as usize).take_while(|c| *c == ' ').count() };
                if n > 0 {
                    edits.push((start..start + n, String::new()));
                }
            }
        }
        if edits.is_empty() { vec![] } else { self.change_around(doc, edits) }
    }

    /// The Tab key without a selection.
    pub fn tab(&mut self, doc: &mut Doc) -> Moves {
        if self.sels.iter().any(|s| doc.line_of(s.anchor) != doc.line_of(s.head)) {
            return self.indent(doc, true);
        }
        let edits = self
            .sels
            .iter()
            .map(|s| {
                let text = if doc.spaces {
                    let line = doc.line_start(doc.line_of(s.start()));
                    let at = doc.slice(line..s.start()).chars().fold(0, |at, c| at + cell_width(c, at, doc.tab));
                    " ".repeat((doc.tab - at % doc.tab) as usize)
                } else {
                    "\t".into()
                };
                (s.range(), text)
            })
            .collect();
        self.change(doc, edits, false)
    }

    pub fn toggle_comment(&mut self, doc: &mut Doc, cfg: &Config) -> Moves {
        let Some(mark) = &cfg.line_comment else { return self.toggle_block(doc, cfg) };
        let lines: Vec<usize> = self.lines(doc).into_iter().flatten().collect();
        let full: Vec<usize> = lines.iter().copied().filter(|l| !doc.line_text(*l).trim().is_empty()).collect();
        let use_lines = if full.is_empty() { lines } else { full };
        let all = use_lines.iter().all(|l| doc.line_text(*l).trim_start().starts_with(mark.as_str()));
        let col = use_lines.iter().map(|l| doc.indent_of(*l).chars().count()).min().unwrap_or(0);
        let n = mark.chars().count();
        let edits = use_lines
            .iter()
            .map(|l| {
                let start = doc.line_start(*l);
                if all {
                    let at = start + doc.indent_of(*l).chars().count();
                    let more = (doc.char(at + n) == Some(' ')) as usize;
                    (at..at + n + more, String::new())
                } else {
                    (start + col..start + col, format!("{mark} "))
                }
            })
            .collect();
        self.change_around(doc, edits)
    }

    pub fn toggle_block(&mut self, doc: &mut Doc, cfg: &Config) -> Moves {
        let Some((a, b)) = &cfg.block_comment else { return vec![] };
        let edits = self
            .sels
            .iter()
            .map(|s| {
                let mut r = s.range();
                if r.is_empty() {
                    let l = doc.line_of(s.head);
                    r = doc.line_start(l) + doc.indent_of(l).chars().count()..doc.line_end(l);
                }
                let t = doc.slice(r.clone());
                let text = match t.strip_prefix(a.as_str()).and_then(|t| t.strip_suffix(b.as_str())) {
                    Some(inner) => {
                        let inner = inner.strip_prefix(' ').unwrap_or(inner);
                        inner.strip_suffix(' ').unwrap_or(inner).to_string()
                    }
                    None => format!("{a} {t} {b}"),
                };
                (r, text)
            })
            .collect();
        self.change(doc, edits, false)
    }

    pub fn move_lines(&mut self, doc: &mut Doc, down: bool) -> Moves {
        let blocks = self.lines(doc);
        let (Some(first), Some(last)) = (blocks.first(), blocks.last()) else { return vec![] };
        if blocks.len() != 1 || (down && last.end >= doc.line_count()) || (!down && first.start == 0) {
            return vec![];
        }
        let b = first.clone();
        let text = |r: Range<usize>| doc.slice(doc.line_start(r.start)..doc.line_end(r.end - 1));
        let (area, new, by) = if down {
            let next = text(b.end..b.end + 1);
            (doc.line_start(b.start)..doc.line_end(b.end), format!("{next}\n{}", text(b.clone())), next.chars().count() as i64 + 1)
        } else {
            let prev = text(b.start - 1..b.start);
            (doc.line_start(b.start - 1)..doc.line_end(b.end - 1), format!("{}\n{prev}", text(b.clone())), -(prev.chars().count() as i64 + 1))
        };
        let keep = self.sels.clone();
        let moves = self.change(doc, vec![(area, new)], false);
        let go = |p: usize| ((p as i64 + by).max(0) as usize).min(doc.len());
        self.sels = keep.iter().map(|s| Sel::new(go(s.anchor), go(s.head))).collect();
        doc.end(&self.sels);
        moves
    }

    pub fn copy_lines(&mut self, doc: &mut Doc, down: bool) -> Moves {
        let edits: Vec<_> = self
            .lines(doc)
            .into_iter()
            .map(|b| {
                let end = doc.line_end(b.end - 1);
                (end..end, format!("\n{}", doc.slice(doc.line_start(b.start)..end)))
            })
            .collect();
        let by: usize = edits.iter().map(|e| e.1.chars().count()).sum();
        let one = edits.len() == 1;
        let keep = self.sels.clone();
        let moves = self.change(doc, edits, false);
        self.sels = keep;
        if down && one {
            for s in &mut self.sels {
                *s = Sel::new(s.anchor + by, s.head + by);
            }
        }
        self.clamp(doc);
        doc.end(&self.sels);
        moves
    }

    pub fn delete_lines(&mut self, doc: &mut Doc) -> Moves {
        let edits = self
            .lines(doc)
            .into_iter()
            .map(|b| {
                let (mut a, mut z) = (doc.line_start(b.start), doc.line_end(b.end - 1));
                if z < doc.len() { z += 1 } else { a = a.saturating_sub(1) }
                (a..z, String::new())
            })
            .collect();
        self.change(doc, edits, false)
    }

    /// Ctrl+Enter and Ctrl+Shift+Enter.
    pub fn open_line(&mut self, doc: &mut Doc, below: bool, cfg: &Config) -> Moves {
        for s in &mut self.sels {
            let l = doc.line_of(s.head);
            *s = Sel::at(if below { doc.line_end(l) } else { doc.line_start(l) });
        }
        if below {
            return self.enter(doc, cfg);
        }
        let edits = self.sels.iter().map(|s| (s.head..s.head, format!("{}\n", doc.indent_of(doc.line_of(s.head))))).collect();
        let m = self.change(doc, edits, false);
        for s in &mut self.sels {
            *s = Sel::at(s.head - 1);
        }
        doc.end(&self.sels);
        m
    }

    /// What Copy takes: the selections, or whole lines when nothing is selected.
    pub fn copied(&self, doc: &Doc) -> (String, bool) {
        if self.sels.iter().all(Sel::is_empty) {
            let t: String = self.lines(doc).into_iter().map(|b| format!("{}\n", doc.slice(doc.line_start(b.start)..doc.line_end(b.end - 1)))).collect();
            return (t, true);
        }
        let mut s = self.sels.clone();
        s.sort_by_key(|s| s.start());
        (s.iter().map(|s| doc.slice(s.range())).collect::<Vec<_>>().join("\n"), false)
    }

    pub fn undo(&mut self, doc: &mut Doc, redo: bool) -> Moves {
        let Some((sels, moves)) = (if redo { doc.redo() } else { doc.undo() }) else { return vec![] };
        self.sels = sels;
        self.stops.clear();
        self.fold_gen += 1;
        self.clamp(doc);
        moves
    }

    /// Puts a snippet in place of `r` and starts at its first stop.
    pub fn snippet(&mut self, doc: &mut Doc, r: Range<usize>, body: &str, vars: &dyn Fn(&str) -> Option<String>) -> Moves {
        let indent = doc.indent_of(doc.line_of(r.start));
        let body = body.replace("\r\n", "\n").replace('\t', &doc.one_indent()).replace('\n', &format!("\n{indent}"));
        let (text, stops) = crate::lang::expand(&body, vars);
        let moves = self.change(doc, vec![(r.clone(), text)], false);
        self.stops = stops.into_iter().map(|(n, v)| (n, v.into_iter().map(|(a, b)| (a + r.start, b + r.start)).collect())).collect();
        self.next_stop();
        doc.end(&self.sels);
        moves
    }

    pub fn next_stop(&mut self) -> bool {
        if self.stops.is_empty() {
            return false;
        }
        let (_, ranges) = self.stops.remove(0);
        self.sels = ranges.into_iter().map(|(a, b)| Sel::new(a, b)).collect();
        self.sels.reverse();
        true
    }
}

fn joins(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c) || c == '\u{200d}' || ('\u{fe00}'..='\u{fe0f}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use serde_json::Value;

    fn setup(text: &str) -> (Doc, View, Config, Registry) {
        let d = Doc::new(1, "a", text);
        let mut v = View::new(1);
        v.update(&d);
        let none = &*std::env::temp_dir().join("code-studio-test.json");
        let cfg = Config::load(&crate::ext::Index::load(none, none, false), "cpp");
        (d, v, cfg, Registry::new(Theme::load(None, &Value::Null)))
    }

    #[test]
    fn typing_brackets_and_enter() {
        let (mut d, mut v, cfg, reg) = setup("");
        for c in "f(){".chars() {
            v.type_char(&mut d, c, &cfg, &reg, true);
        }
        assert_eq!(d.text, "f(){}");
        v.enter(&mut d, &cfg);
        assert_eq!(d.text, "f(){\n    \n}");
        assert_eq!(v.main().head, 9);
        v.delete(&mut d, Move::Left, &cfg);
        assert_eq!(d.text, "f(){\n\n}");
        while !v.undo(&mut d, false).is_empty() {}
        assert_eq!(d.text, "");
        assert!(!d.dirty());
    }

    #[test]
    fn many_carets() {
        let (mut d, mut v, cfg, reg) = setup("ab ab ab");
        v.select_next(&d);
        v.select_next(&d);
        v.select_next(&d);
        assert_eq!(v.sels.len(), 3);
        v.type_char(&mut d, 'x', &cfg, &reg, true);
        v.type_char(&mut d, 'y', &cfg, &reg, true);
        assert_eq!(d.text, "xy xy xy");
        v.undo(&mut d, false);
        assert_eq!(d.text, "ab ab ab");
    }

    #[test]
    fn surround() {
        let (mut d, mut v, cfg, reg) = setup("a b");
        v.sels = vec![Sel::new(0, 1), Sel::new(2, 3)];
        v.type_char(&mut d, '(', &cfg, &reg, true);
        assert_eq!(d.text, "(a) (b)");
        assert_eq!(d.slice(v.sels[1].range()), "b");
    }

    #[test]
    fn comments_and_lines() {
        let (mut d, mut v, cfg, _) = setup("a\n  b\nc");
        v.set(Sel::new(0, 5));
        v.toggle_comment(&mut d, &cfg);
        assert_eq!(d.text, "// a\n//   b\nc");
        v.toggle_comment(&mut d, &cfg);
        assert_eq!(d.text, "a\n  b\nc");
        v.set(Sel::at(0));
        v.move_lines(&mut d, true);
        assert_eq!(d.text, "  b\na\nc");
        v.copy_lines(&mut d, true);
        assert_eq!(d.text, "  b\na\na\nc");
        v.delete_lines(&mut d);
        assert_eq!(d.text, "  b\na\nc");
        v.set(Sel::at(d.len()));
        v.delete_lines(&mut d);
        assert_eq!(d.text, "  b\na");
    }

    #[test]
    fn carets_in_one_place() {
        let cfg = Config::default();
        let mut d = Doc::new(1, "a", "word\n    b {}\nx");
        let mut v = View::new(1);
        v.sels = vec![Sel::at(1), Sel::at(1), Sel::new(0, 3)];
        let word = |v: &View, d: &Doc| v.sels.iter().map(|s| d.word_at(s.head)).map(|r| (r, "WORD".to_string())).collect::<Vec<_>>();
        let e = word(&v, &d);
        v.change_around(&mut d, e);
        assert_eq!(d.line_text(0), "WORD");
        // Enter between brackets, with the newest caret above.
        v.sels = vec![Sel::at(12), Sel::at(0)];
        v.settle(&d);
        assert_eq!(d.char(11), Some('{'));
        v.enter(&mut d, &cfg);
        assert_eq!(v.main().head, 1);
        assert_eq!(d.line_of(v.sels[0].head), 3);
        assert_eq!(d.text.to_string().lines().count(), 6);
    }

    #[test]
    fn wrapping_and_moving() {
        let (d, mut v, ..) = setup("  one two three four\nx");
        v.width = 10;
        v.update(&d);
        assert_eq!(v.rows(), 4);
        assert_eq!(v.row(&d, 1), Row { line: 0, from: 10, to: 16, cell: 10, indent: 2, last: false });
        for p in 0..=d.len() {
            let (r, c) = v.place(&d, p);
            assert_eq!(v.at(&d, r, c as f32), p, "{p}");
        }
        v.go(&d, Move::Down, false);
        assert_eq!(v.main().head, 10);
        v.go(&d, Move::End, false);
        assert_eq!(v.main().head, 15);
    }

    #[test]
    fn folds_hide_rows() {
        let (d, mut v, ..) = setup("a {\n  b\n  c\n}\nd");
        v.toggle_fold(&d, 0);
        v.update(&d);
        assert_eq!(v.rows(), 3);
        assert_eq!(v.row(&d, 1).line, 3);
        v.go(&d, Move::Down, false);
        assert_eq!(d.line_of(v.main().head), 3);
    }

    #[test]
    fn snippet_stops_follow_typing() {
        let (mut d, mut v, cfg, reg) = setup("");
        v.snippet(&mut d, 0..0, "for (${1:i}; $1) {$0}", &|_| None);
        v.type_char(&mut d, 'k', &cfg, &reg, true);
        v.type_char(&mut d, 'k', &cfg, &reg, true);
        assert_eq!(d.text, "for (kk; kk) {}");
        assert!(v.next_stop());
        assert_eq!(v.main().head, 14);
    }
}
