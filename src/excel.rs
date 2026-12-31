//! Excel files as web pages: one for each sheet, and more for long sheets, so that only what is seen takes memory.

use crate::office::*;
use std::{collections::HashMap, fmt::Write as _, path::Path};

/// Rows on one page.
const ROWS: usize = 2000;
const COLUMNS: usize = 300;

/// The colours of the first Excel, which files still name by number.
const OLD: [u32; 56] = [
    0, 0xffffff, 0xff0000, 0xff00, 0xff, 0xffff00, 0xff00ff, 0xffff, 0x800000, 0x8000, 0x80, 0x808000, 0x800080, 0x8080, 0xc0c0c0, 0x808080, 0x9999ff, 0x993366, 0xffffcc, 0xccffff, 0x660066, 0xff8080, 0x66cc, 0xccccff, 0x80, 0xff00ff, 0xffff00, 0xffff, 0x800080, 0x800000,
    0x8080, 0xff, 0xccff, 0xccffff, 0xccffcc, 0xffff99, 0x99ccff, 0xff99cc, 0xcc99ff, 0xffcc99, 0x3366ff, 0x33cccc, 0x99cc00, 0xffcc00, 0xff9900, 0xff6600, 0x666699, 0x969696, 0x3366, 0x339966, 0x3300, 0x333300, 0x993300, 0x993366, 0x333399, 0x333333,
];

/// `BC12` as row and column, both from 0.
fn place(s: &str) -> Option<(usize, usize)> {
    let s = s.replace('$', "");
    let n = s.find(|c: char| c.is_ascii_digit())?;
    let col = s[..n].bytes().try_fold(0usize, |a, b| b.is_ascii_alphabetic().then(|| a * 26 + (b.to_ascii_uppercase() - b'A') as usize + 1)).filter(|c| (1..=16384).contains(c))?;
    Some((s[n..].parse::<usize>().ok()?.checked_sub(1)?, col - 1))
}

fn letters(mut c: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (c % 26) as u8) as char);
        if c < 26 {
            return s;
        }
        c = c / 26 - 1;
    }
}

/// Year, month, day of a day counted from 1970.
pub fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

fn general(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let size = v.abs().log10().floor();
    if !(-5.0..11.0).contains(&size) {
        let s = format!("{v:.5e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
        let e: i32 = e.parse().unwrap_or(0);
        return format!("{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let s = format!("{v:.*}", (9.0 - size).clamp(0.0, 14.0) as usize);
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').into() } else { s }
}

#[derive(Clone, PartialEq, Debug)]
enum Bit {
    Text(String),
    /// `0`, `#`, `?`, `.`, `,`
    Digit(char),
    Percent,
    Power(bool),
    /// Letters of a date, or hours and so on that go past a day in brackets.
    Date(char, usize, bool),
    Half,
    General,
}

fn bits(f: &str) -> Vec<Bit> {
    let c: Vec<char> = f.chars().collect();
    let mut out: Vec<Bit> = vec![];
    let mut i = 0;
    let add = |out: &mut Vec<Bit>, s: &str| match out.last_mut() {
        Some(Bit::Text(t)) => t.push_str(s),
        _ => out.push(Bit::Text(s.into())),
    };
    while i < c.len() {
        let ch = c[i];
        match ch {
            '"' => {
                let end = c[i + 1..].iter().position(|c| *c == '"').map_or(c.len(), |e| i + 1 + e);
                add(&mut out, &c[i + 1..end].iter().collect::<String>());
                i = end;
            }
            '\\' => {
                i += 1;
                if let Some(c) = c.get(i) {
                    add(&mut out, &c.to_string());
                }
            }
            '_' => {
                i += 1;
                add(&mut out, " ");
            }
            '*' => i += 1,
            '[' => {
                let end = c[i..].iter().position(|c| *c == ']').map_or(c.len(), |e| i + e);
                let inner: String = c[i + 1..end].iter().collect();
                let low = inner.to_lowercase();
                if let Some(s) = inner.strip_prefix('$') {
                    add(&mut out, s.split('-').next().unwrap_or(""));
                } else if !low.is_empty() && ["h", "m", "s"].iter().any(|u| low.chars().all(|c| u.starts_with(c))) {
                    out.push(Bit::Date(low.chars().next().unwrap_or('h'), low.len(), true));
                }
                i = end;
            }
            '0' | '#' | '?' | '.' | ',' => out.push(Bit::Digit(ch)),
            '%' => out.push(Bit::Percent),
            'E' | 'e' if matches!(c.get(i + 1), Some('+' | '-')) => {
                out.push(Bit::Power(c[i + 1] == '+'));
                i += 1;
            }
            'G' | 'g' if c[i..].iter().collect::<String>().to_lowercase().starts_with("general") => {
                out.push(Bit::General);
                i += 6;
            }
            'A' | 'a' if c[i..].iter().collect::<String>().to_uppercase().starts_with("AM/PM") => {
                out.push(Bit::Half);
                i += 4;
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let n = c[i..].iter().take_while(|x| x.eq_ignore_ascii_case(&ch)).count();
                out.push(Bit::Date(ch.to_ascii_lowercase(), n, false));
                i += n - 1;
            }
            c => add(&mut out, &c.to_string()),
        }
        i += 1;
    }
    out
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn date(v: f64, b: &[Bit], since_1904: bool) -> String {
    // Fractions of a second that the format shows.
    let after = |i: usize| b[i + 1..].iter().take_while(|x| matches!(x, Bit::Digit('0' | '.'))).count().saturating_sub(1);
    let parts = b.iter().enumerate().find(|(_, x)| matches!(x, Bit::Date('s', ..))).map_or(0, |(i, _)| after(i)).min(3) as i32;
    let unit = 10f64.powi(parts);
    let ticks = (v * 86400.0 * unit).round() as i64;
    let all = ticks.div_euclid(unit as i64);
    let (day, sec) = (all.div_euclid(86400), all.rem_euclid(86400));
    // Excel thinks that 1900 had a 29 February.
    let day = if since_1904 { day - 24107 } else if day < 60 { day - 25568 } else { day - 25569 };
    let (y, m, d) = civil(day);
    let half = b.contains(&Bit::Half);
    let (h, min, s) = (sec / 3600, sec / 60 % 60, sec % 60);
    let mut out = String::new();
    let near = |i: usize, back: bool| {
        let f = |x: &&Bit| matches!(x, Bit::Date(..));
        let n = if back { b[..i].iter().rev().find(f) } else { b[i + 1..].iter().find(f) };
        if let Some(Bit::Date(c, ..)) = n { *c } else { ' ' }
    };
    for (i, x) in b.iter().enumerate() {
        let two = |v: i64, n: usize| if n > 1 { format!("{v:02}") } else { v.to_string() };
        out += &match x {
            Bit::Text(t) => t.clone(),
            Bit::Half => if h < 12 { "AM" } else { "PM" }.into(),
            Bit::Date('h', _, true) => (all / 3600).to_string(),
            Bit::Date('m', n, true) => two(all / 60, *n),
            Bit::Date('s', n, true) => two(all, *n),
            Bit::Date('m', n, _) if *n < 3 && (near(i, true) == 'h' || near(i, false) == 's') => two(min, *n),
            Bit::Date('y', n, _) => if *n > 2 { format!("{y:04}") } else { format!("{:02}", y.rem_euclid(100)) },
            Bit::Date('m', n, _) => match n {
                1 | 2 => two(m as i64, *n),
                3 => MONTHS[m as usize - 1][..3].into(),
                5 => MONTHS[m as usize - 1][..1].into(),
                _ => MONTHS[m as usize - 1].into(),
            },
            Bit::Date('d', n, _) => match n {
                1 | 2 => two(d as i64, *n),
                3 => DAYS[(day + 4).rem_euclid(7) as usize][..3].into(),
                _ => DAYS[(day + 4).rem_euclid(7) as usize].into(),
            },
            Bit::Date('h', n, _) => two(if half { (h + 11) % 12 + 1 } else { h }, *n),
            Bit::Date(_, n, _) => {
                let mut t = two(s, *n);
                if parts > 0 {
                    let _ = write!(t, ".{:0w$}", ticks.rem_euclid(unit as i64), w = parts as usize);
                }
                t
            }
            Bit::Digit(c @ ('.' | ',')) if parts == 0 => c.to_string(),
            _ => String::new(),
        };
    }
    out
}

/// A number the way its format says. The second part is a colour the format names.
fn number_text(v: f64, format: &str, since_1904: bool) -> (String, Option<&'static str>) {
    let mut parts = vec![String::new()];
    let (mut quoted, mut skip) = (false, false);
    for c in format.chars() {
        if skip {
            skip = false;
        } else if c == '\\' && !quoted {
            skip = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if c == ';' && !quoted {
            parts.push(String::new());
            continue;
        }
        parts.last_mut().unwrap().push(c);
    }
    let i = if v < 0.0 && parts.len() > 1 { 1 } else if v == 0.0 && parts.len() > 2 { 2 } else { 0 };
    let f = &parts[i];
    let low = f.to_lowercase();
    let color = [("[red]", "#e00000"), ("[blue]", "#0000ff"), ("[green]", "#008000"), ("[black]", "#000"), ("[white]", "#fff"), ("[yellow]", "#b8a000"), ("[magenta]", "#c000c0"), ("[cyan]", "#008b8b")].iter().find(|c| low.contains(c.0)).map(|c| c.1);
    let b = bits(f);
    if b.iter().any(|x| matches!(x, Bit::Date(..) | Bit::Half)) {
        return (if v < 0.0 { "########".into() } else { date(v, &b, since_1904) }, color);
    }
    // The second format is for negative numbers and says itself how they are marked.
    let sign = if v < 0.0 && i == 0 { "-" } else { "" };
    let mut v = v.abs();
    let holders: Vec<usize> = b.iter().enumerate().filter(|(_, x)| matches!(x, Bit::Digit(c) if *c != ',')).map(|(i, _)| i).collect();
    let text = |x: &[Bit]| x.iter().map(|x| match x { Bit::Text(t) => t.clone(), Bit::Percent => "%".into(), _ => String::new() }).collect::<String>();
    if b.contains(&Bit::General) {
        let at = b.iter().position(|x| *x == Bit::General).unwrap_or(0);
        return (format!("{sign}{}{}{}", text(&b[..at]), general(v), text(&b[at + 1..])), color);
    }
    let (Some(&first), Some(&last)) = (holders.first(), holders.last()) else { return (format!("{sign}{}", text(&b)), color) };
    v *= 100f64.powi(b.iter().filter(|x| **x == Bit::Percent).count() as i32);
    let power = b.iter().position(|x| matches!(x, Bit::Power(_)));
    let end = power.unwrap_or(b.len());
    let dot = b[..end].iter().position(|x| *x == Bit::Digit('.')).unwrap_or(end);
    // Commas after the last digit divide by a thousand, those between digits group.
    let tail = b[..end].iter().rposition(|x| matches!(x, Bit::Digit('0' | '#' | '?'))).unwrap_or(first);
    let commas = |x: &[Bit]| x.iter().filter(|x| **x == Bit::Digit(',')).count();
    v /= 1000f64.powi(commas(&b[tail..end]) as i32);
    let group = first < dot && commas(&b[first..dot.min(tail)]) > 0;
    let count = |x: &[Bit], c: &[char]| x.iter().filter(|x| matches!(x, Bit::Digit(d) if c.contains(d))).count();
    let whole = count(&b[..dot], &['0']);
    let (most, least) = (count(&b[dot..end], &['0', '#', '?']), count(&b[dot..end], &['0']));
    let mut e = 0;
    if power.is_some() && v > 0.0 {
        e = v.log10().floor() as i32;
        if format!("{:.*}", most, v / 10f64.powi(e)).starts_with("10") {
            e += 1;
        }
        v /= 10f64.powi(e);
    }
    let s = format!("{v:.most$}");
    let (a, z) = s.split_once('.').unwrap_or((&s, ""));
    let mut z = z.to_string();
    while z.len() > least && z.ends_with('0') {
        z.pop();
    }
    let a = if a == "0" && whole == 0 && (dot < end) { "" } else { a };
    let mut a = format!("{}{a}", "0".repeat(whole.saturating_sub(a.len())));
    if group {
        let mut i = a.len();
        while i > 3 {
            i -= 3;
            a.insert(i, ',');
        }
    }
    let mut out = format!("{sign}{}{a}", text(&b[..first]));
    if dot < end && (!z.is_empty() || b[dot..].len() == 1) {
        out.push('.');
    }
    out += &z;
    if let Some(Bit::Power(plus)) = power.map(|p| &b[p]) {
        let w = count(&b[end..], &['0']);
        let _ = write!(out, "E{}{:0w$}", if e < 0 { "-" } else if *plus { "+" } else { "" }, e.abs());
    }
    out += &text(&b[last + 1..]);
    // Zero has no sign, whatever was rounded to it.
    if sign == "-" && !out.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        out.remove(0);
    }
    (out, color)
}

fn built_in(id: u32, day: &str) -> String {
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 | 6 => "$#,##0;($#,##0)",
        7 | 8 => "$#,##0.00;($#,##0.00)",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        14 => day,
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => return format!("{day} h:mm"),
        37 | 38 => "#,##0;(#,##0)",
        39 | 40 => "#,##0.00;(#,##0.00)",
        41 | 42 => "#,##0;-#,##0;\"-\"",
        43 | 44 => "#,##0.00;-#,##0.00;\"-\"",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        _ => "General",
    }
    .into()
}

/// How this computer writes a day.
fn short_date() -> String {
    let mut b = [0u16; 80];
    let n = unsafe { windows::Win32::Globalization::GetLocaleInfoEx(windows::core::PCWSTR::null(), windows::Win32::Globalization::LOCALE_SSHORTDATE, Some(&mut b)) };
    let s = String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize]).replace('\'', "\"");
    if s.is_empty() { "yyyy-mm-dd".into() } else { s }
}

#[derive(Default)]
struct Look {
    class: String,
    format: String,
    wraps: bool,
}

struct Book {
    shared: Vec<String>,
    looks: Vec<Look>,
    css: Styles,
    since_1904: bool,
}

fn color(n: Option<Node>, theme: &[u32]) -> Option<String> {
    let n = n?;
    if let Some(c) = attr(n, "rgb") {
        return hex(c);
    }
    let base = if let Some(i) = attr(n, "theme").and_then(|t| t.parse::<usize>().ok()) { *theme.get(i)? } else { OLD.get(attr(n, "indexed")?.parse::<usize>().ok().map(|i| if i < 8 { i } else { i - 8 })?).copied()? };
    let tint = attr(n, "tint").and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0).clamp(-1.0, 1.0);
    let one = |shift: u32| {
        let c = (base >> shift & 255) as f32;
        (if tint < 0.0 { c * (1.0 + tint) } else { c + (255.0 - c) * tint }).round() as u32
    };
    Some(format!("#{:06x}", one(16) << 16 | one(8) << 8 | one(0)))
}

/// The text of a cell or a shared one, without the readings above Japanese letters.
fn plain(n: Node) -> String {
    n.descendants().filter(|d| d.tag_name().name() == "t" && d.parent().is_none_or(|p| p.tag_name().name() != "rPh")).filter_map(|t| t.text()).collect()
}

impl Book {
    fn load_looks(&mut self, x: Node, theme: &[u32]) {
        let day = short_date();
        let formats: HashMap<u32, &str> = kid(x, "numFmts").into_iter().flat_map(|f| f.children()).filter_map(|f| Some((attr(f, "numFmtId")?.parse().ok()?, attr(f, "formatCode")?))).collect();
        let list = |name: &str| kid(x, name).into_iter().flat_map(|f| f.children()).filter(|c| c.is_element()).collect::<Vec<_>>();
        let (fonts, fills, borders) = (list("fonts"), list("fills"), list("borders"));
        for f in list("cellXfs") {
            let id = |k: &str| attr(f, k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let mut css = String::new();
            if let Some(f) = fonts.get(id("fontId")) {
                let decoration = [("u", "underline"), ("strike", "line-through")].iter().filter(|d| on(*f, d.0) == Some(true)).map(|d| d.1).collect::<Vec<_>>().join(" ");
                if on(*f, "b") == Some(true) {
                    css += "font-weight:bold;";
                }
                if on(*f, "i") == Some(true) {
                    css += "font-style:italic;";
                }
                if !decoration.is_empty() {
                    let _ = write!(css, "text-decoration:{decoration};");
                }
                if let Some(s) = val(*f, "sz").and_then(|s| s.parse::<f32>().ok()).filter(|s| *s != 11.0) {
                    let _ = write!(css, "font-size:{s}pt;");
                }
                if let Some(n) = val(*f, "name").filter(|n| *n != "Calibri" && *n != "Aptos Narrow") {
                    css += &font(n);
                }
                if let Some(c) = color(kid(*f, "color"), theme).filter(|c| c != "#000000") {
                    let _ = write!(css, "color:{c};");
                }
            }
            if let Some(p) = fills.get(id("fillId")).and_then(|f| kid(*f, "patternFill")).filter(|p| attr(*p, "patternType").is_some_and(|t| t != "none"))
                && let Some(c) = color(kid(p, "fgColor"), theme)
            {
                let _ = write!(css, "background:{c};");
            }
            if let Some(b) = borders.get(id("borderId")) {
                for s in ["left", "right", "top", "bottom"] {
                    let Some(n) = kid(*b, s) else { continue };
                    let kind = match attr(n, "style") {
                        None | Some("none") => continue,
                        Some("medium") => "2px solid",
                        Some("thick") => "3px solid",
                        Some("double") => "3px double",
                        Some("dotted" | "hair") => "1px dotted",
                        Some(k) if k.to_lowercase().contains("dash") => "1px dashed",
                        _ => "1px solid",
                    };
                    let _ = write!(css, "border-{s}:{kind} {};", color(kid(n, "color"), theme).unwrap_or("#000".into()));
                }
            }
            let a = kid(f, "alignment");
            match a.and_then(|a| attr(a, "horizontal")) {
                Some(h @ ("left" | "right" | "center" | "justify")) => _ = write!(css, "text-align:{h};"),
                Some("centerContinuous") => css += "text-align:center;",
                _ => {}
            }
            match a.and_then(|a| attr(a, "vertical")) {
                Some("center") => css += "vertical-align:middle;",
                Some("top") => css += "vertical-align:top;",
                _ => {}
            }
            if let Some(n) = a.and_then(|a| number(a, "indent")).filter(|n| *n > 0.0) {
                let _ = write!(css, "padding-left:{}px;", 3.0 + n * 9.0);
            }
            let wraps = a.and_then(|a| attr(a, "wrapText")).is_some_and(|w| w == "1" || w == "true");
            if wraps {
                css += "white-space:pre-wrap;";
            }
            let n = id("numFmtId") as u32;
            self.looks.push(Look { class: self.css.class(&css), format: formats.get(&n).map_or_else(|| built_in(n, &day), |f| f.to_string()), wraps });
        }
    }

    /// The pages of one sheet. Returns their count.
    fn sheet(&mut self, x: Node, name: &dyn Fn(usize) -> String, tabs: &str, to: &Path) -> Result<usize, String> {
        struct Cell<'a> {
            col: usize,
            look: usize,
            node: Node<'a>,
        }
        let mut hidden = std::collections::HashSet::new();
        let format = kid(x, "sheetFormatPr");
        let wide = |w: f32| (w * 7.0 + 5.0).round();
        let usual = format.and_then(|f| number(f, "defaultColWidth")).map_or(72.0, wide);
        let tall = format.and_then(|f| number(f, "defaultRowHeight")).unwrap_or(15.0);
        let mut widths: HashMap<usize, f32> = HashMap::new();
        for c in kid(x, "cols").into_iter().flat_map(|c| c.children()).filter(|c| c.is_element()) {
            let (a, b) = (number(c, "min").unwrap_or(1.0) as usize, number(c, "max").unwrap_or(1.0) as usize);
            for i in a.max(1) - 1..b.min(COLUMNS) {
                if attr(c, "hidden").is_some_and(|h| h == "1" || h == "true") {
                    hidden.insert(i);
                }
                if let Some(w) = number(c, "width") {
                    widths.insert(i, wide(w));
                }
            }
        }
        // Rows with something in them; what lies between is empty.
        let mut rows: Vec<(usize, Option<f32>, Vec<Cell>)> = vec![];
        let mut next = 0;
        for r in kid(x, "sheetData").into_iter().flat_map(|d| kids(d, "row")) {
            let at = attr(r, "r").and_then(|r| r.parse::<usize>().ok()).map_or(next, |r| r.max(1) - 1);
            next = at + 1;
            if attr(r, "hidden").is_some_and(|h| h == "1" || h == "true") {
                rows.push((at, Some(0.0), vec![]));
                continue;
            }
            let mut col = 0;
            let mut cells = vec![];
            for c in kids(r, "c") {
                col = attr(c, "r").and_then(place).map_or(col, |p| p.1);
                cells.push(Cell { col, look: attr(c, "s").and_then(|s| s.parse().ok()).unwrap_or(0), node: c });
                col += 1;
            }
            rows.push((at, number(r, "ht"), cells));
        }
        rows.sort_by_key(|r| r.0);
        let full = |c: &Cell| c.node.children().any(|k| matches!(k.tag_name().name(), "v" | "is" | "f"));
        while rows.last().is_some_and(|r| r.1 == Some(0.0) || !r.2.iter().any(|c| full(c) || self.looks.get(c.look).is_some_and(|l| !l.class.is_empty()))) {
            rows.pop();
        }
        let mut merges: Vec<[usize; 4]> = kid(x, "mergeCells").into_iter().flat_map(|m| m.children()).filter_map(|m| {
            let (a, b) = attr(m, "ref")?.split_once(':')?;
            let (a, b) = (place(a)?, place(b)?);
            Some([a.0, a.1, b.0, b.1.min(COLUMNS - 1)])
        }).filter(|m| m[1] <= m[3] && m[0] <= m[2]).collect();
        merges.sort();
        let links: HashMap<(usize, usize), String> = kid(x, "hyperlinks").into_iter().flat_map(|h| h.children()).filter_map(|h| Some((place(attr(h, "ref")?.split(':').next()?)?, address(attr(h, "address")?)?))).collect();
        let used = rows.iter().flat_map(|r| &r.2).filter(|c| full(c) || self.looks.get(c.look).is_some_and(|l| !l.class.is_empty())).map(|c| c.col + 1).max().unwrap_or(0);
        let cols = used.max(merges.iter().filter(|m| rows.last().is_some_and(|r| m[0] <= r.0)).map(|m| m[3] + 1).max().unwrap_or(0)).clamp(8, COLUMNS);
        let last = rows.last().map_or(0, |r| r.0 + 1);
        let shown: Vec<usize> = (0..cols).filter(|c| !hidden.contains(c)).collect();
        // Long stretches without anything are left out.
        let mut lines: Vec<(usize, Option<usize>)> = vec![];
        for (i, r) in rows.iter().enumerate() {
            let from = lines.last().map_or(0, |l| l.0 + 1);
            if r.0 - from.min(r.0) <= 50 {
                lines.extend((from..r.0).map(|n| (n, None)));
            }
            lines.push((r.0, Some(i)));
        }
        while lines.len() < 30 {
            lines.push((lines.last().map_or(0, |l| l.0 + 1), None));
        }
        let pages = lines.len().div_ceil(ROWS);
        let more = x.children().any(|c| matches!(c.tag_name().name(), "drawing" | "legacyDrawing" | "picture"));
        let total: f32 = shown.iter().map(|c| widths.get(c).copied().unwrap_or(usual)).sum::<f32>() + 52.0;
        for page in 0..pages {
            let part = &lines[page * ROWS..((page + 1) * ROWS).min(lines.len())];
            let mut h = String::with_capacity(part.len() * cols * 12);
            let _ = write!(h, "<table style='width:{total}px'><colgroup><col style='width:52px'>");
            for c in &shown {
                let _ = write!(h, "<col style='width:{}px'>", widths.get(c).copied().unwrap_or(usual));
            }
            h += "</colgroup><thead><tr><th></th>";
            for c in &shown {
                let _ = write!(h, "<th>{}</th>", letters(*c));
            }
            h += "</tr></thead>";
            let end = part.last().map_or(0, |l| l.0);
            for (row, at) in part {
                let (height, cells) = at.map_or((None, &[][..]), |i| (rows[i].1, &rows[i].2[..]));
                if height == Some(0.0) {
                    continue;
                }
                let _ = write!(h, "<tr style='height:{:.0}px'><th>{}</th>", height.unwrap_or(tall) / 0.75, row + 1);
                let across: Vec<&[usize; 4]> = merges[..merges.partition_point(|m| m[0] <= *row)].iter().filter(|m| m[2] >= *row).collect();
                let by: HashMap<usize, &Cell> = cells.iter().map(|c| (c.col, c)).collect();
                for (i, c) in shown.iter().enumerate() {
                    let merge = across.iter().find(|m| m[1] <= *c && *c <= m[3]);
                    let first = merge.is_some_and(|m| (m[0] == *row || *row == part[0].0) && shown[..i].last().is_none_or(|b| *b < m[1]));
                    if merge.is_some() && !first {
                        continue;
                    }
                    let cell = by.get(c);
                    let look = cell.and_then(|c| self.looks.get(c.look));
                    let mut class = look.map_or(String::new(), |l| l.class.clone());
                    let (text, kind, color) = cell.map(|c| self.value(c.node, look)).unwrap_or_default();
                    if !kind.is_empty() {
                        class = format!("{kind} {class}");
                    }
                    // Long text runs on over empty cells beside it.
                    let free = shown.get(i + 1).is_none_or(|n| by.get(n).is_none_or(|c| !full(c)));
                    if kind.is_empty() && !text.is_empty() && free && merge.is_none() && look.is_none_or(|l| !l.wraps) {
                        class += " o";
                    }
                    h += "<td";
                    if !class.trim().is_empty() {
                        let _ = write!(h, " class='{}'", class.trim());
                    }
                    if let Some(m) = merge {
                        let (w, d) = (shown.iter().filter(|c| m[1] <= **c && **c <= m[3]).count(), part.iter().filter(|l| l.0 >= *row && l.0 <= m[2].min(end) && l.1.is_none_or(|i| rows[i].1 != Some(0.0))).count());
                        let _ = write!(h, " colspan={w} rowspan={d}");
                    }
                    if let Some(c) = color {
                        let _ = write!(h, " style='color:{c}'");
                    }
                    if let Some(f) = cell.and_then(|c| kid(c.node, "f")).and_then(|f| f.text()) {
                        let _ = write!(h, " title='={}'", escape(f));
                    }
                    let text = escape(&text);
                    let _ = match links.get(&(*row, *c)) {
                        Some(a) => write!(h, "><a href='{a}' target=_blank>{text}</a></td>"),
                        None => write!(h, ">{text}</td>"),
                    };
                }
                h += "</tr>";
            }
            h += "</table>";
            let mut top = String::new();
            if pages > 1 {
                top += "<nav class=pages>Rows";
                for p in 0..pages {
                    let (a, b) = (lines[p * ROWS].0 + 1, lines[((p + 1) * ROWS).min(lines.len()) - 1].0 + 1);
                    let _ = write!(top, " <a href='{}'{}>{a}–{b}</a>", name(p), if p == page { " class=on" } else { "" });
                }
                top += "</nav>";
            }
            if more {
                top += "<p>This sheet also has pictures or charts, which only Excel can show.</p>";
            }
            if used > COLUMNS {
                let _ = write!(top, "<p>Only the first {COLUMNS} columns are shown.</p>");
            }
            if last == 0 {
                top += "<p>This sheet is empty.</p>";
            }
            let html = format!("<!DOCTYPE html><meta charset=utf-8><style>{PAGE}{}</style><main>{top}{h}</main>{tabs}", self.css.css);
            std::fs::write(to.join(name(page)), html).map_err(|e| e.to_string())?;
        }
        Ok(pages)
    }

    /// The text of a cell, its class, and a colour from the format.
    fn value(&self, c: Node, look: Option<&Look>) -> (String, &'static str, Option<&'static str>) {
        let v = kid(c, "v").and_then(|v| v.text()).unwrap_or("");
        match attr(c, "t") {
            Some("s") => (v.trim().parse::<usize>().ok().and_then(|i| self.shared.get(i)).cloned().unwrap_or_default(), "", None),
            Some("inlineStr") => (kid(c, "is").map(plain).unwrap_or_default(), "", None),
            Some("str") => (v.into(), "", None),
            Some("b") => (if v.trim() == "1" { "TRUE" } else { "FALSE" }.into(), "c", None),
            Some("e") => (v.into(), "c", None),
            _ => match v.trim().parse::<f64>() {
                Ok(n) => {
                    let (t, color) = number_text(n, look.map_or("General", |l| &l.format), self.since_1904);
                    (t, "n", color)
                }
                // Written by a program that did not work out the result.
                Err(_) => (kid(c, "f").and_then(|f| f.text()).map(|f| format!("={f}")).unwrap_or(v.into()), "", None),
            },
        }
    }
}

const PAGE: &str = "html,body{margin:0;height:100%;background:#fff;color:#000;font:11pt Calibri,'Segoe UI',sans-serif}body{display:flex;flex-direction:column}main{flex:1;overflow:auto}\
table{border-collapse:separate;border-spacing:0;table-layout:fixed}td{border-right:1px solid #e1e1e1;border-bottom:1px solid #e1e1e1;padding:0 3px;white-space:pre;overflow:hidden;vertical-align:bottom;line-height:1.2}\
th{position:sticky;background:#f3f3f3;color:#444;font-weight:normal;border-right:1px solid #cfcfcf;border-bottom:1px solid #cfcfcf;font-size:10pt;padding:1px 0}thead th{top:0;z-index:2}tr th:first-child{left:0;z-index:1}thead th:first-child{z-index:3}\
.n{text-align:right}.c{text-align:center}.o{overflow:visible}nav{display:flex;flex-wrap:wrap;gap:4px;padding:5px 8px;background:#f3f3f3;font:10pt 'Segoe UI',sans-serif;align-items:center}nav a{padding:3px 12px;border-radius:4px;color:#222;text-decoration:none}nav a:hover{background:#ddd}nav a.on{background:#107c41;color:#fff}\
nav.tabs{border-top:1px solid #cfcfcf;max-height:30vh;overflow:auto}nav.pages{position:sticky;left:0}p{margin:0;padding:6px 10px;background:#fff8dc;font:10pt 'Segoe UI',sans-serif;position:sticky;left:0}";

pub fn make(z: &mut Zip, to: &Path) -> Result<(), String> {
    let text = part(z, "xl/workbook.xml").ok_or("This file has no sheets that can be read")?;
    let x = parse(&text)?;
    let links = relations(z, "xl/workbook.xml");
    let other = |z: &mut Zip, end: &str| links.values().find(|l| l.0.ends_with(end)).map(|l| l.0.clone()).and_then(|n| part(z, &n)).unwrap_or_default();
    let (shared, styles, theme) = (other(z, "sharedStrings.xml"), other(z, "styles.xml"), other(z, "theme1.xml"));
    let mut book = Book { shared: vec![], looks: vec![], css: Styles::default(), since_1904: kid(x.root_element(), "workbookPr").and_then(|p| attr(p, "date1904")).is_some_and(|d| d == "1" || d == "true") };
    if let Ok(s) = parse(&shared) {
        book.shared = kids(s.root_element(), "si").map(plain).collect();
    }
    let mut colors = vec![0xffffff, 0, 0xe7e6e6, 0x44546a, 0x4472c4, 0xed7d31, 0xa5a5a5, 0xffc000, 0x5b9bd5, 0x70ad47, 0x563c1, 0x954f72];
    if let Ok(t) = parse(&theme)
        && let Some(s) = t.descendants().find(|d| d.tag_name().name() == "clrScheme")
    {
        for (i, name) in ["lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"].iter().enumerate() {
            let c = kid(s, name).and_then(|c| c.first_element_child()).and_then(|c| attr(c, "lastClr").or(attr(c, "val")));
            if let Some(c) = c.and_then(|c| u32::from_str_radix(c, 16).ok()) {
                colors[i] = c;
            }
        }
    }
    if let Ok(s) = parse(&styles) {
        book.load_looks(s.root_element(), &colors);
    }
    let sheets: Vec<(String, String)> = kid(x.root_element(), "sheets").into_iter().flat_map(|s| kids(s, "sheet")).filter(|s| attr(*s, "state").is_none_or(|s| s == "visible")).filter_map(|s| Some((attr(s, "name")?.to_string(), links.get(attr(s, "id")?)?.0.clone()))).collect();
    if sheets.is_empty() {
        return Err("This file has no sheets".into());
    }
    let name = |sheet: usize, page: usize| if sheet == 0 && page == 0 { "index.html".to_string() } else { format!("s{sheet}-{page}.html") };
    for (i, (_, file)) in sheets.iter().enumerate() {
        let tabs: String = sheets.iter().enumerate().map(|(n, s)| format!("<a href='{}'{}>{}</a>", name(n, 0), if n == i { " class=on" } else { "" }, escape(&s.0))).collect();
        let tabs = format!("<nav class=tabs>{tabs}</nav>");
        let write = |why: &str| std::fs::write(to.join(name(i, 0)), format!("<!DOCTYPE html><meta charset=utf-8><style>{PAGE}</style><main><p>{}</p></main>{tabs}", escape(why))).map_err(|e| e.to_string());
        let Some(text) = part(z, file) else {
            write("This sheet is too large to show, or can't be read.")?;
            continue;
        };
        match parse(&text) {
            Ok(x) if x.root_element().tag_name().name() == "worksheet" => {
                book.sheet(x.root_element(), &|p| name(i, p), &tabs, to)?;
            }
            Ok(_) => write("This sheet is a chart, which only Excel can show.")?,
            Err(e) => write(&e)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        assert_eq!(place("$BC$12"), Some((11, 54)));
        assert_eq!((letters(0), letters(25), letters(26), letters(54), letters(702)), ("A".into(), "Z".into(), "AA".into(), "BC".into(), "AAA".into()));
        assert_eq!(place("12"), None);
    }

    #[test]
    fn numbers_like_excel() {
        for (v, f, want) in [
            (0.1 + 0.2, "General", "0.3"),
            (1234567.891, "General", "1234567.891"),
            (1e12, "General", "1E+12"),
            (-5.0, "General", "-5"),
            (1234567.891, "#,##0.00", "1,234,567.89"),
            (0.5, "#.##", ".5"),
            (-1234.5, "#,##0.00;(#,##0.00)", "(1,234.50)"),
            (0.256, "0.0%", "25.6%"),
            (1500000.0, "#,##0 \"₫\"", "1,500,000 ₫"),
            (1500000.0, "[$₫-42A]#,##0", "₫1,500,000"),
            (1500000.0, "0.0,,\"M\"", "1.5M"),
            (7.0, "000", "007"),
            (12345.0, "0.00E+00", "1.23E+04"),
            (-0.001, "0.00", "0.00"),
            (0.0, "0;-0;\"none\"", "none"),
            (45000.0, "dd/mm/yyyy", "15/03/2023"),
            (45000.75, "d-mmm-yy h:mm AM/PM", "15-Mar-23 6:00 PM"),
            (45000.0, "dddd, mmmm d", "Wednesday, March 15"),
            (1.5, "[h]:mm:ss", "36:00:00"),
            (0.5 + 1.5 / 86400.0, "mm:ss.0", "00:01.5"),
            (1.0, "yyyy-mm-dd", "1900-01-01"),
            (61.0, "yyyy-mm-dd", "1900-03-01"),
        ] {
            assert_eq!(number_text(v, f, false).0, want, "{v} as {f}");
        }
        assert_eq!(number_text(-1.0, "0;[Red]-0", false), ("-1".into(), Some("#e00000")));
    }

    #[test]
    fn a_sheet() {
        let rels = "<R><r Id='a' Target='worksheets/one.xml'/><r Id='b' Target='worksheets/two.xml'/><r Id='s' Target='sharedStrings.xml'/></R>";
        let book = "<w xmlns:r='r'><sheets><sheet name='A&amp;B' r:id='a'/><sheet name='Two' r:id='b'/></sheets></w>";
        let one = "<worksheet><cols><col min='2' max='2' width='20'/></cols><sheetData><row r='1'><c r='A1' t='s'><v>1</v></c><c r='C1'><f>1+1</f><v>2</v></c></row><row r='3'><c r='B3' t='inlineStr'><is><t>&lt;b></t></is></c></row></sheetData><mergeCells><mergeCell ref='A1:B2'/></mergeCells></worksheet>";
        let two = format!("<worksheet><sheetData>{}</sheetData></worksheet>", (1..=4500).map(|i| format!("<row r='{i}'><c r='A{i}'><v>{i}</v></c></row>")).collect::<String>());
        let (f, out) = sample("a.xlsx", &[("xl/workbook.xml", book), ("xl/_rels/workbook.xml.rels", rels), ("xl/sharedStrings.xml", "<sst><si><t>x</t></si><si><r><t>He</t></r><r><t>llo</t></r></si></sst>"), ("xl/worksheets/one.xml", one), ("xl/worksheets/two.xml", &two)]);
        crate::office::make(&f, &out).unwrap();
        let read = |n: &str| std::fs::read_to_string(out.join(n)).unwrap();
        let h = read("index.html");
        assert!(h.contains(" colspan=2 rowspan=2>Hello</td>") && h.contains("title='=1+1'>2</td>") && h.contains("&lt;b&gt;") && h.contains("A&amp;B</a>"), "{h}");
        assert!(read("s1-0.html").contains(">2000</td>") && read("s1-2.html").contains(">4500</td>") && !out.join("s1-3.html").exists());
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }
}
