//! Word and Excel files as pages to read. The files themselves are never changed.

use std::{
    collections::HashMap,
    fmt::Write as _,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

pub type Node<'a> = roxmltree::Node<'a, 'a>;
pub type Zip = zip::ZipArchive<File>;

/// A part of the file that is longer than this would need too much memory.
const LONGEST: u64 = 160 << 20;

fn ends(name: &str, all: &[&str]) -> bool {
    name.rsplit_once('.').is_some_and(|e| all.iter().any(|a| e.1.eq_ignore_ascii_case(a)))
}

/// Files that can be shown here.
pub fn is(name: &str) -> bool {
    ends(name, &["docx", "docm", "dotx", "xlsx", "xlsm", "xltx"]) && !name.starts_with("~$")
}

/// Documents only their own programs can show.
pub fn is_foreign(name: &str) -> bool {
    ends(name, &["doc", "xls", "xlsb", "ppt", "pptx", "odt", "ods", "odp"])
}

/// Makes the pages for `file` in the folder `to`. The first one is `index.html`.
pub fn make(file: &Path, to: &Path) -> Result<(), String> {
    let mut f = File::open(file).map_err(|e| e.to_string())?;
    let mut head = [0; 4];
    let _ = f.read(&mut head);
    if head == [0xd0, 0xcf, 0x11, 0xe0] {
        return Err("This file has a password, or the format from before 2007. Only its own program can open it".into());
    }
    let mut z = zip::ZipArchive::new(f).map_err(|_| "This file is damaged or not a document")?;
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    if ends(&file.to_string_lossy(), &["docx", "docm", "dotx"]) { crate::word::make(&mut z, to) } else { crate::excel::make(&mut z, to) }
}

/// Where the pages of one tab are. The name says which window made it.
pub fn folder(data: &Path, id: u32) -> PathBuf {
    data.join("cache/office").join(format!("{}-{id}", std::process::id()))
}

/// What a window that did not end properly left behind.
pub fn clean(data: &Path) {
    let _ = std::fs::remove_dir_all(data.join("cache/office"));
}

pub fn part(z: &mut Zip, name: &str) -> Option<String> {
    let f = z.by_name(name).ok()?;
    if f.size() > LONGEST {
        return None;
    }
    let mut b = vec![];
    f.take(LONGEST).read_to_end(&mut b).ok()?;
    Some(crate::doc::decode(&b).0)
}

pub fn parse(text: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse(text).map_err(|e| format!("This file is damaged: {e}"))
}

/// What the ids in a part stand for: the target, and whether it is outside the file.
pub fn relations(z: &mut Zip, of: &str) -> HashMap<String, (String, bool)> {
    let (dir, name) = of.rsplit_once('/').unwrap_or(("", of));
    let Some(text) = part(z, &format!("{dir}/_rels/{name}.rels")) else { return HashMap::new() };
    let Ok(x) = parse(&text) else { return HashMap::new() };
    x.root_element()
        .children()
        .filter_map(|r| {
            let (id, to) = (attr(r, "Id")?, attr(r, "Target")?);
            let outside = attr(r, "TargetMode") == Some("External");
            Some((id.to_string(), (if outside { to.to_string() } else { join(dir, to) }, outside)))
        })
        .collect()
}

fn join(dir: &str, to: &str) -> String {
    if let Some(t) = to.strip_prefix('/') {
        return t.into();
    }
    let mut out: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for s in to.split('/') {
        match s {
            ".." => _ = out.pop(),
            "." | "" => {}
            s => out.push(s),
        }
    }
    out.join("/")
}

pub fn kid<'a>(n: Node<'a>, name: &str) -> Option<Node<'a>> {
    n.children().find(|c| c.tag_name().name() == name)
}

pub fn kids<'a>(n: Node<'a>, name: &'static str) -> impl Iterator<Item = Node<'a>> {
    n.children().filter(move |c| c.tag_name().name() == name)
}

pub fn attr<'a>(n: Node<'a>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

pub fn number(n: Node, name: &str) -> Option<f32> {
    attr(n, name)?.trim_end_matches("pt").parse().ok()
}

/// `<x val="…"/>` in `n`.
pub fn val<'a>(n: Node<'a>, name: &str) -> Option<&'a str> {
    attr(kid(n, name)?, "val")
}

/// A switch: there without a value means on.
pub fn on(n: Node, name: &str) -> Option<bool> {
    kid(n, name).map(|k| !matches!(attr(k, "val"), Some("0" | "false" | "off" | "none")))
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Six hexadecimal digits, so that nothing else from the file gets into a style.
pub fn hex(s: &str) -> Option<String> {
    let s = if s.len() == 8 { s.get(2..)? } else { s };
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{s}"))
}

pub fn font(s: &str) -> String {
    let s: String = s.chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).collect();
    let more = if s.contains("Times") || s.contains("Cambria") || s.contains("Garamond") { "'Times New Roman',serif" } else if s.contains("Courier") || s.contains("Consolas") { "Consolas,monospace" } else { "'Segoe UI',sans-serif" };
    format!("font-family:'{s}',{more};")
}

/// Only addresses a browser or mail program should get.
pub fn address(s: &str) -> Option<String> {
    ["http://", "https://", "mailto:"].iter().any(|p| s.to_lowercase().starts_with(p)).then(|| escape(s))
}

/// Styles that many elements share, each written once.
#[derive(Default)]
pub struct Styles {
    names: HashMap<String, usize>,
    pub css: String,
}

impl Styles {
    /// The class for a style, empty for none.
    pub fn class(&mut self, style: &str) -> String {
        if style.is_empty() {
            return String::new();
        }
        let n = self.names.len();
        let i = *self.names.entry(style.into()).or_insert(n);
        if i == n {
            let _ = write!(self.css, ".s{i}{{{style}}}");
        }
        format!("s{i}")
    }
}

#[cfg(test)]
pub fn sample(name: &str, parts: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    use std::io::Write;
    let d = std::env::temp_dir().join(format!("cs-office-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join(name);
    let mut z = zip::ZipWriter::new(File::create(&f).unwrap());
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    (f, d.join("out"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths() {
        assert!(is("A.DOCX") && is("b.xlsx") && !is("~$b.xlsx") && !is("a.doc") && is_foreign("a.doc") && !is("docx"));
        assert_eq!(join("word", "media/a.png"), "word/media/a.png");
        assert_eq!(join("word", "../x/a.png"), "x/a.png");
        assert_eq!(join("word", "/x/a.png"), "x/a.png");
        assert_eq!(hex("FF00AA11").as_deref(), Some("#00AA11"));
        assert_eq!(hex("red;}<"), None);
        assert_eq!(address("javascript:alert(1)"), None);
    }

    #[test]
    fn says_what_is_wrong() {
        let d = std::env::temp_dir().join(format!("cs-office-bad-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("a.docx");
        std::fs::write(&f, [0xd0, 0xcf, 0x11, 0xe0, 1, 2]).unwrap();
        assert!(make(&f, &d.join("o")).unwrap_err().contains("password"));
        std::fs::write(&f, "text").unwrap();
        assert!(make(&f, &d.join("o")).unwrap_err().contains("damaged"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
