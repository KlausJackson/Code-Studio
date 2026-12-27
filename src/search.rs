//! Finding files by name and text in files, on all cores and only when asked.

use crate::{bg, doc};
use ignore::{WalkBuilder, WalkState};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
};

#[derive(Clone, Default, PartialEq)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    pub include: String,
    pub exclude: String,
}

impl Query {
    pub fn pattern(&self) -> Result<regex::Regex, String> {
        let mut p = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        if self.word {
            p = format!(r"\b(?:{p})\b");
        }
        regex::RegexBuilder::new(&p).case_insensitive(!self.case).multi_line(true).build().map_err(|e| e.to_string().lines().last().unwrap_or("").to_string())
    }
}

#[derive(Clone)]
pub struct Hit {
    pub line: usize,
    /// Chars in the line.
    pub from: usize,
    pub to: usize,
    /// The line, shortened around the match, and where the match is in it.
    pub text: String,
    pub at: (usize, usize),
}

pub struct FileHits {
    pub path: PathBuf,
    pub hits: Vec<Hit>,
    pub open: bool,
}

static CURRENT: AtomicU64 = AtomicU64::new(0);
pub const MOST: usize = 20_000;

pub fn walker(folders: &[PathBuf], exclude: &[String]) -> Option<WalkBuilder> {
    let mut w = WalkBuilder::new(folders.first()?);
    for f in &folders[1..] {
        w.add(f);
    }
    let base = folders[0].clone();
    let mut o = ignore::overrides::OverrideBuilder::new(&base);
    for e in ["**/.git", "**/node_modules", "**/.pio", "**/.svn"].iter().copied().chain(exclude.iter().map(|s| s.as_str())) {
        let _ = o.add(&format!("!{e}"));
    }
    if let Ok(o) = o.build() {
        w.overrides(o);
    }
    w.hidden(false).require_git(false).threads(std::thread::available_parallelism().map_or(4, |n| n.get().min(8)));
    Some(w)
}

pub fn globs(s: &str) -> Vec<String> {
    let expand = |g: &str| {
        let g = g.trim().trim_start_matches("./").replace('\\', "/");
        if g.is_empty() {
            None
        } else if g.contains('/') {
            Some(g)
        } else {
            Some(format!("**/{g}"))
        }
    };
    s.split(',').filter_map(expand).collect()
}

pub fn cancel() {
    CURRENT.fetch_add(1, Relaxed);
}

/// Searches and calls `found` on the interface thread with batches, then `done` with a note.
pub fn start(q: Query, folders: Vec<PathBuf>, found: fn(&mut crate::app::App, Vec<FileHits>), done: fn(&mut crate::app::App, Option<String>)) {
    let me = CURRENT.fetch_add(1, Relaxed) + 1;
    std::thread::spawn(move || {
        let end = |note: Option<String>| {
            bg::post(move |app| {
                if CURRENT.load(Relaxed) == me {
                    done(app, note);
                }
            })
        };
        let re = match q.pattern() {
            Ok(r) => r,
            Err(e) => return end(Some(e)),
        };
        let Some(mut w) = walker(&folders, &globs(&q.exclude)) else { return end(None) };
        let include: Vec<_> = globs(&q.include).iter().flat_map(|g| [format!("{g}/**"), g.clone()]).collect();
        if !include.is_empty() {
            let mut o = ignore::overrides::OverrideBuilder::new(&folders[0]);
            include.iter().chain(&globs(&q.exclude).iter().map(|e| format!("!{e}")).collect::<Vec<_>>()).for_each(|g| {
                let _ = o.add(g);
            });
            if let Ok(o) = o.build() {
                w.overrides(o);
            }
        }
        let total = Arc::new(AtomicUsize::new(0));
        let batch: Arc<Mutex<Vec<FileHits>>> = Arc::default();
        let send = |batch: &Mutex<Vec<FileHits>>| {
            let b = std::mem::take(&mut *batch.lock().unwrap());
            if !b.is_empty() {
                bg::post(move |app| {
                    if CURRENT.load(Relaxed) == me {
                        found(app, b);
                    }
                });
            }
        };
        w.build_parallel().run(|| {
            let (re, total, batch) = (re.clone(), total.clone(), batch.clone());
            Box::new(move |e| {
                if CURRENT.load(Relaxed) != me || total.load(Relaxed) > MOST {
                    return WalkState::Quit;
                }
                let Ok(e) = e else { return WalkState::Continue };
                if !e.file_type().is_some_and(|t| t.is_file()) || e.metadata().is_ok_and(|m| m.len() > 20_000_000) {
                    return WalkState::Continue;
                }
                let Ok(bytes) = std::fs::read(e.path()) else { return WalkState::Continue };
                if doc::is_binary(&bytes) {
                    return WalkState::Continue;
                }
                let hits = in_text(&re, &doc::decode(&bytes).0);
                if !hits.is_empty() {
                    total.fetch_add(hits.len(), Relaxed);
                    let full = {
                        let mut b = batch.lock().unwrap();
                        b.push(FileHits { path: e.path().into(), hits, open: true });
                        b.len() >= 50
                    };
                    if full {
                        send(&batch);
                    }
                }
                WalkState::Continue
            })
        });
        send(&batch);
        end((total.load(Relaxed) > MOST).then(|| format!("Stopped after {MOST} results")));
    });
}

/// `text` with every match replaced, or only the one that starts at this line and char.
pub fn replace(re: &regex::Regex, text: &str, with: &str, regex: bool, only: Option<(usize, usize)>) -> String {
    let (mut out, mut copied) = (String::with_capacity(text.len()), 0);
    let (mut line, mut start) = (0, 0);
    for c in re.captures_iter(text) {
        let m = c.get(0).unwrap();
        // What the list does not show is not replaced.
        if m.is_empty() {
            continue;
        }
        if let Some(at) = only {
            while let Some(n) = text[start..m.start()].find('\n') {
                line += 1;
                start += n + 1;
            }
            if at != (line, text[start..m.start()].chars().count()) {
                continue;
            }
        }
        out += &text[copied..m.start()];
        if regex { c.expand(with, &mut out) } else { out += with }
        copied = m.end();
    }
    out + &text[copied..]
}

pub fn in_text(re: &regex::Regex, text: &str) -> Vec<Hit> {
    let mut out = vec![];
    let (mut line, mut start) = (0, 0);
    for m in re.find_iter(text) {
        if m.is_empty() {
            continue;
        }
        while let Some(n) = text[start..m.start()].find('\n') {
            line += 1;
            start += n + 1;
        }
        let whole = text[start..].lines().next().unwrap_or("");
        let from = text[start..m.start()].chars().count();
        let len = text[m.range()].lines().next().unwrap_or("").chars().count();
        let skip = whole.chars().take_while(|c| c.is_whitespace()).count().min(from).max(from.saturating_sub(40));
        let lead = if skip > 0 && from > 40 { "…" } else { "" };
        let shown: String = lead.chars().chain(whole.chars().skip(skip).take(250)).collect();
        let at = from - skip + lead.chars().count();
        out.push(Hit { line, from, to: from + len, text: shown, at: (at, at + len) });
        if out.len() >= 2000 {
            break;
        }
    }
    out
}

/// Names of all files below the folders, relative, with forward slashes.
pub fn files(folders: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let Some(w) = walker(folders, &[]) else { return vec![] };
    let many = folders.len() > 1;
    let mut out = vec![];
    for e in w.build().flatten() {
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        out.push((relative(folders, e.path(), many), e.path().to_path_buf()));
        if out.len() > 200_000 {
            break;
        }
    }
    out
}

pub fn relative(folders: &[PathBuf], p: &Path, with_folder: bool) -> String {
    for f in folders {
        if let Ok(r) = p.strip_prefix(f) {
            let r = r.to_string_lossy().replace('\\', "/");
            return if with_folder { format!("{}/{r}", f.file_name().unwrap_or_default().to_string_lossy()) } else { r };
        }
    }
    p.to_string_lossy().into_owned()
}

/// How well `query` fits `text`, and which chars it used. None: not at all.
pub fn fuzzy(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    if query.is_empty() {
        return Some((0, vec![]));
    }
    let t: Vec<char> = text.chars().collect();
    let low: Vec<char> = t.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let q: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).flat_map(|c| c.to_lowercase()).map(|c| if c == '\\' { '/' } else { c }).collect();
    let name = t.iter().rposition(|c| *c == '/').map_or(0, |i| i + 1);
    // A match inside the file name beats one that needs the folders.
    let run = |from: usize| -> Option<(i32, Vec<usize>)> {
        let mut at = from;
        let mut used: Vec<usize> = Vec::with_capacity(q.len());
        let mut score = if from == name { 60 } else { 0 };
        for (n, c) in q.iter().enumerate() {
            let next = used.last().map(|u| u + 1).filter(|u| low.get(*u) == Some(c));
            // Prefer the start of a word when the next char does not simply go on.
            let word = |i: &usize| low[*i] == *c && (*i == 0 || !t[*i - 1].is_alphanumeric() || t[*i].is_uppercase() && !t[*i - 1].is_uppercase());
            let rest_fits = |i: usize| {
                let mut k = i + 1;
                q[n + 1..].iter().all(|c| match low[k.min(low.len())..].iter().position(|x| x == c) {
                    Some(j) => {
                        k += j + 1;
                        true
                    }
                    None => false,
                })
            };
            let i = next.or_else(|| (at..low.len()).find(|i| word(i)).filter(|i| rest_fits(*i))).or_else(|| (at..low.len()).find(|i| low[*i] == *c))?;
            score += 1 + if next.is_some() { 8 } else { 0 } + if word(&i) { 6 } else { 0 } + if i == name { 10 } else { 0 };
            used.push(i);
            at = i + 1;
        }
        Some((score - (t.len() as i32) / 8 - used[0].saturating_sub(from) as i32 / 4, used))
    };
    run(name).or_else(|| if name > 0 { run(0) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_order() {
        let best = |q: &str, all: &[&'static str]| *all.iter().filter(|t| fuzzy(q, t).is_some()).max_by_key(|t| fuzzy(q, t).unwrap().0).unwrap();
        assert_eq!(best("main", &["src/domain/x.rs", "src/main.rs", "m/a/i/n"]), "src/main.rs");
        assert_eq!(best("gs", &["Go to Symbol", "Settings", "Git: Stage"]), "Git: Stage");
        assert!(fuzzy("xyz", "abc").is_none());
        assert_eq!(fuzzy("fb", "foo_bar").unwrap().1, [0, 4]);
    }

    #[test]
    fn replaces_all_or_one() {
        let q = |t: &str, regex| Query { text: t.into(), regex, ..Default::default() }.pattern().unwrap();
        assert_eq!(replace(&q("a.", false), "a. ab\né A.", "$1", false, None), "$1 ab\né $1");
        assert_eq!(replace(&q("(a)(b)", true), "ab\né ab ab", "$2$1", true, Some((1, 2))), "ab\né ba ab");
        assert_eq!(replace(&q("x*", true), "axxb", "-", true, None), "a-b");
        assert_eq!(replace(&q("ab", false), "ab", "c", false, Some((3, 0))), "ab");
    }

    #[test]
    fn hits_have_places() {
        let q = Query { text: "ab".into(), ..Default::default() };
        let h = in_text(&q.pattern().unwrap(), "x\n  é AB ab\n");
        assert_eq!((h.len(), h[0].line, h[0].from, h[0].to), (2, 1, 4, 6));
        assert_eq!(h[0].text.chars().skip(h[0].at.0).take(2).collect::<String>(), "AB");
    }
}
