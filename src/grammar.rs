//! A TextMate tokenizer that follows vscode-textmate, so grammars and themes give the same colours as in VS Code.
//! Everything is compiled the moment it is first needed: opening a Markdown file does not load fifty languages.

use crate::{
    ext, json,
    theme::{Style, Theme},
};
use onig::{MatchParam, Regex, RegexOptions, Region, SearchOptions, Syntax};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub type ScopeId = u32;
type RuleId = u32;

/// All stacks of scopes seen so far, each with its style in the current theme.
pub struct Scopes {
    entries: Vec<ScopeEntry>,
    find: HashMap<(ScopeId, Rc<str>), ScopeId>,
}

struct ScopeEntry {
    parent: ScopeId,
    name: Rc<str>,
    style: Style,
    /// 1 comment, 2 string, 4 regular expression
    kind: u8,
}

pub const COMMENT: u8 = 1;
pub const STRING: u8 = 2;

impl Scopes {
    fn new(theme: &Theme) -> Self {
        Scopes { entries: vec![ScopeEntry { parent: 0, name: "".into(), style: theme.base, kind: 0 }], find: HashMap::new() }
    }

    fn compute(&self, parent: ScopeId, name: &str, theme: &Theme) -> Style {
        let mut above: Vec<&str> = vec![];
        let mut at = parent;
        while at != 0 {
            above.push(&self.entries[at as usize].name);
            at = self.entries[at as usize].parent;
        }
        theme.style(name, &above, self.entries[parent as usize].style)
    }

    fn push(&mut self, mut parent: ScopeId, names: &str, theme: &Theme) -> ScopeId {
        for name in names.split(' ').filter(|n| !n.is_empty()) {
            let key = (parent, Rc::<str>::from(name));
            parent = match self.find.get(&key) {
                Some(id) => *id,
                None => {
                    let style = self.compute(parent, name, theme);
                    let kind = match name {
                        n if n.starts_with("comment") => COMMENT,
                        n if n.starts_with("string") => STRING,
                        n if n.starts_with("meta.embedded") || n.starts_with("meta.template.expression") => 0,
                        _ => self.entries[parent as usize].kind,
                    };
                    self.entries.push(ScopeEntry { parent, name: key.1.clone(), style, kind });
                    let id = self.entries.len() as ScopeId - 1;
                    self.find.insert(key, id);
                    id
                }
            };
        }
        parent
    }

    pub fn style(&self, id: ScopeId) -> Style {
        self.entries[id as usize].style
    }

    pub fn kind(&self, id: ScopeId) -> u8 {
        self.entries[id as usize].kind
    }

    /// Outermost first, for the scope inspector and injections.
    pub fn names(&self, mut id: ScopeId) -> Vec<Rc<str>> {
        let mut out = vec![];
        while id != 0 {
            out.push(self.entries[id as usize].name.clone());
            id = self.entries[id as usize].parent;
        }
        out.reverse();
        out
    }
}

/// From this byte on, the text has this scope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub start: u32,
    pub scope: ScopeId,
}

struct Source {
    json: Value,
}

/// Where `#name` is looked up: the innermost repository first.
struct Context {
    source: Rc<Source>,
    repository: *const Value,
    outer: Option<Rc<Context>>,
}

struct Patterns {
    raw: *const Value,
    context: Rc<Context>,
    ids: RefCell<Option<Rc<Vec<RuleId>>>>,
}

type Captures = Vec<Option<(Option<Rc<str>>, Option<Rc<str>>, RuleId)>>; // name, content name, rule for the inside (0: none)

enum Kind {
    Match { re: Rc<str>, captures: Captures },
    Group,
    BeginEnd { begin: Rc<str>, begin_captures: Captures, end: Rc<str>, end_captures: Captures, refs: bool, last: bool },
    BeginWhile { begin: Rc<str>, begin_captures: Captures, cond: Rc<str>, while_captures: Captures, refs: bool },
}

struct Rule {
    name: Option<Rc<str>>,
    content: Option<Rc<str>>,
    kind: Kind,
    patterns: Patterns,
}

/// One level of the rules that are open at some place in the text.
pub struct Frame {
    parent: Option<Rc<Frame>>,
    rule: RuleId,
    enter: Cell<i32>,
    anchor: Cell<i32>,
    /// The end pattern with the begin pattern's groups filled in.
    end: Option<Rc<str>>,
    name_scopes: ScopeId,
    content_scopes: ScopeId,
    begin_ate_line: bool,
}

pub type State = Rc<Frame>;

pub fn same(a: &State, b: &State) -> bool {
    let (mut a, mut b) = (a, b);
    loop {
        if Rc::ptr_eq(a, b) {
            return true;
        }
        if a.rule != b.rule || a.content_scopes != b.content_scopes || a.end != b.end {
            return false;
        }
        match (&a.parent, &b.parent) {
            (None, None) => return true,
            (Some(x), Some(y)) => (a, b) = (x, y),
            _ => return false,
        }
    }
}

/// A regular expression that remembers its last search in the current line.
struct Expr {
    re: Option<Regex>,
    uses_g: bool,
    line: Cell<u64>,
    from: Cell<usize>,
    found: RefCell<Option<Rc<Region>>>,
}

impl Expr {
    fn new(src: &str) -> Self {
        let re = Regex::with_options(src, RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default());
        Expr { re: re.ok(), uses_g: src.contains("\\G"), line: Cell::new(0), from: Cell::new(0), found: RefCell::new(None) }
    }

    fn search(&self, line_id: u64, text: &str, from: usize) -> Option<Rc<Region>> {
        if !self.uses_g && self.line.get() == line_id && self.from.get() <= from {
            match &*self.found.borrow() {
                None => return None,
                Some(r) if r.pos(0).is_some_and(|p| p.0 >= from) => return Some(r.clone()),
                _ => {}
            }
        }
        let mut region = Region::new();
        // Limits keep a hopeless pattern from freezing the editor.
        let mut limits = MatchParam::default();
        limits.set_match_stack_limit(100_000);
        limits.set_retry_limit_in_match(200_000);
        let hit = self.re.as_ref()?.search_with_param(text, from, text.len(), SearchOptions::SEARCH_OPTION_NONE, Some(&mut region), limits).ok().flatten();
        let out = hit.map(|_| Rc::new(region));
        self.line.set(line_id);
        self.from.set(from);
        *self.found.borrow_mut() = out.clone();
        out
    }
}

struct Scanner {
    patterns: Vec<(Rc<str>, RuleId)>,
    /// Compiled for each combination of: `\A` may match, `\G` may match.
    ready: [RefCell<Option<Rc<Vec<(Rc<Expr>, RuleId)>>>>; 4],
}

const END: RuleId = u32::MAX;

struct Injection {
    selector: Selector,
    priority: i8,
    rule: RuleId,
}

/// A grammar together with everything compiled for it.
pub struct Grammar {
    root: State,
    rules: RefCell<Vec<Rc<Rule>>>,
    by_raw: RefCell<HashMap<(usize, usize), RuleId>>,
    scanners: RefCell<HashMap<(RuleId, Option<Rc<str>>), Rc<Scanner>>>,
    base: Rc<Context>,
    injections: RefCell<Vec<Injection>>,
}

/// All grammars, and the styles for the current theme.
pub struct Registry {
    sources: HashMap<String, Option<Rc<Source>>>,
    grammars: HashMap<String, Option<Rc<Grammar>>>,
    exprs: HashMap<Rc<str>, Rc<Expr>>,
    pub scopes: Scopes,
    pub theme: Theme,
    line_id: u64,
}

impl Registry {
    pub fn new(theme: Theme) -> Self {
        Registry { sources: HashMap::new(), grammars: HashMap::new(), exprs: HashMap::new(), scopes: Scopes::new(&theme), theme, line_id: 0 }
    }

    /// Gives every known scope the new theme's style. Tokens stay valid.
    pub fn set_theme(&mut self, theme: Theme) {
        self.scopes.entries[0].style = theme.base;
        for i in 1..self.scopes.entries.len() {
            let e = &self.scopes.entries[i];
            let style = self.scopes.compute(e.parent, &e.name.clone(), &theme);
            self.scopes.entries[i].style = style;
        }
        self.theme = theme;
    }

    fn source(&mut self, index: &ext::Index, scope: &str) -> Option<Rc<Source>> {
        if let Some(s) = self.sources.get(scope) {
            return s.clone();
        }
        let s = index.grammars.get(scope).and_then(|g| ext::read(&g.path)).and_then(|b| json::parse_bytes(&b)).map(|json| Rc::new(Source { json }));
        self.sources.insert(scope.into(), s.clone());
        s
    }

    pub fn grammar(&mut self, index: &ext::Index, scope: &str) -> Option<Rc<Grammar>> {
        if let Some(g) = self.grammars.get(scope) {
            return g.clone();
        }
        let g = self.build(index, scope).map(Rc::new);
        self.grammars.insert(scope.into(), g.clone());
        g
    }

    fn build(&mut self, index: &ext::Index, scope: &str) -> Option<Grammar> {
        let source = self.source(index, scope)?;
        let base = Rc::new(Context { repository: &source.json["repository"], source: source.clone(), outer: None });
        let name = source.json["scopeName"].as_str().unwrap_or(scope).to_string();
        let scopes = self.scopes.push(0, &name, &self.theme);
        let root = Rc::new(Frame { parent: None, rule: 1, enter: Cell::new(-1), anchor: Cell::new(-1), end: None, name_scopes: scopes, content_scopes: scopes, begin_ate_line: false });
        let g = Grammar { root, rules: RefCell::new(vec![]), by_raw: RefCell::new(HashMap::new()), scanners: RefCell::new(HashMap::new()), base: base.clone(), injections: RefCell::new(vec![]) };
        let nothing = Rule { name: None, content: None, kind: Kind::Group, patterns: Patterns { raw: &Value::Null, context: base.clone(), ids: RefCell::new(Some(Rc::new(vec![]))) } };
        g.rules.borrow_mut().push(Rc::new(nothing)); // id 0 means "no rule"
        g.root_rule(&base);

        for (selector, raw) in source.json["injections"].as_object().into_iter().flatten() {
            let rule = g.compile(raw, &base);
            g.inject(selector, rule);
        }
        let others: Vec<String> = index.grammars.iter().filter(|(_, e)| e.inject_to.iter().any(|t| t == &name)).map(|(s, _)| s.clone()).collect();
        for other in others {
            let Some(source) = self.source(index, &other) else { continue };
            let context = Rc::new(Context { repository: &source.json["repository"], source: source.clone(), outer: None });
            let selector = source.json["injectionSelector"].as_str().unwrap_or("").to_string();
            let rule = g.root_rule(&context);
            g.inject(&selector, rule);
        }
        g.injections.borrow_mut().sort_by_key(|i| i.priority);
        Some(g)
    }

    fn expr(&mut self, src: Rc<str>) -> Rc<Expr> {
        self.exprs.entry(src).or_insert_with_key(|s| Rc::new(Expr::new(s))).clone()
    }

    /// Tokenizes one line, which has to end in `\n`. Returns the state for the next line.
    pub fn line(&mut self, index: &ext::Index, g: &Grammar, text: &str, state: Option<&State>, out: &mut Vec<Token>) -> State {
        let first = state.is_none();
        let start = state.unwrap_or(&g.root).clone();
        let mut f = Some(&start);
        while let Some(x) = f {
            x.enter.set(-1);
            x.anchor.set(-1);
            f = x.parent.as_ref();
        }
        self.line_id += 1;
        let mut run = Run { reg: self, index, g, out, last: 0, budget: 20_000 };
        run.string(text, first, 0, start, true)
    }
}

impl Grammar {
    fn rule(&self, id: RuleId) -> Rc<Rule> {
        self.rules.borrow()[id as usize].clone()
    }

    fn root_rule(&self, c: &Rc<Context>) -> RuleId {
        self.compile(&c.source.json, c)
    }

    fn inject(&self, selector: &str, rule: RuleId) {
        for part in selector.split(',') {
            let part = part.trim();
            let (priority, rest) = match part.get(..2) {
                Some("L:") => (-1, &part[2..]),
                Some("R:") => (1, &part[2..]),
                _ => (0, part),
            };
            self.injections.borrow_mut().push(Injection { selector: Selector::parse(rest), priority, rule });
        }
    }

    fn captures(&self, raw: &Value, c: &Rc<Context>) -> Captures {
        let mut out: Captures = vec![];
        let entries: Vec<(usize, &Value)> = match raw {
            Value::Object(m) => m.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect(),
            Value::Array(a) => a.iter().enumerate().collect(),
            _ => vec![],
        };
        for (i, v) in entries {
            if i > 200 {
                continue;
            }
            if out.len() <= i {
                out.resize_with(i + 1, || None);
            }
            let rule = if v["patterns"].is_array() { self.compile(v, c) } else { 0 };
            out[i] = Some((v["name"].as_str().map(Into::into), v["contentName"].as_str().map(Into::into), rule));
        }
        out
    }

    fn compile(&self, raw: &Value, c: &Rc<Context>) -> RuleId {
        // The same rule under another grammar's repository is another rule.
        let key = (raw as *const Value as usize, Rc::as_ptr(&c.source) as usize);
        if let Some(id) = self.by_raw.borrow().get(&key) {
            return *id;
        }
        let context = if raw["repository"].is_object() && !std::ptr::eq(&raw["repository"], c.repository) {
            Rc::new(Context { source: c.source.clone(), repository: &raw["repository"], outer: Some(c.clone()) })
        } else {
            c.clone()
        };
        let s = |k: &str| raw[k].as_str().map(Rc::<str>::from);
        let shared = &raw["captures"];
        let caps = |k: &str| self.captures(if raw[k].is_null() { shared } else { &raw[k] }, &context);
        let kind = if let Some(re) = s("match") {
            Kind::Match { re, captures: self.captures(shared, &context) }
        } else if let Some(begin) = s("begin") {
            if let Some(cond) = s("while") {
                Kind::BeginWhile { begin, begin_captures: caps("beginCaptures"), refs: has_refs(&cond), cond, while_captures: caps("whileCaptures") }
            } else {
                let end = s("end").unwrap_or("\u{ffff}".into());
                Kind::BeginEnd { begin, begin_captures: caps("beginCaptures"), refs: has_refs(&end), end, end_captures: caps("endCaptures"), last: raw["applyEndPatternLast"].as_bool().unwrap_or(raw["applyEndPatternLast"] == 1) }
            }
        } else {
            Kind::Group
        };
        let is_root = std::ptr::eq(raw, &c.source.json);
        // A rule that is only `{"include": …}` acts like a group with that one pattern.
        let list = if raw["patterns"].is_array() { &raw["patterns"] } else { raw };
        let ids = if list.is_array() || raw["include"].is_string() { None } else { Some(Rc::new(vec![])) };
        let rule = Rule { name: if is_root { None } else { s("name") }, content: s("contentName"), kind, patterns: Patterns { raw: list, context, ids: RefCell::new(ids) } };
        let mut rules = self.rules.borrow_mut();
        rules.push(Rc::new(rule));
        let id = rules.len() as RuleId - 1;
        self.by_raw.borrow_mut().insert(key, id);
        id
    }

    /// The rules inside a rule. Resolves its includes the first time.
    fn children(&self, reg: &mut Registry, index: &ext::Index, rule: &Rule) -> Rc<Vec<RuleId>> {
        if let Some(ids) = &*rule.patterns.ids.borrow() {
            return ids.clone();
        }
        let c = &rule.patterns.context;
        // SAFETY: `raw` points into `context.source.json`, which the context keeps alive and nobody changes.
        let raw = unsafe { &*rule.patterns.raw };
        let one = std::slice::from_ref(raw);
        let mut ids = vec![];
        for p in raw.as_array().map_or(one, |a| a.as_slice()) {
            if p["disabled"] == 1 || p["disabled"] == true {
                continue;
            }
            let id = match p["include"].as_str() {
                None => Some(self.compile(p, c)),
                Some("$self") => Some(self.root_rule(&outermost(c))),
                Some("$base") => Some(self.root_rule(&self.base)),
                Some(name) if name.starts_with('#') => self.lookup(c, &name[1..]),
                Some(name) => {
                    let (scope, inner) = name.split_once('#').map_or((name, None), |(a, b)| (a, Some(b)));
                    reg.source(index, scope).and_then(|source| {
                        let ctx = Rc::new(Context { repository: &source.json["repository"], source: source.clone(), outer: None });
                        match inner {
                            Some(n) => self.lookup(&ctx, n),
                            None => Some(self.root_rule(&ctx)),
                        }
                    })
                }
            };
            ids.extend(id);
        }
        let ids = Rc::new(ids);
        *rule.patterns.ids.borrow_mut() = Some(ids.clone());
        ids
    }

    fn lookup(&self, c: &Rc<Context>, name: &str) -> Option<RuleId> {
        let mut at = Some(c);
        while let Some(x) = at {
            // SAFETY: as in `children`.
            let found = unsafe { &(&*x.repository)[name] };
            if !found.is_null() {
                return Some(self.compile(found, x));
            }
            at = x.outer.as_ref();
        }
        None
    }

    fn collect(&self, reg: &mut Registry, index: &ext::Index, id: RuleId, out: &mut Vec<(Rc<str>, RuleId)>, seen: &mut HashSet<RuleId>) {
        let rule = self.rule(id);
        match &rule.kind {
            Kind::Match { re, .. } => out.push((re.clone(), id)),
            Kind::BeginEnd { begin, .. } | Kind::BeginWhile { begin, .. } => out.push((begin.clone(), id)),
            Kind::Group => {
                if seen.insert(id) {
                    for child in self.children(reg, index, &rule).iter() {
                        self.collect(reg, index, *child, out, seen);
                    }
                }
            }
        }
    }

    fn scanner(&self, reg: &mut Registry, index: &ext::Index, id: RuleId, end: Option<&Rc<str>>) -> Rc<Scanner> {
        let key = (id, end.cloned());
        if let Some(s) = self.scanners.borrow().get(&key) {
            return s.clone();
        }
        let rule = self.rule(id);
        let mut patterns = vec![];
        let mut seen = HashSet::from([id]);
        for child in self.children(reg, index, &rule).iter() {
            self.collect(reg, index, *child, &mut patterns, &mut seen);
        }
        if let Kind::Match { re, .. } = &rule.kind {
            patterns.push((re.clone(), id));
        }
        if let Kind::BeginEnd { end: plain, last, .. } = &rule.kind {
            let e = (end.unwrap_or(plain).clone(), END);
            if *last { patterns.push(e) } else { patterns.insert(0, e) }
        }
        let s = Rc::new(Scanner { patterns, ready: Default::default() });
        let mut all = self.scanners.borrow_mut();
        if all.len() > 4000 {
            all.clear(); // heredocs and raw strings each make their own end pattern
        }
        all.insert(key, s.clone());
        s
    }
}

fn outermost(c: &Rc<Context>) -> Rc<Context> {
    let mut c = c;
    while let Some(o) = &c.outer {
        c = o;
    }
    c.clone()
}

fn has_refs(re: &str) -> bool {
    let b = re.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'\\' {
            if b[i + 1].is_ascii_digit() {
                return true;
            }
            i += 1;
        }
        i += 1;
    }
    false
}

/// Fills `\1` in an end pattern with what the begin pattern matched.
fn fill_refs(re: &str, text: &str, m: &Region) -> Rc<str> {
    let mut out = String::new();
    let mut chars = re.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut n = String::new();
        while let Some(d) = chars.next_if(|d| d.is_ascii_digit()) {
            n.push(d);
        }
        if n.is_empty() {
            out.push('\\');
            out.extend(chars.next());
        } else if let Some((a, b)) = n.parse().ok().and_then(|i| m.pos(i)) {
            for c in text[a..b].chars() {
                if "-\\{}*+?|^$.,[]()#".contains(c) || c.is_whitespace() {
                    out.push('\\');
                }
                out.push(c);
            }
        }
    }
    out.into()
}

/// Scope names may hold `$1` or `${1:/downcase}`.
fn fill_name(name: &str, text: &str, m: &Region) -> Rc<str> {
    if !name.contains('$') {
        return name.into();
    }
    let mut out = String::new();
    let mut rest = name;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let (digits, op, used) = if let Some(r) = rest.strip_prefix('{')
            && let Some(end) = r.find('}')
        {
            let (d, op) = r[..end].split_once(":/").unwrap_or((&r[..end], ""));
            (d, op, end + 2)
        } else {
            let n = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            (&rest[..n], "", n)
        };
        match digits.parse::<usize>() {
            Ok(n) => {
                let got = m.pos(n).map_or("", |(a, b)| &text[a..b]).trim_start_matches('.');
                match op {
                    "downcase" => out.push_str(&got.to_lowercase()),
                    "upcase" => out.push_str(&got.to_uppercase()),
                    _ => out.push_str(got),
                }
                rest = &rest[used..];
            }
            Err(_) => out.push('$'),
        }
    }
    out.push_str(rest);
    out.into()
}

struct Run<'a> {
    reg: &'a mut Registry,
    index: &'a ext::Index,
    g: &'a Grammar,
    out: &'a mut Vec<Token>,
    last: usize,
    budget: u32,
}

impl Run<'_> {
    fn produce(&mut self, scope: ScopeId, end: usize) {
        if end <= self.last {
            return;
        }
        if self.out.last().is_none_or(|t| t.scope != scope) {
            self.out.push(Token { start: self.last as u32, scope });
        }
        self.last = end;
    }

    fn scopes(&mut self, parent: ScopeId, name: Option<&Rc<str>>, text: &str, m: &Region) -> ScopeId {
        match name {
            None => parent,
            Some(n) => {
                let n = fill_name(n, text, m);
                self.reg.scopes.push(parent, &n, &self.reg.theme)
            }
        }
    }

    fn search(&mut self, s: &Scanner, text: &str, first: bool, pos: usize, anchor: i32) -> Option<(Rc<Region>, RuleId)> {
        let allow_g = anchor == pos as i32;
        let slot = &s.ready[first as usize * 2 + allow_g as usize];
        let ready = slot.borrow().clone();
        let ready = ready.unwrap_or_else(|| {
            let list = s.patterns.iter().map(|(src, id)| {
                let mut src = src.clone();
                if !first && src.contains("\\A") {
                    src = src.replace("\\A", "\u{ffff}").into();
                }
                if !allow_g && src.contains("\\G") {
                    src = src.replace("\\G", "\u{ffff}").into();
                }
                (self.reg.expr(src), *id)
            });
            let list = Rc::new(list.collect::<Vec<_>>());
            *slot.borrow_mut() = Some(list.clone());
            list
        });
        let mut best: Option<(usize, Rc<Region>, RuleId)> = None;
        for (e, id) in ready.iter() {
            let Some(m) = e.search(self.reg.line_id, text, pos) else { continue };
            let at = m.pos(0).map_or(usize::MAX, |p| p.0);
            if best.as_ref().is_none_or(|b| at < b.0) {
                best = Some((at, m, *id));
                if at == pos {
                    break;
                }
            }
        }
        best.map(|(_, m, id)| (m, id))
    }

    fn find(&mut self, text: &str, first: bool, pos: usize, stack: &State, anchor: i32) -> Option<(Rc<Region>, RuleId)> {
        let scanner = self.g.scanner(self.reg, self.index, stack.rule, stack.end.as_ref());
        let normal = self.search(&scanner, text, first, pos, anchor);
        if self.g.injections.borrow().is_empty() {
            return normal;
        }
        let names = self.reg.scopes.names(stack.content_scopes);
        let fitting: Vec<(i8, RuleId)> = self.g.injections.borrow().iter().filter(|i| i.selector.matches(&names)).map(|i| (i.priority, i.rule)).collect();
        let mut best: Option<(usize, Rc<Region>, RuleId, i8)> = None;
        for (priority, rule) in fitting {
            let s = self.g.scanner(self.reg, self.index, rule, None);
            if let Some((m, id)) = self.search(&s, text, first, pos, anchor) {
                let at = m.pos(0).map_or(usize::MAX, |p| p.0);
                if best.as_ref().is_none_or(|b| at < b.0) {
                    best = Some((at, m, id, priority));
                    if at == pos {
                        break;
                    }
                }
            }
        }
        match (normal, best) {
            (n, None) => n,
            (None, Some((_, m, id, _))) => Some((m, id)),
            (Some(n), Some((at, m, id, priority))) => {
                let n_at = n.0.pos(0).map_or(usize::MAX, |p| p.0);
                if at < n_at || priority < 0 && at == n_at { Some((m, id)) } else { Some(n) }
            }
        }
    }

    /// Checks `while` conditions at the start of a line, outermost first.
    fn conditions(&mut self, text: &str, first: &mut bool, pos: &mut usize, mut stack: State) -> (State, i32) {
        let mut anchor = if stack.begin_ate_line { 0 } else { -1 };
        let mut open = vec![];
        let mut f = Some(stack.clone());
        while let Some(x) = f {
            if matches!(self.g.rule(x.rule).kind, Kind::BeginWhile { .. }) {
                open.push(x.clone());
            }
            f = x.parent.clone();
        }
        for x in open.into_iter().rev() {
            let rule = self.g.rule(x.rule);
            let Kind::BeginWhile { cond, while_captures, .. } = &rule.kind else { continue };
            let s = Scanner { patterns: vec![(x.end.as_ref().unwrap_or(cond).clone(), END)], ready: Default::default() };
            match self.search(&s, text, *first, *pos, anchor) {
                Some((m, _)) => {
                    let (a, b) = m.pos(0).unwrap_or((0, 0));
                    self.produce(x.content_scopes, a);
                    self.captures(text, *first, x.content_scopes, while_captures, &m);
                    self.produce(x.content_scopes, b);
                    anchor = b as i32;
                    if b > *pos {
                        *pos = b;
                        *first = false;
                    }
                }
                None => {
                    if let Some(p) = &x.parent {
                        stack = p.clone();
                    }
                    break;
                }
            }
        }
        (stack, anchor)
    }

    fn string(&mut self, text: &str, mut first: bool, mut pos: usize, mut stack: State, check: bool) -> State {
        let len = text.len();
        let mut anchor = -1;
        if check {
            (stack, anchor) = self.conditions(text, &mut first, &mut pos, stack);
        }
        loop {
            self.budget = self.budget.saturating_sub(1);
            let found = if self.budget > 0 { self.find(text, first, pos, &stack, anchor) } else { None };
            let Some((m, id)) = found else {
                self.produce(stack.content_scopes, len);
                break;
            };
            let (from, to) = m.pos(0).unwrap_or((pos, pos));
            let moved = to > pos;
            if id == END {
                let rule = self.g.rule(stack.rule);
                self.produce(stack.content_scopes, from);
                if let Kind::BeginEnd { end_captures, .. } = &rule.kind {
                    self.captures(text, first, stack.name_scopes, end_captures, &m);
                }
                self.produce(stack.name_scopes, to);
                let popped = stack.clone();
                if let Some(p) = &popped.parent {
                    stack = p.clone();
                }
                anchor = popped.anchor.get();
                if !moved && popped.enter.get() == pos as i32 {
                    // The grammar goes round in circles here.
                    stack = popped;
                    self.produce(stack.content_scopes, len);
                    break;
                }
            } else {
                let rule = self.g.rule(id);
                self.produce(stack.content_scopes, from);
                let before = stack.clone();
                let name = self.scopes(stack.content_scopes, rule.name.as_ref(), text, &m);
                let frame = |end, content| {
                    Rc::new(Frame { parent: Some(before.clone()), rule: id, enter: Cell::new(pos as i32), anchor: Cell::new(anchor), end, name_scopes: name, content_scopes: content, begin_ate_line: to == len })
                };
                match &rule.kind {
                    Kind::BeginEnd { begin_captures: caps, end: close, refs, .. } | Kind::BeginWhile { begin_captures: caps, cond: close, refs, .. } => {
                        self.captures(text, first, name, caps, &m);
                        self.produce(name, to);
                        let content = self.scopes(name, rule.content.as_ref(), text, &m);
                        stack = frame(refs.then(|| fill_refs(close, text, &m)), content);
                        anchor = to as i32;
                        if !moved && before.rule == id {
                            stack = before;
                            self.produce(stack.content_scopes, len);
                            break;
                        }
                    }
                    Kind::Match { captures, .. } => {
                        self.captures(text, first, name, captures, &m);
                        self.produce(name, to);
                        if !moved {
                            if let Some(p) = &before.parent {
                                stack = p.clone();
                            }
                            self.produce(stack.content_scopes, len);
                            break;
                        }
                    }
                    Kind::Group => {}
                }
            }
            if to > pos {
                pos = to;
                first = false;
            }
        }
        stack
    }

    fn captures(&mut self, text: &str, first: bool, scope: ScopeId, caps: &Captures, m: &Region) {
        if caps.is_empty() {
            return;
        }
        let max = m.pos(0).map_or(0, |p| p.1);
        let mut local: Vec<(ScopeId, usize)> = vec![];
        for (i, c) in caps.iter().enumerate().take(m.len()) {
            let Some((name, content, rule)) = c else { continue };
            let Some((a, b)) = m.pos(i) else { continue };
            if a == b {
                continue;
            }
            if a > max {
                break;
            }
            while let Some(&(s, end)) = local.last()
                && end <= a
            {
                self.produce(s, end);
                local.pop();
            }
            let around = local.last().map_or(scope, |l| l.0);
            self.produce(around, a);
            let named = self.scopes(around, name.as_ref(), text, m);
            if *rule != 0 {
                let inner = self.scopes(named, content.as_ref(), text, m);
                let f = Rc::new(Frame { parent: None, rule: *rule, enter: Cell::new(a as i32), anchor: Cell::new(-1), end: None, name_scopes: named, content_scopes: inner, begin_ate_line: false });
                // The inside is a text of its own, so earlier searches in the line do not count.
                self.reg.line_id += 1;
                self.string(&text[..b], first && a == 0, a, f, false);
                self.reg.line_id += 1;
                continue;
            }
            if name.is_some() {
                local.push((named, b));
            }
        }
        while let Some((s, end)) = local.pop() {
            self.produce(s, end);
        }
    }
}

/// `source.js -comment`, `(text.html | text.xml) - meta.tag`, …
enum Selector {
    Path(Vec<String>),
    Not(Box<Selector>),
    All(Vec<Selector>),
    Any(Vec<Selector>),
}

impl Selector {
    fn parse(s: &str) -> Selector {
        let spaced = s.replace('(', " ( ").replace(')', " ) ").replace('|', " | ").replace('&', " ");
        let words: Vec<&str> = spaced.split_whitespace().collect();
        Self::any(&words, &mut 0)
    }

    fn any(w: &[&str], i: &mut usize) -> Selector {
        let mut out = vec![Self::all(w, i)];
        while w.get(*i).is_some_and(|x| *x == "|" || *x == ",") {
            *i += 1;
            out.push(Self::all(w, i));
        }
        Selector::Any(out)
    }

    fn all(w: &[&str], i: &mut usize) -> Selector {
        let mut out = vec![];
        while let Some(x) = w.get(*i) {
            match *x {
                "|" | "," | ")" => break,
                _ => out.push(Self::one(w, i)),
            }
        }
        Selector::All(out)
    }

    fn one(w: &[&str], i: &mut usize) -> Selector {
        match w[*i] {
            "(" => {
                *i += 1;
                let s = Self::any(w, i);
                *i += 1;
                s
            }
            "-" => {
                *i += 1;
                if *i < w.len() { Selector::Not(Box::new(Self::one(w, i))) } else { Selector::All(vec![]) }
            }
            x if x.starts_with('-') => {
                *i += 1;
                Selector::Not(Box::new(Selector::Path(vec![x[1..].into()])))
            }
            _ => {
                let mut path = vec![];
                while let Some(x) = w.get(*i)
                    && !["|", ",", "(", ")"].contains(x)
                    && !x.starts_with('-')
                {
                    path.push(x.to_string());
                    *i += 1;
                }
                Selector::Path(path)
            }
        }
    }

    fn matches(&self, scopes: &[Rc<str>]) -> bool {
        match self {
            Selector::Path(p) => {
                let mut at = scopes.iter();
                p.iter().all(|want| at.any(|s| s.strip_prefix(want.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('.'))))
            }
            Selector::Not(s) => !s.matches(scopes),
            Selector::All(a) => a.iter().all(|s| s.matches(scopes)),
            Selector::Any(a) => a.iter().any(|s| s.matches(scopes)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn tokens(scope: &str, text: &str) -> Vec<(String, String)> {
        let none = Path::new("does-not-exist");
        let index = ext::Index::load(none, &none.join("x"), false);
        let mut reg = Registry::new(Theme::load(None, &Value::Null));
        let g = reg.grammar(&index, scope).expect("grammar");
        let mut state = None;
        let mut all = vec![];
        for line in text.split_inclusive('\n') {
            let mut out = vec![];
            state = Some(reg.line(&index, &g, line, state.as_ref(), &mut out));
            for (i, t) in out.iter().enumerate() {
                let end = out.get(i + 1).map_or(line.len(), |n| n.start as usize);
                let names = reg.scopes.names(t.scope).join(" ");
                all.push((line[t.start as usize..end].to_string(), names));
            }
        }
        all
    }

    fn has(t: &[(String, String)], text: &str, scope: &str) {
        assert!(t.iter().any(|(a, b)| a.trim() == text && b.contains(scope)), "{text} is not {scope} in {t:#?}");
    }

    #[test]
    fn rust() {
        let t = tokens("source.rust", "fn main() {\n    let s = \"hi\"; // note\n}\n");
        has(&t, "fn", "keyword.other.fn.rust");
        has(&t, "main", "entity.name.function");
        has(&t, "hi", "string.quoted.double");
        has(&t, "note", "comment.line");
    }

    #[test]
    fn block_comments_cross_lines() {
        let t = tokens("source.cpp", "/* a\n b */ int x = 1;\n#include <a.h>\n");
        has(&t, "b", "comment.block");
        has(&t, "int", "storage.type");
        has(&t, "1", "constant.numeric");
    }

    #[test]
    fn heredoc_end_uses_the_begin_match() {
        let t = tokens("source.shell", "cat <<XY\nhello\nXY\necho done\n");
        has(&t, "hello", "string.unquoted.heredoc");
        assert!(!t.iter().any(|(a, b)| a.contains("done") && b.contains("heredoc")), "{t:#?}");
    }

    #[test]
    fn languages_inside_languages() {
        let t = tokens("text.html.derivative", "<style>a { color: red; }</style>\n<script>let a = 1;</script>\n");
        has(&t, "color", "support.type.property-name.css");
        has(&t, "let", "storage.type");
        let t = tokens("text.html.markdown", "# Title\n\n```python\ndef f(): pass\n```\nafter\n");
        has(&t, "Title", "markup.heading");
        has(&t, "def", "storage.type.function.python");
        assert!(t.last().unwrap().1.contains("paragraph"), "{t:#?}");
    }

    /// Every built-in grammar has to survive a mixed text.
    #[test]
    fn all_builtin_grammars_run() {
        let none = Path::new("does-not-exist");
        let index = ext::Index::load(none, &none.join("x"), false);
        let mut reg = Registry::new(Theme::load(None, &Value::Null));
        for scope in index.grammars.keys() {
            let Some(g) = reg.grammar(&index, scope) else { panic!("{scope} does not load") };
            let mut state = None;
            for line in ["#include <x> // ế\n", "<a href=\"b\">{{ x }}</a>\n", "def f(a, b): return \"%s\" % a\n", "let x = `a${1 + 2}`; /* c */\n", "\n"] {
                let mut out = vec![];
                state = Some(reg.line(&index, &g, line, state.as_ref(), &mut out));
                assert_eq!(out[0].start, 0, "{scope}");
            }
        }
    }
}
