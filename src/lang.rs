//! What an extension's language configuration says about brackets, comments and indentation. And snippets.

use crate::{ext, json};
use onig::Regex;
use serde_json::Value;

pub struct Enter {
    before: Regex,
    after: Option<Regex>,
    /// indent, outdent, indentOutdent, none
    pub action: String,
    pub append: String,
}

#[derive(Default)]
pub struct Config {
    pub line_comment: Option<String>,
    pub block_comment: Option<(String, String)>,
    pub close: Vec<(String, String, bool)>,
    pub surround: Vec<(String, String)>,
    pub indent_more: Option<Regex>,
    pub indent_less: Option<Regex>,
    pub enter: Vec<Enter>,
}

fn regex(v: &Value) -> Option<Regex> {
    let s = v.as_str().or(v["pattern"].as_str())?;
    Regex::new(s).ok()
}

fn pairs(v: &Value) -> Vec<(String, String, bool)> {
    let one = |p: &Value| {
        let (a, b) = if p.is_array() { (&p[0], &p[1]) } else { (&p["open"], &p["close"]) };
        let skip = p["notIn"].as_array().is_some_and(|n| n.iter().any(|x| x == "string"));
        Some((a.as_str()?.to_string(), b.as_str()?.to_string(), skip))
    };
    v.as_array().into_iter().flatten().filter_map(one).collect()
}

impl Config {
    pub fn load(index: &ext::Index, lang: &str) -> Config {
        let v = index.languages.iter().find(|l| l.id == lang).and_then(|l| l.config.as_ref()).and_then(|p| ext::read(p)).and_then(|b| json::parse_bytes(&b)).unwrap_or_default();
        let c = &v["comments"];
        let plain = [("(", ")"), ("[", "]"), ("{", "}"), ("\"", "\"")];
        let mut close = pairs(&v["autoClosingPairs"]);
        if close.is_empty() {
            close = plain.iter().map(|(a, b)| (a.to_string(), b.to_string(), *a == "\"")).collect();
        }
        let mut surround: Vec<_> = pairs(&v["surroundingPairs"]).into_iter().map(|p| (p.0, p.1)).collect();
        if surround.is_empty() {
            surround = plain.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        }
        let mut enter = vec![];
        for r in v["onEnterRules"].as_array().into_iter().flatten() {
            let Some(before) = regex(&r["beforeText"]) else { continue };
            let a = &r["action"];
            let action = a["indent"].as_str().or(a["indentAction"].as_str()).unwrap_or("none");
            if !r["previousLineText"].is_null() {
                continue;
            }
            enter.push(Enter { before, after: regex(&r["afterText"]), action: action.into(), append: a["appendText"].as_str().unwrap_or("").into() });
        }
        Config {
            line_comment: c["lineComment"].as_str().or(c["lineComment"]["comment"].as_str()).map(Into::into),
            block_comment: c["blockComment"][0].as_str().zip(c["blockComment"][1].as_str()).map(|(a, b)| (a.into(), b.into())),
            close,
            surround,
            indent_more: regex(&v["indentationRules"]["increaseIndentPattern"]),
            indent_less: regex(&v["indentationRules"]["decreaseIndentPattern"]),
            enter,
        }
    }

    pub fn on_enter(&self, before: &str, after: &str) -> Option<&Enter> {
        self.enter.iter().find(|r| r.before.find(before).is_some() && r.after.as_ref().is_none_or(|a| a.find(after).is_some()))
    }
}

#[derive(Clone, Debug)]
pub struct Snippet {
    pub prefix: String,
    pub name: String,
    pub body: String,
}

pub fn snippets(index: &ext::Index, lang: &str, own: &std::path::Path) -> Vec<Snippet> {
    let mut paths: Vec<String> = index.snippets.iter().filter(|s| s.0 == lang).map(|s| s.1.clone()).collect();
    paths.push(own.join(format!("{lang}.json")).to_string_lossy().into_owned());
    paths.extend(std::fs::read_dir(own).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "code-snippets")).map(|p| p.to_string_lossy().into_owned()));
    let mut out = vec![];
    for path in paths {
        let Some(v) = ext::read(&path).and_then(|b| json::parse_bytes(&b)) else { continue };
        for (name, s) in v.as_object().into_iter().flatten() {
            if let Some(scope) = s["scope"].as_str()
                && !scope.split(',').any(|x| x.trim() == lang)
            {
                continue;
            }
            let body = match &s["body"] {
                Value::Array(a) => a.iter().filter_map(|l| l.as_str()).collect::<Vec<_>>().join("\n"),
                b => b.as_str().unwrap_or("").into(),
            };
            let prefixes = match &s["prefix"] {
                Value::Array(a) => a.iter().filter_map(|p| p.as_str()).map(String::from).collect(),
                p => vec![p.as_str().unwrap_or("").to_string()],
            };
            out.extend(prefixes.into_iter().filter(|p| !p.is_empty()).map(|prefix| Snippet { prefix, name: name.clone(), body: body.clone() }));
        }
    }
    out
}

/// A snippet's text and its stops: number and char ranges in the text. Stop 0 is where the caret ends.
pub fn expand(body: &str, vars: &dyn Fn(&str) -> Option<String>) -> (String, Vec<(u32, Vec<(usize, usize)>)>) {
    struct P<'a> {
        s: Vec<char>,
        i: usize,
        out: Vec<char>,
        stops: Vec<(u32, usize, usize)>,
        values: std::collections::HashMap<u32, String>,
        vars: &'a dyn Fn(&str) -> Option<String>,
    }
    impl P<'_> {
        fn run(&mut self, inside: bool) {
            while let Some(&c) = self.s.get(self.i) {
                self.i += 1;
                match c {
                    '\\' if self.s.get(self.i).is_some_and(|c| "$}\\,|".contains(*c)) => {
                        self.out.push(self.s[self.i]);
                        self.i += 1;
                    }
                    '}' if inside => return,
                    '$' => self.dollar(),
                    c => self.out.push(c),
                }
            }
        }
        fn word(&mut self) -> String {
            let from = self.i;
            while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_') {
                self.i += 1;
                // `$1abc` is stop 1 and then text.
                if self.s[from].is_ascii_digit() && !self.s.get(self.i).is_some_and(|c| c.is_ascii_digit()) {
                    break;
                }
            }
            self.s[from..self.i].iter().collect()
        }
        fn dollar(&mut self) {
            let brace = self.s.get(self.i) == Some(&'{');
            self.i += brace as usize;
            let w = self.word();
            if w.is_empty() {
                return self.out.push('$');
            }
            let start = self.out.len();
            let mut default = false;
            if brace {
                match self.s.get(self.i) {
                    Some(':') => {
                        self.i += 1;
                        default = true;
                        self.run(true);
                    }
                    Some('|') => {
                        // A choice: take the first.
                        self.i += 1;
                        let mut first = true;
                        while let Some(&c) = self.s.get(self.i) {
                            self.i += 1;
                            match c {
                                '|' => break,
                                ',' => first = false,
                                c if first => self.out.push(c),
                                _ => {}
                            }
                        }
                        default = true;
                        self.i += 1;
                    }
                    _ => {
                        // A transformation: not supported, so skipped.
                        while self.s.get(self.i).is_some_and(|c| *c != '}') {
                            self.i += 1;
                        }
                        self.i += 1;
                    }
                }
            }
            match w.parse::<u32>() {
                Ok(n) => {
                    if default {
                        self.values.insert(n, self.out[start..].iter().collect());
                    } else if let Some(v) = self.values.get(&n) {
                        self.out.extend(v.chars());
                    }
                    self.stops.push((n, start, self.out.len()));
                }
                Err(_) => {
                    if let Some(v) = (self.vars)(&w) {
                        self.out.truncate(start);
                        self.out.extend(v.chars());
                    }
                }
            }
        }
    }
    let mut p = P { s: body.chars().collect(), i: 0, out: vec![], stops: vec![], values: Default::default(), vars };
    p.run(false);
    let end = p.out.len();
    let mut numbers: Vec<u32> = p.stops.iter().map(|s| s.0).filter(|n| *n > 0).collect();
    numbers.sort();
    numbers.dedup();
    let of = |n: u32| p.stops.iter().filter(|s| s.0 == n).map(|s| (s.1, s.2)).collect::<Vec<_>>();
    let mut stops: Vec<_> = numbers.into_iter().map(|n| (n, of(n))).collect();
    let last = of(0);
    stops.push((0, if last.is_empty() { vec![(end, end)] } else { last }));
    (p.out.into_iter().collect(), stops)
}

#[cfg(test)]
mod tests {
    #[test]
    fn snippets_expand() {
        let (t, s) = super::expand("for (${1:i} = 0; $1 < ${2:n}; $1++) {\n\t$0\n}", &|_| None);
        assert_eq!(t, "for (i = 0; i < n; i++) {\n\t\n}");
        assert_eq!(s[0], (1, vec![(5, 6), (12, 13), (19, 20)]));
        assert_eq!(s[2], (0, vec![(27, 27)]));
        let (t, _) = super::expand("${1|a,b|}-$TM_X-\\$1", &|v| (v == "TM_X").then(|| "q".into()));
        assert_eq!(t, "a-q-$1");
    }
}
