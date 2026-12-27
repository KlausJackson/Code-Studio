//! An open text: contents, undo, colours of its tokens, problems and git marks.
//! Inside, lines always end in `\n`; the file's own line ends and encoding come back when it is saved.

use crate::{
    ext::Index,
    grammar::{COMMENT, Grammar, Registry, STRING, State, Token, same},
};
use ropey::Rope;
use std::{
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Instant, SystemTime},
};
use unicode_width::UnicodeWidthChar;

/// Longer lines (minified code) stay uncoloured, as in VS Code.
const MAX_COLOURED: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Sel {
    pub anchor: usize,
    pub head: usize,
    /// The cell the caret wants to be in when it moves up and down.
    pub goal: Option<u32>,
}

impl Sel {
    pub fn at(p: usize) -> Sel {
        Sel { anchor: p, head: p, goal: None }
    }
    pub fn new(anchor: usize, head: usize) -> Sel {
        Sel { anchor, head, goal: None }
    }
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// Moves a position along with an edit that put `new` chars in place of `old` chars at `at`.
pub fn shift(p: usize, at: usize, old: usize, new: usize) -> usize {
    if p < at || (p == at && old > 0) {
        p
    } else if p >= at + old {
        p - old + new
    } else {
        at + new.min(p - at)
    }
}

pub struct Edit {
    pub at: usize,
    pub removed: String,
    pub inserted: String,
}

struct Group {
    edits: Vec<Edit>,
    before: Vec<Sel>,
    after: Vec<Sel>,
    typing: bool,
    time: Instant,
    /// Different for every state the text was ever in.
    id_before: u64,
    id_after: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

#[derive(Clone, Debug)]
pub struct Problem {
    pub start: usize,
    pub end: usize,
    pub severity: Severity,
    pub message: String,
    pub source: String,
    /// As the language server sent it, to ask for fixes.
    pub raw: serde_json::Value,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    Added,
    Changed,
    Deleted,
}

struct Line {
    tokens: Rc<[Token]>,
    end: Option<State>,
    /// Open brackets at the end of the line.
    depth: u16,
    dirty: bool,
    cells: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Bytes that are not UTF-8, one char each. Saved back unchanged.
    Latin1,
}

pub struct Doc {
    pub id: u32,
    pub path: Option<PathBuf>,
    pub name: String,
    pub text: Rope,
    pub lang: String,
    pub crlf: bool,
    pub encoding: Encoding,
    pub tab: u32,
    pub spaces: bool,
    /// Goes up with every change.
    pub version: i32,
    pub readonly: bool,
    pub problems: Vec<Problem>,
    pub marks: Vec<(usize, usize, Mark)>,
    /// The committed text, to compare with.
    pub committed: Option<Rc<str>>,
    pub disk_time: Option<SystemTime>,
    pub changed_at: Option<Instant>,
    /// The version the language server knows.
    pub sent: i32,
    pub grammar: Option<Rc<Grammar>>,
    lines: Vec<Line>,
    /// Lines before this one have correct colours.
    clean: usize,
    undo: Vec<Group>,
    redo: Vec<Group>,
    open: Option<Group>,
    state_id: u64,
    next_id: u64,
    saved_id: u64,
}

pub fn cell_width(c: char, at: u32, tab: u32) -> u32 {
    match c {
        '\t' => tab - at % tab,
        '\n' | '\r' => 0,
        c if (c as u32) < 0x300 => 1,
        c => c.width().unwrap_or(1) as u32,
    }
}

pub fn decode(bytes: &[u8]) -> (String, Encoding) {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] if std::str::from_utf8(rest).is_ok() => (String::from_utf8_lossy(rest).into(), Encoding::Utf8Bom),
        [0xff, 0xfe, rest @ ..] => (wide(rest, u16::from_le_bytes), Encoding::Utf16Le),
        [0xfe, 0xff, rest @ ..] => (wide(rest, u16::from_be_bytes), Encoding::Utf16Be),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => (s.into(), Encoding::Utf8),
            Err(_) => (bytes.iter().map(|b| *b as char).collect(), Encoding::Latin1),
        },
    }
}

pub fn encode(text: &str, e: Encoding) -> Vec<u8> {
    match e {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => [b"\xef\xbb\xbf", text.as_bytes()].concat(),
        Encoding::Utf16Le => [0xff, 0xfe].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect(),
        Encoding::Utf16Be => [0xfe, 0xff].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect(),
        // Someone typed a char that has no byte: then the file becomes UTF-8 rather than losing it.
        Encoding::Latin1 if text.chars().any(|c| c as u32 > 255) => text.as_bytes().to_vec(),
        Encoding::Latin1 => text.chars().map(|c| c as u8).collect(),
    }
}

/// A file that would only show garbage.
pub fn is_binary(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(8000)];
    !head.starts_with(&[0xff, 0xfe]) && !head.starts_with(&[0xfe, 0xff]) && head.contains(&0)
}

impl Doc {
    pub fn new(id: u32, name: &str, raw: &str) -> Doc {
        let crlf = raw.contains("\r\n");
        let text = Rope::from_str(&if raw.contains('\r') { raw.replace("\r\n", "\n").replace('\r', "\n") } else { raw.to_string() });
        let mut d = Doc {
            id,
            path: None,
            name: name.into(),
            text,
            lang: "plaintext".into(),
            crlf,
            encoding: Encoding::Utf8,
            tab: 4,
            spaces: true,
            version: 1,
            readonly: false,
            problems: vec![],
            marks: vec![],
            committed: None,
            disk_time: None,
            changed_at: None,
            sent: 0,
            grammar: None,
            lines: vec![],
            clean: 0,
            undo: vec![],
            redo: vec![],
            open: None,
            state_id: 0,
            next_id: 1,
            saved_id: 0,
        };
        d.reset_lines();
        d
    }

    pub fn load(id: u32, path: &Path) -> std::io::Result<Doc> {
        let bytes = std::fs::read(path)?;
        let (text, encoding) = decode(&bytes);
        let mut d = Doc::new(id, &path.file_name().unwrap_or_default().to_string_lossy(), &text);
        if !text.contains('\n') {
            d.crlf = cfg!(windows);
        }
        d.path = Some(path.into());
        d.encoding = encoding;
        d.disk_time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        Ok(d)
    }

    fn reset_lines(&mut self) {
        let none: Rc<[Token]> = Rc::new([]);
        self.lines = (0..self.text.len_lines()).map(|i| Line { tokens: none.clone(), end: None, depth: 0, dirty: true, cells: self.count_cells(i) }).collect();
        self.clean = 0;
    }

    fn count_cells(&self, line: usize) -> u32 {
        self.text.line(line).chars().fold(0, |at, c| at + cell_width(c, at, self.tab))
    }

    pub fn set_tab(&mut self, tab: u32, spaces: bool) {
        self.spaces = spaces;
        if tab != self.tab && tab > 0 {
            self.tab = tab;
            for i in 0..self.lines.len() {
                self.lines[i].cells = self.count_cells(i);
            }
            self.version += 1; // layouts depend on it
        }
    }

    /// Guesses tabs or spaces and their number from the text.
    pub fn guess_indent(&mut self, tab: u32, spaces: bool) {
        let (mut tabs, mut by) = (0, [0u32; 9]);
        let mut last = 0i32;
        for l in self.text.lines().take(2000) {
            if l.chars().next() == Some('\t') {
                tabs += 1;
            }
            let n = l.chars().take_while(|c| *c == ' ').count() as i32;
            if l.chars().nth(n as usize).is_none_or(|c| c == '\n' || c == '*') {
                continue;
            }
            let d = (n - last).abs();
            if (2..=8).contains(&d) {
                by[d as usize] += 1;
            }
            last = n;
        }
        let best = (2..=8).max_by_key(|i| (by[*i], *i == 4)).unwrap_or(4);
        if tabs > by.iter().sum::<u32>() {
            self.set_tab(tab, false);
        } else if by[best] > 0 {
            self.set_tab(best as u32, true);
        } else {
            self.set_tab(tab, spaces);
        }
    }

    pub fn dirty(&self) -> bool {
        self.state_id != self.saved_id
    }

    pub fn mark_saved(&mut self) {
        self.close_group();
        self.saved_id = self.state_id;
        self.changed_at = None;
    }

    /// For texts that only exist here yet, such as restored ones.
    pub fn mark_unsaved(&mut self) {
        self.saved_id = u64::MAX;
    }

    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        let mut text = self.text.to_string();
        if self.crlf {
            text = text.replace('\n', "\r\n");
        }
        if self.encoding == Encoding::Latin1 && text.chars().any(|c| c as u32 > 255) {
            self.encoding = Encoding::Utf8;
        }
        std::fs::write(path, encode(&text, self.encoding))?;
        self.disk_time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        self.mark_saved();
        Ok(())
    }

    // --- places ---

    pub fn len(&self) -> usize {
        self.text.len_chars()
    }

    pub fn line_count(&self) -> usize {
        self.text.len_lines()
    }

    pub fn line_of(&self, p: usize) -> usize {
        self.text.char_to_line(p.min(self.len()))
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.text.line_to_char(line.min(self.line_count()))
    }

    /// The end of a line, before its line break.
    pub fn line_end(&self, line: usize) -> usize {
        if line + 1 >= self.line_count() { self.len() } else { self.text.line_to_char(line + 1) - 1 }
    }

    pub fn line_text(&self, line: usize) -> String {
        let mut s = self.text.line(line).to_string();
        if s.ends_with('\n') {
            s.pop();
        }
        s
    }

    pub fn char(&self, p: usize) -> Option<char> {
        self.text.get_char(p)
    }

    pub fn slice(&self, r: Range<usize>) -> String {
        let end = r.end.min(self.len());
        self.text.slice(r.start.min(end)..end).to_string()
    }

    pub fn cells(&self, line: usize) -> u32 {
        self.lines[line].cells
    }

    /// Line and column in UTF-16 units, as language servers count.
    pub fn to_lsp(&self, p: usize) -> (usize, usize) {
        let line = self.line_of(p);
        let u = |c| self.text.char_to_utf16_cu(c);
        (line, u(p.min(self.len())) - u(self.line_start(line)))
    }

    pub fn from_lsp(&self, line: u64, col: u64) -> usize {
        let line = line as usize;
        if line >= self.line_count() {
            return self.len();
        }
        let start = self.text.char_to_utf16_cu(self.line_start(line));
        let at = (start + col as usize).min(self.text.len_utf16_cu());
        self.text.utf16_cu_to_char(at).min(self.line_end(line))
    }

    pub fn indent_of(&self, line: usize) -> String {
        self.text.line(line).chars().take_while(|c| *c == ' ' || *c == '\t').collect()
    }

    pub fn one_indent(&self) -> String {
        if self.spaces { " ".repeat(self.tab as usize) } else { "\t".into() }
    }

    pub fn word_at(&self, p: usize) -> Range<usize> {
        let is = |c: Option<char>| c.is_some_and(is_word);
        let (mut a, mut b) = (p, p);
        while a > 0 && is(self.char(a - 1)) {
            a -= 1;
        }
        while is(self.char(b)) {
            b += 1;
        }
        a..b
    }

    // --- changes ---

    /// Starts or continues an undo step.
    pub fn begin(&mut self, sels: &[Sel], typing: bool) {
        if let Some(g) = &self.open
            && (!typing || !g.typing || g.time.elapsed().as_millis() > 900 || g.after != sels)
        {
            self.close_group();
        }
        if self.open.is_none() {
            self.open = Some(Group { edits: vec![], before: sels.to_vec(), after: vec![], typing, time: Instant::now(), id_before: self.state_id, id_after: 0 });
        }
    }

    pub fn end(&mut self, sels: &[Sel]) {
        if let Some(g) = &mut self.open {
            g.after = sels.to_vec();
            g.time = Instant::now();
            if !g.typing {
                self.close_group();
            }
        }
    }

    pub fn close_group(&mut self) {
        if let Some(mut g) = self.open.take()
            && !g.edits.is_empty()
        {
            g.id_after = self.state_id;
            self.undo.push(g);
            if self.undo.len() > 2000 {
                self.undo.remove(0);
            }
        }
    }

    /// Replaces chars and remembers it. Must be between `begin` and `end`.
    pub fn replace(&mut self, r: Range<usize>, with: &str) {
        if self.readonly {
            return;
        }
        let with = if with.contains('\r') { with.replace("\r\n", "\n").replace('\r', "\n") } else { with.to_string() };
        let removed = self.slice(r.clone());
        if removed == with {
            return;
        }
        self.raw(r.start, removed.chars().count(), &with);
        self.redo.clear();
        self.state_id = self.next_id;
        self.next_id += 1;
        if let Some(g) = &mut self.open {
            g.edits.push(Edit { at: r.start, removed, inserted: with });
        }
    }

    fn raw(&mut self, at: usize, old: usize, new: &str) {
        let first = self.line_of(at);
        let last = self.line_of(at + old);
        self.text.remove(at..at + old);
        self.text.insert(at, new);
        let n = new.chars().count();
        let new_last = self.line_of(at + n);
        for p in &mut self.problems {
            p.start = shift(p.start, at, old, n);
            p.end = shift(p.end, at, old, n);
        }
        let (gone, come) = (last - first, new_last - first);
        let none: Rc<[Token]> = Rc::new([]);
        if gone != come {
            let fresh = (0..come).map(|_| Line { tokens: none.clone(), end: None, depth: 0, dirty: true, cells: 0 });
            self.lines.splice(first..first + gone, fresh);
            for m in &mut self.marks {
                if m.0 > last {
                    m.0 = m.0 + come - gone;
                }
            }
        }
        for i in first..=new_last {
            self.lines[i].dirty = true;
            self.lines[i].cells = self.count_cells(i);
        }
        self.clean = self.clean.min(first);
        self.version += 1;
        self.changed_at = Some(Instant::now());
    }

    /// Returns the selections to go back to, and what moved.
    pub fn undo(&mut self) -> Option<(Vec<Sel>, Vec<(usize, usize, usize)>)> {
        self.close_group();
        let g = self.undo.pop()?;
        let mut moved = vec![];
        for e in g.edits.iter().rev() {
            let n = e.inserted.chars().count();
            self.raw(e.at, n, &e.removed);
            moved.push((e.at, n, e.removed.chars().count()));
        }
        self.state_id = g.id_before;
        let sels = g.before.clone();
        self.redo.push(g);
        Some((sels, moved))
    }

    pub fn redo(&mut self) -> Option<(Vec<Sel>, Vec<(usize, usize, usize)>)> {
        let g = self.redo.pop()?;
        let mut moved = vec![];
        for e in &g.edits {
            let n = e.removed.chars().count();
            self.raw(e.at, n, &e.inserted);
            moved.push((e.at, n, e.inserted.chars().count()));
        }
        self.state_id = g.id_after;
        let sels = g.after.clone();
        self.undo.push(g);
        Some((sels, moved))
    }

    // --- colours ---

    pub fn set_language(&mut self, lang: &str, reg: &mut Registry, index: &Index) {
        self.lang = lang.into();
        self.grammar = index.scope_of(lang).map(String::from).and_then(|s| reg.grammar(index, &s));
        let none: Rc<[Token]> = Rc::new([]);
        for l in &mut self.lines {
            (l.dirty, l.end, l.tokens) = (true, None, none.clone());
        }
        self.clean = 0;
    }

    /// Colours lines up to `upto` but stops after `ms`. True when it got there.
    pub fn colour(&mut self, reg: &mut Registry, index: &Index, upto: usize, ms: u128) -> bool {
        let Some(g) = self.grammar.clone() else {
            self.clean = self.lines.len();
            return true;
        };
        let started = Instant::now();
        let upto = upto.min(self.lines.len().saturating_sub(1));
        let mut out = vec![];
        let mut count = 0;
        while self.clean <= upto {
            let i = self.clean;
            if self.lines[i].dirty {
                let before = if i == 0 { None } else { self.lines[i - 1].end.clone() };
                let depth = if i == 0 { 0 } else { self.lines[i - 1].depth };
                let mut text = self.text.line(i).to_string();
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                out.clear();
                let end = if text.len() > MAX_COLOURED {
                    before.clone()
                } else {
                    Some(reg.line(index, &g, &text, before.as_ref(), &mut out))
                };
                let depth = brackets(&text, &out, reg, depth, |_, _, _| {});
                let l = &mut self.lines[i];
                let equal = match (&l.end, &end) {
                    (Some(a), Some(b)) => same(a, b) && l.depth == depth,
                    _ => false,
                };
                l.dirty = false;
                l.tokens = out.as_slice().into();
                l.depth = depth;
                if !equal {
                    l.end = end;
                    if let Some(next) = self.lines.get_mut(i + 1) {
                        next.dirty = true;
                    }
                }
                count += 1;
                if count % 8 == 0 && started.elapsed().as_millis() >= ms {
                    self.clean += 1;
                    return self.clean > upto;
                }
            }
            self.clean += 1;
        }
        true
    }

    pub fn coloured(&self) -> bool {
        self.clean >= self.lines.len()
    }

    pub fn tokens(&self, line: usize) -> Rc<[Token]> {
        self.lines[line].tokens.clone()
    }

    pub fn depth_before(&self, line: usize) -> u16 {
        if line == 0 { 0 } else { self.lines[line - 1].depth }
    }

    /// Whether a place is in a comment or a string.
    pub fn kind_at(&self, reg: &Registry, p: usize) -> u8 {
        let line = self.line_of(p);
        let byte = (self.text.char_to_byte(p.min(self.len())) - self.text.line_to_byte(line)) as u32;
        let t = &self.lines[line].tokens;
        let i = t.partition_point(|t| t.start < byte);
        if i == 0 { 0 } else { reg.scopes.kind(t[i - 1].scope) }
    }

    /// The bracket that belongs to the one at `p`.
    pub fn matching(&self, reg: &Registry, p: usize) -> Option<usize> {
        let c = self.char(p)?;
        let i = "([{)]}".find(c)?;
        let (forward, other) = (i < 3, "([{)]}".chars().nth((i + 3) % 6)?);
        let kind = self.kind_at(reg, p + 1);
        let mut open = 0;
        let mut at = p;
        let mut chars = self.text.chars_at(if forward { p } else { p + 1 });
        for _ in 0..100_000 {
            let x = if forward { chars.next()? } else { chars.prev()? };
            if (x == c || x == other) && self.kind_at(reg, at + 1) == kind {
                open += if x == c { 1 } else { -1 };
                if open == 0 {
                    return Some(at);
                }
            }
            at = if forward { at + 1 } else { at.checked_sub(1)? };
        }
        None
    }

    /// Lines hidden when `line` is folded: everything below that is indented more.
    pub fn fold_range(&self, line: usize) -> Option<Range<usize>> {
        let level = |l: usize| {
            let mut at = 0;
            for c in self.text.line(l).chars() {
                match c {
                    ' ' | '\t' => at += cell_width(c, at, self.tab),
                    '\n' => return None,
                    _ => return Some(at),
                }
            }
            None
        };
        let own = level(line)?;
        let mut end = line + 1;
        for l in line + 1..self.line_count() {
            match level(l) {
                Some(n) if n <= own => break,
                Some(_) => end = l + 1,
                None => {}
            }
        }
        (end > line + 1).then_some(line + 1..end)
    }

    /// Whether folding `line` would hide something. Quick, for painting.
    pub fn can_fold(&self, line: usize) -> bool {
        let level = |l: usize| self.text.line(l).chars().take_while(|c| *c == ' ' || *c == '\t').fold(0, |at, c| at + cell_width(c, at, self.tab));
        let blank = |l: usize| self.text.line(l).chars().all(char::is_whitespace);
        if blank(line) {
            return false;
        }
        (line + 1..self.line_count()).take(20).find(|l| !blank(*l)).is_some_and(|l| level(l) > level(line))
    }

    /// Compares with the committed text and notes added, changed and deleted lines.
    pub fn update_marks(&mut self) {
        self.marks.clear();
        let Some(old) = &self.committed else { return };
        let new = self.text.to_string();
        if new.len() > 3_000_000 {
            return;
        }
        let diff = similar::TextDiff::configure().algorithm(similar::Algorithm::Patience).timeout(std::time::Duration::from_millis(80)).diff_lines(&**old, &new);
        for op in diff.ops() {
            let (tag, _, n) = op.as_tag_tuple();
            match tag {
                similar::DiffTag::Equal => {}
                similar::DiffTag::Insert => self.marks.push((n.start, n.len(), Mark::Added)),
                similar::DiffTag::Replace => self.marks.push((n.start, n.len(), Mark::Changed)),
                similar::DiffTag::Delete => self.marks.push((n.start, 0, Mark::Deleted)),
            }
        }
    }
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || ('\u{300}'..='\u{36f}').contains(&c)
}

/// Follows brackets through a line. Calls `f` with byte, char and nesting depth of each. Returns the new depth.
pub fn brackets(text: &str, tokens: &[Token], reg: &Registry, mut depth: u16, mut f: impl FnMut(usize, char, u16)) -> u16 {
    let mut t = 0;
    for (i, c) in text.bytes().enumerate() {
        if !matches!(c, b'(' | b')' | b'[' | b']' | b'{' | b'}') {
            continue;
        }
        while tokens.get(t + 1).is_some_and(|n| n.start as usize <= i) {
            t += 1;
        }
        if tokens.get(t).is_some_and(|t| reg.scopes.kind(t.scope) & (COMMENT | STRING) != 0) {
            continue;
        }
        if matches!(c, b'(' | b'[' | b'{') {
            f(i, c as char, depth);
            depth = depth.saturating_add(1);
        } else {
            depth = depth.saturating_sub(1);
            f(i, c as char, depth);
        }
    }
    depth
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_redo() {
        let mut d = Doc::new(1, "a", "one\r\ntwo\r\n");
        assert!(d.crlf && d.line_count() == 3);
        d.begin(&[Sel::at(3)], true);
        d.replace(3..3, "x\ny");
        d.end(&[Sel::at(6)]);
        assert_eq!(d.text.to_string(), "onex\ny\ntwo\n");
        assert!(d.dirty() && d.lines.len() == 4);
        assert_eq!(d.undo().unwrap().0, [Sel::at(3)]);
        assert!(!d.dirty() && d.text == "one\ntwo\n" && d.lines.len() == 3);
        d.redo().unwrap();
        assert_eq!(d.text.to_string(), "onex\ny\ntwo\n");
    }

    #[test]
    fn positions_move_with_edits() {
        assert_eq!(shift(5, 2, 0, 3), 8);
        assert_eq!(shift(5, 5, 0, 3), 8);
        assert_eq!(shift(5, 4, 3, 1), 5);
        assert_eq!(shift(9, 4, 3, 1), 7);
    }

    #[test]
    fn encodings_survive() {
        for b in [&b"\xef\xbb\xbfh\xc3\xa9"[..], b"\xff\xfeh\0i\0", b"caf\xe9", "tiếng Việt".as_bytes()] {
            let (t, e) = decode(b);
            assert_eq!(encode(&t, e), b);
        }
    }

    #[test]
    fn server_positions() {
        let d = Doc::new(1, "a", "a😀b\nc");
        assert_eq!(d.to_lsp(2), (0, 3));
        assert_eq!(d.from_lsp(0, 3), 2);
        assert_eq!(d.from_lsp(0, 99), 3);
    }

    #[test]
    fn folding() {
        let d = Doc::new(1, "a", "a {\n  b\n\n  c\n}\n");
        assert_eq!(d.fold_range(0), Some(1..4));
        assert_eq!(d.fold_range(1), None);
    }

    #[test]
    fn indent_guess() {
        let mut d = Doc::new(1, "a", "a\n  b\n    c\n  d\n");
        d.guess_indent(4, true);
        assert_eq!((d.tab, d.spaces), (2, true));
        let mut d = Doc::new(1, "a", "a\n\tb\n\t\tc\n");
        d.guess_indent(4, true);
        assert_eq!((d.tab, d.spaces), (4, false));
    }
}
