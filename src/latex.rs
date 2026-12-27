//! LaTeX with the TeX distribution on this computer: builds with latexmk.

use crate::bg;
use std::path::{Path, PathBuf};

/// The value of a `% !TEX key = value` line at the top of a file.
fn magic(text: &str, key: &str) -> Option<String> {
    text.lines().take(20).find_map(|l| {
        let l = l.trim_start().strip_prefix('%')?.trim_start();
        let (k, v) = l.get(..4).filter(|x| x.eq_ignore_ascii_case("!tex")).map(|_| &l[4..])?.split_once('=')?;
        k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_string())
    })
}

/// The document a file belongs to: itself, or the one that includes it.
pub fn root(path: &Path, stop: &Path) -> PathBuf {
    let read = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let text = read(path);
    let dir = path.parent().unwrap_or(path);
    if let Some(r) = magic(&text, "root").map(|r| dir.join(r)).filter(|p| p.is_file()) {
        return std::path::absolute(&r).unwrap_or(r);
    }
    if text.contains("\\documentclass") {
        return path.into();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    for d in dir.ancestors().take_while(|d| d.starts_with(stop)).take(4) {
        let mut all: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "tex")).collect();
        all.sort();
        let all: Vec<(PathBuf, String)> = all.into_iter().take(50).map(|p| (p.clone(), read(&p))).filter(|x| x.1.contains("\\documentclass")).collect();
        let found = all.iter().find(|x| x.1.contains(&format!("{stem}}}")) || x.1.contains(&format!("{stem}.tex}}"))).or(all.first());
        if let Some((p, _)) = found {
            return p.clone();
        }
    }
    path.into()
}

/// The sections of a document: the line of each heading, and the line after its last one.
pub fn sections<S: AsRef<str>>(lines: impl Iterator<Item = S>) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = vec![];
    let (mut open, mut verbatim, mut count) = (false, false, 0);
    for (n, l) in lines.enumerate() {
        count = n + 1;
        let l = l.as_ref().trim_start();
        // `\sectionmark` and the like are something else.
        let is = |name: &str| l.strip_prefix(name).is_some_and(|r| r.strip_prefix('*').unwrap_or(r).trim_start().starts_with(['{', '[']));
        let has = |what: &str| ["verbatim", "lstlisting", "minted", "comment"].iter().any(|e| l.contains(&format!("\\{what}{{{e}")));
        verbatim = (verbatim || has("begin")) && !has("end");
        if verbatim {
            continue;
        }
        let start = is("\\section");
        if open && (start || is("\\chapter") || is("\\part") || l.starts_with("\\end{document}")) {
            all.last_mut().unwrap().1 = n;
            open = false;
        }
        if start {
            all.push((n, n + 1));
            open = true;
        }
    }
    if open {
        all.last_mut().unwrap().1 = count;
    }
    all
}

/// The command that makes the PDF of a document.
pub fn command(doc: &Path) -> Result<String, String> {
    if bg::which("latexmk").is_none() {
        return Err("latexmk was not found. Install TeX Live or MiKTeX".into());
    }
    let text = std::fs::read(doc).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let name = doc.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if name.contains('"') || name.contains('%') {
        return Err(format!("LaTeX can't work with the file name {name}"));
    }
    Ok(format!("latexmk {} -interaction=nonstopmode -halt-on-error -file-line-error -synctex=1 \"{name}\"", engine(&text)))
}

/// File, line and message of the errors in a document's log.
pub fn errors(doc: &Path) -> Vec<(PathBuf, usize, String)> {
    let text = std::fs::read(doc.with_extension("log")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    parse(&text, doc.parent().unwrap_or(doc))
}

fn parse(log: &str, dir: &Path) -> Vec<(PathBuf, usize, String)> {
    let one = |l: &str| {
        // ./parts/one.tex:12: Undefined control sequence.
        let (at, ext) = [".tex:", ".sty:", ".cls:", ".bib:"].iter().find_map(|e| Some((l.find(e)?, e.len() - 1)))?;
        let (line, message) = l[at + ext + 1..].split_once(": ")?;
        let file = dir.join(l[..at + ext].trim_start_matches("./"));
        Some((file, line.parse().ok()?, message.trim().to_string()))
    };
    log.lines().filter_map(one).collect()
}

fn engine(text: &str) -> &'static str {
    let set = magic(text, "program").or(magic(text, "TS-program")).unwrap_or_default().to_lowercase();
    let own = |w: &str| text.lines().any(|l| !l.trim_start().starts_with('%') && l.contains(w));
    if set.contains("lua") {
        "-lualatex"
    } else if set.contains("xe") || set.is_empty() && (own("{fontspec}") || own("{polyglossia}") || own("{xeCJK}")) {
        "-xelatex"
    } else {
        "-pdf"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_of_sections() {
        let t = "\\titleformat{\\section}\n\\begin{document}\n\\section{A}\na\n% \\section{no}\n\\begin{verbatim}\n\\section{no}\n\\end{verbatim}\\begin{minted}{c}x\\end{minted}\n  \\section*{B}\n\\subsection{b}\n\\chapter{C}\nc\n\\section[s]{D}\n\\sectionmark{x}\n\\end{document}\n";
        assert_eq!(sections(t.lines()), [(2, 8), (8, 10), (12, 14)]);
        assert_eq!(sections("\\section{A}\nlast".lines()), [(0, 2)]);
        assert!(sections("".lines()).is_empty());
    }

    #[test]
    fn documents() {
        assert_eq!(magic("% !TEX root = ../main.tex\n", "root").as_deref(), Some("../main.tex"));
        assert_eq!(engine("%!TeX program = xelatex\n"), "-xelatex");
        assert_eq!(engine("% \\usepackage{fontspec}\n\\usepackage[utf8]{vietnam}"), "-pdf");
        assert_eq!(engine("\\usepackage{fontspec}"), "-xelatex");
        let e = parse("(./a.tex\n./parts/one.tex:12: Undefined control sequence.\nl.12 \\foo\n", Path::new("C:/d"));
        assert_eq!(e, [(PathBuf::from("C:/d/parts/one.tex"), 12, "Undefined control sequence.".to_string())]);
        let d = std::env::temp_dir().join(format!("code-studio-tex-{}", std::process::id()));
        std::fs::create_dir_all(d.join("parts")).unwrap();
        std::fs::write(d.join("other.tex"), "\\documentclass{a}").unwrap();
        std::fs::write(d.join("thesis.tex"), "\\documentclass{a}\\input{parts/one}").unwrap();
        std::fs::write(d.join("parts/one.tex"), "Hello").unwrap();
        assert_eq!(root(&d.join("parts/one.tex"), &d), d.join("thesis.tex"));
        assert_eq!(root(&d.join("other.tex"), &d), d.join("other.tex"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
