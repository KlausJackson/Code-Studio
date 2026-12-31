//! Word documents as a web page: text and its looks, lists, tables, pictures, formulas and footnotes.

use crate::office::*;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    path::Path,
};

/// How letters look.
#[derive(Clone, Default)]
struct Run {
    bold: Option<bool>,
    italic: Option<bool>,
    under: Option<bool>,
    strike: Option<bool>,
    caps: Option<bool>,
    small: Option<bool>,
    hidden: Option<bool>,
    color: Option<String>,
    back: Option<String>,
    font: Option<String>,
    /// In half points.
    size: Option<f32>,
    /// Above or below the line.
    place: Option<String>,
}

/// How a paragraph looks. Lengths are in twentieths of a point.
#[derive(Clone, Default)]
struct Par {
    align: Option<String>,
    left: Option<f32>,
    right: Option<f32>,
    first: Option<f32>,
    before: Option<f32>,
    after: Option<f32>,
    line: Option<String>,
    list: Option<String>,
    level: Option<usize>,
    outline: Option<usize>,
    back: Option<String>,
    border: Option<String>,
    new_page: Option<bool>,
    /// No space between paragraphs of the same style.
    tight: Option<bool>,
    /// It has a tab at the right end: with dots before it?
    end_tab: Option<bool>,
}

macro_rules! over {
    ($a:expr, $b:expr, $($f:ident)*) => { $(if $b.$f.is_some() { $a.$f = $b.$f.clone(); })* };
}

impl Run {
    fn put(&mut self, o: &Run) {
        over!(self, o, bold italic under strike caps small hidden color back font size place);
    }

    fn css(&self) -> String {
        let mut s = String::new();
        let yes = |b: Option<bool>| b == Some(true);
        if yes(self.bold) {
            s += "font-weight:bold;";
        }
        if yes(self.italic) {
            s += "font-style:italic;";
        }
        if yes(self.under) || yes(self.strike) {
            let _ = write!(s, "text-decoration:{}{};", if yes(self.under) { "underline " } else { "" }, if yes(self.strike) { "line-through" } else { "" });
        }
        if yes(self.caps) {
            s += "text-transform:uppercase;";
        }
        if yes(self.small) {
            s += "font-variant:small-caps;";
        }
        if let Some(c) = &self.color {
            let _ = write!(s, "color:{c};");
        }
        if let Some(c) = &self.back {
            let _ = write!(s, "background:{c};");
        }
        if let Some(f) = &self.font {
            s += &font(f);
        }
        if let Some(n) = self.size {
            let _ = write!(s, "font-size:{}pt;", n / 2.0 * if self.place.is_some() { 0.7 } else { 1.0 });
        }
        match self.place.as_deref() {
            Some("superscript") => s += "vertical-align:super;line-height:0;",
            Some("subscript") => s += "vertical-align:sub;line-height:0;",
            _ => {}
        }
        s
    }
}

impl Par {
    fn put(&mut self, o: &Par) {
        over!(self, o, align left right first before after line list level outline back border new_page tight end_tab);
    }

    fn css(&self) -> String {
        let mut s = String::new();
        let align = match self.align.as_deref() {
            Some("center") => "center",
            Some("right" | "end") => "right",
            Some("both" | "distribute") => "justify",
            _ => "",
        };
        if !align.is_empty() {
            let _ = write!(s, "text-align:{align};");
        }
        for (name, v) in [("margin-left", self.left), ("margin-right", self.right), ("text-indent", self.first), ("margin-top", self.before), ("margin-bottom", self.after)] {
            if let Some(v) = v.filter(|v| *v != 0.0) {
                let _ = write!(s, "{name}:{}pt;", v / 20.0);
            }
        }
        if let Some(l) = &self.line {
            s += l;
        }
        if let Some(c) = &self.back {
            let _ = write!(s, "background:{c};");
        }
        if let Some(b) = &self.border {
            s += b;
        }
        s
    }
}

fn run_look(n: Option<Node>, fonts: &[String; 2]) -> Run {
    let Some(n) = n else { return Run::default() };
    let color = |c: Option<&str>| c.and_then(hex);
    let names = kid(n, "rFonts");
    let theme = names.and_then(|f| attr(f, "asciiTheme")).map(|t| fonts[!t.starts_with("major") as usize].clone()).filter(|f| !f.is_empty());
    let marker = val(n, "highlight").filter(|h| h.bytes().all(|b| b.is_ascii_alphabetic()) && *h != "none").map(|h| h.to_lowercase());
    Run {
        bold: on(n, "b"),
        italic: on(n, "i"),
        under: on(n, "u"),
        strike: on(n, "strike").or(on(n, "dstrike")),
        caps: on(n, "caps"),
        small: on(n, "smallCaps"),
        hidden: on(n, "vanish"),
        color: val(n, "color").and_then(|c| if c == "auto" { Some("inherit".into()) } else { hex(c) }),
        back: marker.or(color(kid(n, "shd").and_then(|s| attr(s, "fill")))),
        font: theme.or(names.and_then(|f| attr(f, "ascii").or(attr(f, "hAnsi"))).map(Into::into)),
        size: kid(n, "sz").and_then(|s| number(s, "val")),
        place: val(n, "vertAlign").map(Into::into),
    }
}

/// The CSS for one side of a border.
fn side(b: Node) -> Option<String> {
    let kind = attr(b, "val")?;
    if matches!(kind, "nil" | "none") {
        return Some("none".into());
    }
    let w = (number(b, "sz").unwrap_or(4.0) / 8.0).clamp(0.5, 6.0);
    let kind = match kind {
        "double" => "double",
        "dotted" => "dotted",
        k if k.contains("dash") || k.contains("Dash") => "dashed",
        _ => "solid",
    };
    let w = if kind == "double" { w.max(2.25) } else { w };
    Some(format!("{w}pt {kind} {}", attr(b, "color").and_then(hex).unwrap_or("#000".into())))
}

fn par_look(n: Option<Node>) -> Par {
    let Some(n) = n else { return Par::default() };
    let (ind, gap) = (kid(n, "ind"), kid(n, "spacing"));
    let ind = |a: &str, b: &str| ind.and_then(|i| number(i, a).or(number(i, b)));
    let line = gap.and_then(|g| {
        let l = number(g, "line")?;
        Some(match attr(g, "lineRule") {
            Some("exact") => format!("line-height:{}pt;", l / 20.0),
            Some("atLeast") => String::new(),
            _ => format!("line-height:{:.3};", l / 240.0 * 1.18),
        })
    });
    let list = kid(n, "numPr");
    let mut border = String::new();
    if let Some(b) = kid(n, "pBdr") {
        for s in ["top", "bottom", "left", "right"] {
            if let Some(c) = kid(b, s).and_then(side) {
                let _ = write!(border, "border-{s}:{c};padding-{s}:{}pt;", kid(b, s).and_then(|b| number(b, "space")).unwrap_or(1.0));
            }
        }
    }
    Par {
        align: val(n, "jc").map(Into::into),
        left: ind("left", "start"),
        right: ind("right", "end"),
        first: ind("hanging", "hanging").map(|h| -h).or(ind("firstLine", "firstLine")),
        before: gap.and_then(|g| number(g, "before")),
        after: gap.and_then(|g| number(g, "after")),
        line,
        list: list.and_then(|l| val(l, "numId")).map(Into::into),
        level: list.and_then(|l| val(l, "ilvl")).and_then(|v| v.parse().ok()),
        outline: val(n, "outlineLvl").and_then(|v| v.parse().ok()),
        back: kid(n, "shd").and_then(|s| attr(s, "fill")).and_then(hex),
        border: (!border.is_empty()).then_some(border),
        new_page: on(n, "pageBreakBefore"),
        tight: on(n, "contextualSpacing"),
        end_tab: kid(n, "tabs").and_then(|t| kids(t, "tab").filter(|t| attr(*t, "val") != Some("clear")).last()).filter(|t| matches!(attr(*t, "val"), Some("right" | "end")) || attr(*t, "leader").is_some_and(|l| l != "none")).map(|t| attr(t, "leader").is_some_and(|l| l != "none")),
    }
}

#[derive(Clone, Default)]
struct Table {
    borders: HashMap<String, String>,
    first: (Option<String>, Run),
    band: Option<String>,
}

#[derive(Clone, Default)]
struct Style {
    base: Option<String>,
    name: String,
    par: Par,
    run: Run,
    table: Table,
}

struct Level {
    format: String,
    text: String,
    start: u32,
    par: Par,
    run: Run,
}

/// A list: its levels, and what counts together with it.
struct List {
    levels: Vec<Level>,
    counter: String,
}

fn borders(n: Option<Node>) -> HashMap<String, String> {
    n.into_iter()
        .flat_map(|n| n.children())
        .filter_map(|b| {
            let name = match b.tag_name().name() {
                "start" => "left",
                "end" => "right",
                n => n,
            };
            Some((name.to_string(), side(b)?))
        })
        .collect()
}

struct Word<'a> {
    zip: &'a mut Zip,
    out: &'a Path,
    links: HashMap<String, (String, bool)>,
    styles: HashMap<String, Style>,
    usual: String,
    lists: HashMap<String, List>,
    counts: HashMap<String, Vec<u32>>,
    css: Styles,
    html: String,
    /// Text boxes, which come after the paragraph they hang on.
    boxes: Vec<String>,
    notes: Vec<(char, String)>,
    saved: HashMap<String, Option<String>>,
    /// End and class of the last piece of text, to add to it.
    last: (usize, String),
    tabs_left: usize,
    end_open: bool,
    fonts: [String; 2],
    /// The last tab of this paragraph leads to its right end.
    to_end: bool,
    depth: usize,
    style_before: String,
}

/// Letters of the old symbol fonts.
fn symbol(c: char) -> char {
    match c as u32 {
        0xf0b7 | 0xb7 => '•',
        0xf0a7 | 0xf06e => '▪',
        0xf0d8 => '➢',
        0xf0fc => '✓',
        0xf0fe | 0xf052 => '☑',
        0xf0a8 | 0xf06f | 0xf071 => '☐',
        0xf0e0 => '→',
        0xf0ae => '→',
        0xf076 => '❖',
        0xf02d => '−',
        0xf06d => '○',
        0xf000..=0xf0ff => char::from_u32(c as u32 - 0xf000).filter(|c| c.is_ascii_graphic()).unwrap_or('•'),
        _ => c,
    }
}

fn counted(n: u32, format: &str) -> String {
    let letters = |a: u8| {
        let i = n.max(1) - 1;
        std::iter::repeat_n((a + (i % 26) as u8) as char, (i / 26) as usize % 20 + 1).collect::<String>()
    };
    match format {
        "none" => String::new(),
        "upperLetter" => letters(b'A'),
        "lowerLetter" => letters(b'a'),
        "upperRoman" | "lowerRoman" => {
            let (mut n, mut s) = (n.min(3999), String::new());
            for (v, t) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
                while n >= v {
                    n -= v;
                    s += t;
                }
            }
            if format == "upperRoman" { s.to_uppercase() } else { s }
        }
        "decimalZero" => format!("{n:02}"),
        _ => n.to_string(),
    }
}

/// All text boxes and pictures are in what newer programs read, or else in what older ones do.
fn choice(n: Node) -> Option<Node> {
    kid(n, "Choice").or(kid(n, "Fallback"))
}

impl Word<'_> {
    /// A style with everything it stands on.
    fn style(&self, id: &str) -> Style {
        let mut chain = vec![];
        let mut at = Some(id.to_string());
        while let Some(s) = at.and_then(|i| self.styles.get(&i)) {
            chain.push(s);
            if chain.len() > 20 {
                break;
            }
            at = s.base.clone();
        }
        let mut out = Style { name: chain.first().map(|s| s.name.clone()).unwrap_or_default(), ..Default::default() };
        for s in chain.into_iter().rev() {
            out.par.put(&s.par);
            out.run.put(&s.run);
            out.table.borders.extend(s.table.borders.clone());
            over!(out.table, s.table, band);
            if s.table.first.0.is_some() {
                out.table.first.0 = s.table.first.0.clone();
            }
            out.table.first.1.put(&s.table.first.1);
        }
        out
    }

    fn load_styles(&mut self, x: Node) {
        for s in kids(x, "style") {
            let Some(id) = attr(s, "styleId") else { continue };
            if attr(s, "type") == Some("paragraph") && matches!(attr(s, "default"), Some("1" | "true")) {
                self.usual = id.into();
            }
            let mut table = Table { borders: borders(kid(s, "tblPr").and_then(|t| kid(t, "tblBorders"))), ..Default::default() };
            for c in kids(s, "tblStylePr") {
                let fill = kid(c, "tcPr").and_then(|t| kid(t, "shd")).and_then(|s| attr(s, "fill")).and_then(hex);
                match attr(c, "type") {
                    Some("firstRow") => table.first = (fill, run_look(kid(c, "rPr"), &self.fonts)),
                    Some("band1Horz") => table.band = fill,
                    _ => {}
                }
            }
            let one = Style { base: val(s, "basedOn").map(Into::into), name: val(s, "name").unwrap_or("").to_lowercase(), par: par_look(kid(s, "pPr")), run: run_look(kid(s, "rPr"), &self.fonts), table };
            self.styles.insert(id.into(), one);
        }
    }

    fn load_lists(&mut self, x: Node) {
        let level = |l: Node| Level {
            format: val(l, "numFmt").unwrap_or("decimal").into(),
            text: val(l, "lvlText").unwrap_or("").into(),
            start: val(l, "start").and_then(|s| s.parse().ok()).unwrap_or(1),
            par: par_look(kid(l, "pPr")),
            run: run_look(kid(l, "rPr"), &self.fonts),
        };
        let abstracts: HashMap<&str, Node> = kids(x, "abstractNum").filter_map(|a| Some((attr(a, "abstractNumId")?, a))).collect();
        for n in kids(x, "num") {
            let (Some(id), Some(of)) = (attr(n, "numId"), val(n, "abstractNumId")) else { continue };
            let Some(a) = abstracts.get(of) else { continue };
            let mut levels: Vec<Level> = kids(*a, "lvl").map(level).collect();
            let mut own = false;
            for o in kids(n, "lvlOverride") {
                let i: usize = attr(o, "ilvl").and_then(|i| i.parse().ok()).unwrap_or(0);
                let Some(l) = levels.get_mut(i) else { continue };
                if let Some(new) = kid(o, "lvl") {
                    *l = level(new);
                }
                if let Some(s) = val(o, "startOverride").and_then(|s| s.parse().ok()) {
                    (l.start, own) = (s, true);
                }
            }
            self.lists.insert(id.into(), List { levels, counter: if own { format!("n{id}") } else { format!("a{of}") } });
        }
    }

    /// The number or sign before a paragraph of a list.
    fn label(&mut self, list: &str, level: usize) -> Option<(String, Run)> {
        let l = self.lists.get(list)?;
        let lv = l.levels.get(level)?;
        let counts = self.counts.entry(l.counter.clone()).or_default();
        while counts.len() <= level {
            // Levels above that were not used yet count as used once.
            let i = counts.len();
            counts.push(l.levels.get(i).map_or(1, |l| l.start) - (i == level && l.levels[i].start > 0) as u32);
        }
        counts.truncate(level + 1);
        counts[level] += 1;
        if lv.format == "bullet" {
            return Some((lv.text.chars().map(|c| if c == 'o' { '○' } else { symbol(c) }).collect(), Run { color: lv.run.color.clone(), ..Default::default() }));
        }
        let mut s = lv.text.clone();
        for (i, c) in counts.iter().enumerate() {
            s = s.replace(&format!("%{}", i + 1), &counted(*c, &l.levels[i].format));
        }
        Some((s, lv.run.clone()))
    }

    fn text(&mut self, s: &str, look: &Run) {
        if s.is_empty() || look.hidden == Some(true) {
            return;
        }
        let class = self.css.class(&look.css());
        if self.last == (self.html.len(), class.clone()) && self.html.ends_with("</span>") {
            self.html.truncate(self.html.len() - 7);
        } else {
            let _ = write!(self.html, "<span class='{class}'>");
        }
        self.html += &escape(s);
        self.html += "</span>";
        self.last = (self.html.len(), class);
    }

    fn close_end(&mut self) {
        if std::mem::take(&mut self.end_open) {
            self.html += "</span>";
        }
    }

    /// Puts a picture of the document into the folder and returns its address.
    fn picture(&mut self, id: &str) -> Option<String> {
        let (name, outside) = self.links.get(id)?.clone();
        if outside {
            return None;
        }
        if let Some(s) = self.saved.get(&name) {
            return s.clone();
        }
        let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
        let mut to = None;
        if ["png", "jpg", "jpeg", "gif", "bmp", "svg", "webp", "ico"].contains(&ext.as_str()) {
            let file = format!("p{}.{ext}", self.saved.len());
            let mut done = false;
            if let (Ok(mut from), Ok(mut f)) = (self.zip.by_name(&name), std::fs::File::create(self.out.join(&file))) {
                done = std::io::copy(&mut from, &mut f).is_ok();
            }
            to = done.then_some(file);
        }
        self.saved.insert(name, to.clone());
        to
    }

    fn image(&mut self, id: Option<&str>, w: f32, h: f32, crop: [f32; 4], alt: &str) {
        let Some(file) = id.and_then(|i| self.picture(i)) else {
            let _ = write!(self.html, "<span class=gone style='width:{w:.0}px;height:{h:.0}px'>This picture has a format only Word can show</span>");
            return;
        };
        let alt = escape(alt);
        let [l, t, r, b] = crop;
        let (iw, ih) = (1.0 - l - r, 1.0 - t - b);
        if crop == [0.0; 4] || iw < 0.02 || ih < 0.02 {
            let _ = write!(self.html, "<img src='{file}' alt='{alt}' style='width:{w:.1}px;aspect-ratio:{w:.1}/{h:.1}'>");
        } else {
            let _ = write!(self.html, "<span class=cut style='width:{w:.1}px;aspect-ratio:{w:.1}/{h:.1}'><img src='{file}' alt='{alt}' style='width:{:.2}%;height:{:.2}%;left:{:.2}%;top:{:.2}%'></span>", 100.0 / iw, 100.0 / ih, -100.0 * l / iw, -100.0 * t / ih);
        }
    }

    fn drawing(&mut self, n: Node) {
        let px = |n: Node, a: &str| number(n, a).unwrap_or(0.0) / 9525.0;
        let whole = n.descendants().find(|d| d.tag_name().name() == "extent").map(|e| (px(e, "cx"), px(e, "cy")));
        let alt = n.descendants().find(|d| d.tag_name().name() == "docPr").and_then(|d| attr(d, "descr")).unwrap_or("");
        let inside = |d: &Node| d.ancestors().take_while(|a| a != &n).all(|a| a.tag_name().name() != "txbxContent");
        let pics: Vec<Node> = n.descendants().filter(|d| d.tag_name().name() == "pic" && inside(d)).collect();
        for p in &pics {
            let blip = p.descendants().find(|d| d.tag_name().name() == "blip");
            let own = p.descendants().find(|d| d.tag_name().name() == "ext" && attr(*d, "cx").is_some()).map(|e| (px(e, "cx"), px(e, "cy")));
            let (w, h) = (if pics.len() == 1 { whole } else { own }).or(own).unwrap_or((200.0, 150.0));
            let cut = p.descendants().find(|d| d.tag_name().name() == "srcRect");
            let crop = ["l", "t", "r", "b"].map(|s| cut.and_then(|c| number(c, s)).unwrap_or(0.0).max(0.0) / 100_000.0);
            // A drawing kept as SVG has a picture beside it for older programs, and that one is enough.
            self.image(blip.and_then(|b| attr(b, "embed")), w, h, crop, alt);
        }
        self.text_boxes(n);
        for d in n.descendants().filter(|d| d.tag_name().name() == "graphicData") {
            let what = attr(d, "uri").unwrap_or("");
            let what = if what.ends_with("/chart") { "chart" } else if what.ends_with("/diagram") { "SmartArt drawing" } else { continue };
            let (w, h) = whole.unwrap_or((300.0, 200.0));
            let _ = write!(self.html, "<span class=gone style='width:{w:.0}px;height:{h:.0}px'>A {what}, which only Word can show</span>");
        }
    }

    fn text_boxes(&mut self, n: Node) {
        for t in n.descendants().filter(|d| d.tag_name().name() == "txbxContent" && d.ancestors().skip(1).take_while(|a| a != &n).all(|a| a.tag_name().name() != "txbxContent")) {
            let html = self.aside(|w| w.blocks(t, &Run::default()));
            self.boxes.push(format!("<div class=box>{html}</div>"));
        }
    }

    /// What `f` writes, instead of adding it to the page.
    fn aside(&mut self, f: impl FnOnce(&mut Self)) -> String {
        let html = std::mem::take(&mut self.html);
        let state = (std::mem::take(&mut self.last), std::mem::take(&mut self.tabs_left), std::mem::take(&mut self.end_open), std::mem::take(&mut self.boxes));
        f(self);
        (self.last, self.tabs_left, self.end_open, self.boxes) = state;
        std::mem::replace(&mut self.html, html)
    }

    fn old_picture(&mut self, n: Node) {
        if let Some(i) = n.descendants().find(|d| d.tag_name().name() == "imagedata") {
            let style = n.descendants().find_map(|d| attr(d, "style").filter(|s| s.contains("width:"))).unwrap_or("");
            let size = |k: &str| {
                let v = style.split(';').find_map(|p| p.trim().strip_prefix(k))?;
                let v = v.trim();
                v.strip_suffix("pt").map(|n| (n, 4.0 / 3.0)).or(v.strip_suffix("in").map(|n| (n, 96.0))).and_then(|(n, k)| Some(n.parse::<f32>().ok()? * k))
            };
            self.image(attr(i, "id"), size("width:").unwrap_or(200.0), size("height:").unwrap_or(60.0), [0.0; 4], "");
        }
        self.text_boxes(n);
    }

    fn run(&mut self, r: Node, look: &Run) {
        let mut own = look.clone();
        let p = kid(r, "rPr");
        if let Some(s) = p.and_then(|p| val(p, "rStyle")) {
            own.put(&self.style(s).run);
        }
        own.put(&run_look(p, &self.fonts));
        for c in r.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "t" => self.text(c.text().unwrap_or(""), &own),
                "tab" | "ptab" => {
                    self.tabs_left = self.tabs_left.saturating_sub(1);
                    if self.tabs_left == 0 && self.to_end && !self.end_open {
                        self.html += "<span class=end>";
                        self.end_open = true;
                    } else {
                        self.text("\t", &own);
                    }
                }
                "br" if attr(c, "type") == Some("page") => self.html += "<span class=page></span>",
                "br" | "cr" => self.html += "<br>",
                "noBreakHyphen" => self.text("\u{2011}", &own),
                "softHyphen" => self.text("\u{ad}", &own),
                "sym" => {
                    let c = attr(c, "char").and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32).map(symbol);
                    self.text(&c.map(String::from).unwrap_or_default(), &Run { font: None, ..own.clone() });
                }
                "drawing" => self.drawing(c),
                "pict" | "object" => self.old_picture(c),
                "AlternateContent" => {
                    for d in choice(c).into_iter().flat_map(|c| c.children()) {
                        match d.tag_name().name() {
                            "drawing" => self.drawing(d),
                            "pict" | "object" => self.old_picture(d),
                            _ => {}
                        }
                    }
                }
                n @ ("footnoteReference" | "endnoteReference") => {
                    if let Some(id) = attr(c, "id") {
                        self.notes.push((n.chars().next().unwrap_or('f'), id.into()));
                        let k = self.notes.len();
                        let _ = write!(self.html, "<sup><a id='from{k}' href='#note{k}'>{k}</a></sup>");
                    }
                }
                _ => {}
            }
        }
    }

    fn inline(&mut self, n: Node, look: &Run) {
        for c in n.children().filter(|c| c.is_element()) {
            let math = c.tag_name().namespace().is_some_and(|s| s.ends_with("/math"));
            match c.tag_name().name() {
                "oMath" => {
                    let _ = write!(self.html, "<math>{}</math>", math_of(c));
                }
                "oMathPara" => {
                    for m in kids(c, "oMath") {
                        let _ = write!(self.html, "<math display=block>{}</math>", math_of(m));
                    }
                }
                _ if math => {}
                "r" => self.run(c, look),
                "hyperlink" => {
                    let to = match attr(c, "anchor") {
                        Some(a) => Some(format!("href='#{}'", escape(a))),
                        None => attr(c, "id").and_then(|i| self.links.get(i)).and_then(|l| address(&l.0)).map(|a| format!("href='{a}' target=_blank")),
                    };
                    let open = self.end_open;
                    let _ = write!(self.html, "<a {}>", to.unwrap_or_default());
                    self.inline(c, look);
                    if !open {
                        self.close_end();
                    }
                    self.html += "</a>";
                }
                "bookmarkStart" => {
                    if let Some(n) = attr(c, "name").filter(|n| *n != "_GoBack") {
                        let _ = write!(self.html, "<a id='{}'></a>", escape(n));
                    }
                }
                "sdt" => {
                    if let Some(c) = kid(c, "sdtContent") {
                        self.inline(c, look);
                    }
                }
                "AlternateContent" => {
                    if let Some(c) = choice(c) {
                        self.inline(c, look);
                    }
                }
                "ins" | "moveTo" | "smartTag" | "fldSimple" | "customXml" | "dir" | "bdo" => self.inline(c, look),
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, p: Node, base: &Run) {
        let props = kid(p, "pPr");
        let id = props.and_then(|p| val(p, "pStyle")).unwrap_or(&self.usual).to_string();
        let style = self.style(&id);
        let direct = par_look(props);
        let mut par = style.par.clone();
        let list = direct.list.clone().or(par.list.clone()).filter(|l| l != "0");
        let level = direct.level.or(par.level).unwrap_or(0).min(8);
        if let Some(l) = list.as_ref().and_then(|l| self.lists.get(l)).and_then(|l| l.levels.get(level)) {
            // A list that comes with the style gives way to it, one of its own does not.
            if direct.list.is_some() {
                par.put(&l.par);
            } else {
                let mut under = l.par.clone();
                under.put(&par);
                par = under;
            }
        }
        par.put(&direct);
        let mut look = base.clone();
        look.put(&style.run);
        if par.tight == Some(true) {
            if self.style_before == id {
                par.before = None;
            }
            if p.next_siblings().skip(1).find(|n| n.is_element()).and_then(|n| kid(n, "pPr")).and_then(|p| val(p, "pStyle")).unwrap_or(&self.usual) == id {
                par.after = None;
            }
        }
        self.style_before = id;
        if par.new_page == Some(true) && !self.html.is_empty() {
            self.html += "<hr class=page>";
        }
        let heading = par.outline.filter(|o| *o < 6).map(|o| o + 1).or_else(|| style.name.strip_prefix("heading ")?.parse().ok().filter(|n| (1..=6).contains(n)));
        let tag = heading.map_or("p".to_string(), |n| format!("h{n}"));
        let tabs = p.descendants().filter(|d| matches!(d.tag_name().name(), "tab" | "ptab") && d.parent().is_some_and(|p| p.tag_name().name() == "r")).count();
        let end = par.end_tab.filter(|_| tabs > 0);
        let class = self.css.class(&par.css());
        // Letters of an empty paragraph give it its height.
        let mark = {
            let mut l = look.clone();
            l.put(&run_look(props.and_then(|p| kid(p, "rPr")), &self.fonts));
            l
        };
        let size = self.css.class(&Run { size: mark.size, font: look.font.clone(), ..Default::default() }.css());
        let _ = write!(self.html, "<{tag} class='{class} {size}{}'>", if end == Some(true) { " dots" } else { "" });
        let from = self.html.len();
        if let Some((text, own)) = list.and_then(|l| self.label(&l, level)).filter(|l| !l.0.is_empty()) {
            let mut l = mark;
            (l.under, l.back) = (None, None);
            l.put(&own);
            let class = self.css.class(&l.css());
            let room = -par.first.unwrap_or(0.0) / 20.0;
            let _ = write!(self.html, "<span class='label {class}' style='min-width:{:.1}pt'>{}</span>", room.max(0.0), escape(&text));
        }
        let before = std::mem::replace(&mut self.to_end, end.is_some());
        self.tabs_left = tabs;
        self.last = Default::default();
        self.inline(p, &look);
        self.close_end();
        self.to_end = before;
        if self.html.len() == from {
            self.html += "<br>";
        }
        let _ = write!(self.html, "</{tag}>");
        for b in std::mem::take(&mut self.boxes) {
            self.html += &b;
        }
    }

    fn table(&mut self, t: Node, base: &Run) {
        let props = kid(t, "tblPr");
        let style = props.and_then(|p| val(p, "tblStyle")).map(|s| self.style(s)).unwrap_or_default();
        let look = props.and_then(|p| kid(p, "tblLook"));
        let flag = |name: &str, bit: u32| look.is_some_and(|l| attr(l, name).map_or_else(|| attr(l, "val").and_then(|v| u32::from_str_radix(v, 16).ok()).is_some_and(|v| v & bit != 0), |v| v == "1" || v == "true"));
        let (first_row, bands) = (flag("firstRow", 0x20), !flag("noHBand", 0x200));
        let mut lines = style.table.borders.clone();
        lines.extend(borders(props.and_then(|p| kid(p, "tblBorders"))));
        let mut base = base.clone();
        base.put(&style.run);
        // Rows may be inside of other things.
        fn rows<'a>(n: Node<'a>, out: &mut Vec<Node<'a>>) {
            for c in n.children() {
                match c.tag_name().name() {
                    "tr" => out.push(c),
                    "sdt" | "sdtContent" | "ins" | "customXml" => rows(c, out),
                    _ => {}
                }
            }
        }
        fn cells<'a>(n: Node<'a>, out: &mut Vec<Node<'a>>) {
            for c in n.children() {
                match c.tag_name().name() {
                    "tc" => out.push(c),
                    "sdt" | "sdtContent" | "ins" | "customXml" => cells(c, out),
                    _ => {}
                }
            }
        }
        let mut all = vec![];
        rows(t, &mut all);
        // Column, width in columns, and whether the cell goes on from above.
        let grid: Vec<Vec<(usize, usize, Option<bool>, Node)>> = all
            .iter()
            .map(|r| {
                let mut at = kid(*r, "trPr").and_then(|p| val(p, "gridBefore")).and_then(|v| v.parse().ok()).unwrap_or(0);
                let mut found = vec![];
                cells(*r, &mut found);
                found
                    .into_iter()
                    .map(|c| {
                        let p = kid(c, "tcPr");
                        let span = p.and_then(|p| val(p, "gridSpan")).and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 1000);
                        at += span;
                        (at - span, span, p.and_then(|p| kid(p, "vMerge")).map(|m| attr(m, "val") != Some("restart")), c)
                    })
                    .collect()
            })
            .collect();
        let cols: Vec<f32> = kid(t, "tblGrid").into_iter().flat_map(|g| kids(g, "gridCol")).map(|c| number(c, "w").unwrap_or(0.0) / 20.0).collect();
        let total: f32 = cols.iter().sum();
        let width = props.and_then(|p| kid(p, "tblW")).map(|w| (attr(w, "type").unwrap_or("auto"), number(w, "w").unwrap_or(0.0)));
        let width = match width {
            Some(("pct", w)) if w > 0.0 => format!("width:{:.1}%;", w / 50.0),
            _ if total > 0.0 => format!("width:{total:.1}pt;"),
            _ => String::new(),
        };
        let place = match props.and_then(|p| val(p, "jc")) {
            Some("center") => "margin-left:auto;margin-right:auto;".to_string(),
            Some("right" | "end") => "margin-left:auto;".to_string(),
            _ => props.and_then(|p| kid(p, "tblInd")).and_then(|i| number(i, "w")).map(|w| format!("margin-left:{:.1}pt;", w / 20.0)).unwrap_or_default(),
        };
        let class = self.css.class(&format!("{width}{place}"));
        let _ = write!(self.html, "<table class='{class}'>");
        if total > 0.0 {
            self.html += "<colgroup>";
            for c in &cols {
                let _ = write!(self.html, "<col style='width:{:.2}%'>", c / total * 100.0);
            }
            self.html += "</colgroup>";
        }
        let room = |n: Option<Node>, name: &str, other: &str| n.and_then(|m| kid(m, name).or(kid(m, other))).and_then(|m| number(m, "w")).map(|w| w / 20.0);
        let usual = props.and_then(|p| kid(p, "tblCellMar"));
        for (ri, row) in grid.iter().enumerate() {
            let height = kid(all[ri], "trPr").and_then(|p| kid(p, "trHeight")).and_then(|h| number(h, "val")).map(|h| format!(" style='height:{:.1}pt'", h / 20.0)).unwrap_or_default();
            let _ = write!(self.html, "<tr{height}>");
            if let Some(c) = row.first().filter(|c| c.0 > 0) {
                let _ = write!(self.html, "<td colspan={}></td>", c.0);
            }
            for &(at, span, merge, c) in row {
                if merge == Some(true) && ri > 0 {
                    continue;
                }
                let down = if merge.is_some() { grid[ri + 1..].iter().take_while(|r| r.iter().any(|x| x.0 == at && x.2 == Some(true))).count() } else { 0 };
                let p = kid(c, "tcPr");
                let own = borders(p.and_then(|p| kid(p, "tcBorders")));
                let mut css = String::new();
                for (side, edge, inner) in [("top", ri == 0, "insideH"), ("bottom", ri + down + 1 == grid.len(), "insideH"), ("left", at == 0, "insideV"), ("right", at + span >= cols.len(), "insideV")] {
                    if let Some(b) = own.get(side).or(lines.get(if edge { side } else { inner })) {
                        let _ = write!(css, "border-{side}:{b};");
                    }
                }
                let mine = p.and_then(|p| kid(p, "tcMar"));
                let pad = |a: &str, b: &str, or: f32| room(mine, a, b).or(room(usual, a, b)).unwrap_or(or);
                let _ = write!(css, "padding:{:.1}pt {:.1}pt {:.1}pt {:.1}pt;", pad("top", "top", 0.0), pad("right", "end", 5.4), pad("bottom", "bottom", 0.0), pad("left", "start", 5.4));
                let head = first_row && ri == 0;
                let band = style.table.band.clone().filter(|_| bands && (ri + !first_row as usize) % 2 == 1);
                if let Some(f) = p.and_then(|p| kid(p, "shd")).and_then(|s| attr(s, "fill")).and_then(hex).or(style.table.first.0.clone().filter(|_| head)).or(band) {
                    let _ = write!(css, "background:{f};");
                }
                match p.and_then(|p| val(p, "vAlign")) {
                    Some("center") => css += "vertical-align:middle;",
                    Some("bottom") => css += "vertical-align:bottom;",
                    _ => {}
                }
                let class = self.css.class(&css);
                let _ = write!(self.html, "<td class='{class}'");
                if span > 1 {
                    let _ = write!(self.html, " colspan={span}");
                }
                if down > 0 {
                    let _ = write!(self.html, " rowspan={}", down + 1);
                }
                self.html += ">";
                let mut look = base.clone();
                if head {
                    look.put(&style.table.first.1);
                }
                self.blocks(c, &look);
                self.html += "</td>";
            }
            self.html += "</tr>";
        }
        self.html += "</table>";
        self.style_before.clear();
    }

    fn blocks(&mut self, n: Node, base: &Run) {
        // Nobody writes tables in tables that deep.
        if self.depth > 40 {
            return;
        }
        self.depth += 1;
        for c in n.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "p" => self.paragraph(c, base),
                "tbl" => self.table(c, base),
                "sdt" | "sdtContent" | "ins" | "moveTo" | "customXml" => self.blocks(c, base),
                "AlternateContent" => {
                    if let Some(c) = choice(c) {
                        self.blocks(c, base);
                    }
                }
                "bookmarkStart" => {
                    if let Some(n) = attr(c, "name") {
                        let _ = write!(self.html, "<a id='{}'></a>", escape(n));
                    }
                }
                _ => {}
            }
        }
        self.depth -= 1;
    }
}

/// A formula as MathML, which the web view draws by itself.
fn math_of(n: Node) -> String {
    n.children().filter(|c| c.is_element()).map(math).collect()
}

fn math(n: Node) -> String {
    let row = |name: &str| kid(n, name).map(|e| format!("<mrow>{}</mrow>", math_of(e))).unwrap_or("<mrow></mrow>".into());
    let name = n.tag_name().name();
    let props = kid(n, &format!("{name}Pr"));
    let sign = |k: &str, or: &str| escape(props.and_then(|p| kid(p, k)).map_or(or, |k| attr(k, "val").unwrap_or("")));
    match name {
        "r" => {
            let plain = kid(n, "rPr").is_some_and(|p| val(p, "sty") == Some("p") || on(p, "nor") == Some(true));
            let text: String = kids(n, "t").filter_map(|t| t.text()).collect();
            let mut out = String::new();
            let mut rest = text.as_str();
            while let Some(c) = rest.chars().next() {
                let take = |f: &dyn Fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
                let (tag, n) = if c.is_ascii_digit() {
                    ("mn", take(&|c| c.is_ascii_digit() || c == '.' || c == ','))
                } else if plain && c.is_alphabetic() {
                    ("mtext", take(&|c| c.is_alphabetic() || c == ' '))
                } else if c.is_alphabetic() {
                    ("mi", c.len_utf8())
                } else if c.is_whitespace() {
                    ("mtext", take(&|c| c.is_whitespace()))
                } else {
                    ("mo", c.len_utf8())
                };
                let t = escape(&rest[..n]).replace(' ', "\u{a0}");
                let _ = write!(out, "<{tag}>{t}</{tag}>");
                rest = &rest[n..];
            }
            out
        }
        "f" => match sign("type", "bar").as_str() {
            "lin" | "skw" => format!("{}<mo>/</mo>{}", row("num"), row("den")),
            t => format!("<mfrac{}>{}{}</mfrac>", if t == "noBar" { " linethickness=0" } else { "" }, row("num"), row("den")),
        },
        "sSup" => format!("<msup>{}{}</msup>", row("e"), row("sup")),
        "sSub" => format!("<msub>{}{}</msub>", row("e"), row("sub")),
        "sSubSup" => format!("<msubsup>{}{}{}</msubsup>", row("e"), row("sub"), row("sup")),
        "sPre" => format!("<mmultiscripts>{}<mprescripts></mprescripts>{}{}</mmultiscripts>", row("e"), row("sub"), row("sup")),
        "rad" if props.and_then(|p| on(p, "degHide")) == Some(true) || kid(n, "deg").is_none_or(|d| d.children().all(|c| c.tag_name().name() == "ctrlPr")) => format!("<msqrt>{}</msqrt>", row("e")),
        "rad" => format!("<mroot>{}{}</mroot>", row("e"), row("deg")),
        "nary" => {
            let s = sign("chr", "∫");
            let tag = if sign("limLoc", if s == "∫" { "subSup" } else { "undOvr" }) == "undOvr" { "munderover" } else { "msubsup" };
            format!("<{tag}><mo>{s}</mo>{}{}</{tag}>{}", row("sub"), row("sup"), row("e"))
        }
        "d" => {
            let inner: Vec<String> = kids(n, "e").map(|e| format!("<mrow>{}</mrow>", math_of(e))).collect();
            format!("<mrow><mo stretchy=true>{}</mo>{}<mo stretchy=true>{}</mo></mrow>", sign("begChr", "("), inner.join(&format!("<mo>{}</mo>", sign("sepChr", "|"))), sign("endChr", ")"))
        }
        "func" => format!("{}<mo>&#8289;</mo>{}", row("fName"), row("e")),
        "m" => format!("<mtable>{}</mtable>", kids(n, "mr").map(|r| format!("<mtr>{}</mtr>", kids(r, "e").map(|e| format!("<mtd>{}</mtd>", math_of(e))).collect::<String>())).collect::<String>()),
        // A `#` stands before the number of the formula.
        "eqArr" => format!("<mtable>{}</mtable>", kids(n, "e").map(|e| format!("<mtr><mtd>{}</mtd></mtr>", math_of(e).replace("<mo>#</mo>", "<mspace width=3em></mspace>"))).collect::<String>()),
        "acc" => format!("<mover accent=true>{}<mo>{}</mo></mover>", row("e"), sign("chr", "^")),
        "bar" => {
            let tag = if sign("pos", "bot") == "top" { "mover" } else { "munder" };
            format!("<{tag}>{}<mo stretchy=true>¯</mo></{tag}>", row("e"))
        }
        "groupChr" => format!("<munder>{}<mo stretchy=true>{}</mo></munder>", row("e"), sign("chr", "⏟")),
        "limLow" => format!("<munder>{}{}</munder>", row("e"), row("lim")),
        "limUpp" => format!("<mover>{}{}</mover>", row("e"), row("lim")),
        _ if name.ends_with("Pr") => String::new(),
        _ => math_of(n),
    }
}

const PAGE: &str = "*{box-sizing:border-box}html{background:#8a8d91}body{margin:18px auto;background:#fff;color:#000;box-shadow:0 1px 8px #0006;overflow-wrap:break-word;font-family:'Times New Roman',serif;font-size:10pt;line-height:1.18}\
p,h1,h2,h3,h4,h5,h6{margin:0;font-weight:normal;white-space:pre-wrap;tab-size:36pt}img{max-width:100%;height:auto;vertical-align:bottom}a{color:inherit;text-decoration:none}a[href]:hover{outline:1px dotted #888}\
table{border-collapse:collapse;max-width:100%;table-layout:fixed}td{vertical-align:top;padding:0}.label{display:inline-block;text-indent:0;padding-right:.3em;white-space:pre}\
.end{float:right;padding-left:4px}.dots{overflow-x:clip}.dots::before{content:'. . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . . ';float:left;width:0;white-space:nowrap;text-indent:0}.dots{position:relative;z-index:0}.dots::before{position:relative;z-index:-1}.dots span{background:#fff}\
hr.page,span.page{display:block;border:0;border-top:1px dashed #bbb;margin:22px 0}.cut{display:inline-block;position:relative;overflow:hidden;max-width:100%}.cut img{position:absolute;max-width:none}\
.gone{display:inline-flex;align-items:center;justify-content:center;max-width:100%;border:1px dashed #999;color:#666;font:9pt 'Segoe UI',sans-serif;text-align:center;text-indent:0}.box{border:1px solid #999;padding:4pt 6pt;margin:4pt 0;display:table;max-width:100%}.notes{border-top:1px solid #999;margin-top:24pt;padding-top:6pt;font-size:10pt}math{font-size:1.05em}\
@media(max-width:700px){body{margin:0;padding:16px!important}}";

pub fn make(z: &mut Zip, to: &Path) -> Result<(), String> {
    // The list for the whole file says which part is the text.
    let main = part(z, "_rels/.rels").and_then(|t| {
        let x = parse(&t).ok()?;
        let r = x.root_element().children().find(|r| attr(*r, "Type").is_some_and(|t| t.ends_with("/officeDocument")))?;
        attr(r, "Target").map(|t| t.trim_start_matches('/').to_string())
    });
    let main = main.unwrap_or("word/document.xml".into());
    let text = part(z, &main).ok_or("This file has no text that can be read, or too much of it")?;
    let x = parse(&text)?;
    let links = relations(z, &main);
    let dir = main.rsplit_once('/').map_or("", |m| m.0).to_string();
    let other = |z: &mut Zip, name: &str| part(z, &format!("{dir}/{name}.xml")).unwrap_or_default();
    let (styles, numbers, theme) = (other(z, "styles"), other(z, "numbering"), other(z, "theme/theme1"));
    let mut fonts: [String; 2] = Default::default();
    if let Ok(t) = parse(&theme) {
        for (i, n) in ["majorFont", "minorFont"].iter().enumerate() {
            fonts[i] = t.descendants().find(|d| d.tag_name().name() == *n).and_then(|f| kid(f, "latin")).and_then(|l| attr(l, "typeface")).unwrap_or("").into();
        }
    }
    let mut w = Word {
        zip: z,
        out: to,
        links,
        styles: HashMap::new(),
        usual: "Normal".into(),
        lists: HashMap::new(),
        counts: HashMap::new(),
        css: Styles::default(),
        html: String::with_capacity(text.len() / 2),
        boxes: vec![],
        notes: vec![],
        saved: HashMap::new(),
        last: Default::default(),
        tabs_left: 0,
        end_open: false,
        fonts,
        to_end: false,
        depth: 0,
        style_before: String::new(),
    };
    let mut base = Run::default();
    if let Ok(s) = parse(&styles) {
        let s = s.root_element();
        let usual = kid(s, "docDefaults");
        base = run_look(usual.and_then(|d| kid(d, "rPrDefault")).and_then(|d| kid(d, "rPr")), &w.fonts);
        w.load_styles(s);
        // What holds for every paragraph goes below the styles that stand on nothing.
        let all = par_look(usual.and_then(|d| kid(d, "pPrDefault")).and_then(|d| kid(d, "pPr")));
        for s in w.styles.values_mut().filter(|s| s.base.is_none()) {
            let mut p = all.clone();
            p.put(&s.par);
            s.par = p;
        }
    }
    if let Ok(n) = parse(&numbers) {
        w.load_lists(n.root_element());
    }
    let body = kid(x.root_element(), "body").ok_or("This file has no text")?;
    w.blocks(body, &base);
    if !w.notes.is_empty() {
        w.html += "<div class=notes>";
        let texts = [other(w.zip, "footnotes"), other(w.zip, "endnotes")];
        let parsed: Vec<_> = texts.iter().map(|t| parse(t).ok()).collect();
        let mut seen = HashSet::new();
        for (i, (kind, id)) in w.notes.clone().into_iter().enumerate() {
            let k = i + 1;
            let _ = write!(w.html, "<div id='note{k}'><sup><a href='#from{k}'>{k}</a></sup>");
            let n = parsed[(kind == 'e') as usize].as_ref().and_then(|d| d.root_element().children().find(|n| attr(*n, "id") == Some(&id)));
            if let Some(n) = n.filter(|_| seen.insert((kind, id))) {
                w.blocks(n, &base);
            }
            w.html += "</div>";
        }
        w.html += "</div>";
    }
    let page = kid(body, "sectPr");
    let of = |k: &str, a: &str, or: f32| page.and_then(|p| kid(p, k)).and_then(|p| number(p, a)).unwrap_or(or).abs() / 20.0;
    let (width, m) = (of("pgSz", "w", 11906.0), ["top", "right", "bottom", "left"].map(|s| of("pgMar", s, 1440.0)));
    let html = format!(
        "<!DOCTYPE html><meta charset=utf-8><style>{PAGE}body{{max-width:{width:.1}pt;padding:{:.1}pt {:.1}pt {:.1}pt {:.1}pt}}{}</style>{}",
        m[0], m[1], m[2], m[3], w.css.css, w.html
    );
    std::fs::write(to.join("index.html"), html).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NS: &str = "xmlns:w='w' xmlns:r='r' xmlns:m='http://schemas.openxmlformats.org/officeDocument/2006/math'";

    fn page(body: &str, more: &[(&str, &str)], name: &str) -> String {
        let doc = format!("<w:document {NS}><w:body>{body}</w:body></w:document>");
        let mut parts = vec![("word/document.xml", doc.as_str())];
        parts.extend(more);
        let (f, out) = sample(name, &parts);
        crate::office::make(&f, &out).unwrap();
        let t = std::fs::read_to_string(out.join("index.html")).unwrap();
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
        t.split_once("</style>").unwrap().1.to_string()
    }

    #[test]
    fn numbers_of_lists() {
        assert_eq!(counted(4, "lowerRoman"), "iv");
        assert_eq!(counted(28, "upperLetter"), "BB");
        let list = format!("<w:numbering {NS}><w:abstractNum w:abstractNumId='0'><w:lvl w:ilvl='0'><w:start w:val='1'/><w:numFmt w:val='decimal'/><w:lvlText w:val='%1.'/></w:lvl><w:lvl w:ilvl='1'><w:start w:val='1'/><w:numFmt w:val='lowerLetter'/><w:lvlText w:val='%1.%2)'/></w:lvl></w:abstractNum><w:num w:numId='5'><w:abstractNumId w:val='0'/></w:num></w:numbering>");
        let p = |l: u8| format!("<w:p><w:pPr><w:numPr><w:ilvl w:val='{l}'/><w:numId w:val='5'/></w:numPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>");
        let h = page(&[p(0), p(1), p(1), p(0), p(1)].concat(), &[("word/numbering.xml", &list)], "l.docx");
        let labels: Vec<&str> = h.split("pt'>").skip(1).map(|s| s.split('<').next().unwrap()).collect();
        assert_eq!(labels, ["1.", "1.a)", "1.b)", "2.", "2.a)"]);
    }

    #[test]
    fn text_tables_and_formulas() {
        let h = page(
            "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>a&lt;b</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>c</w:t></w:r><w:del><w:r><w:t>gone</w:t></w:r></w:del></w:p><w:tbl><w:tr><w:tc><w:tcPr><w:vMerge w:val='restart'/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p><m:oMath><m:f><m:num><m:r><m:t>x+12</m:t></m:r></m:num><m:den><m:r><m:t>y</m:t></m:r></m:den></m:f></m:oMath></w:p>",
            &[],
            "t.docx",
        );
        assert!(h.contains(">a&lt;bc</span>"), "{h}");
        assert!(!h.contains("gone"));
        assert_eq!((h.matches("<td").count(), h.matches("rowspan=2").count()), (3, 1), "{h}");
        assert!(h.contains("<mfrac><mrow><mi>x</mi><mo>+</mo><mn>12</mn></mrow><mrow><mi>y</mi></mrow></mfrac>"), "{h}");
    }

    #[test]
    fn links_cannot_run_anything() {
        let rels = "<Relationships><Relationship Id='a' Target='javascript:x' TargetMode='External'/><Relationship Id='b' Target='https://x.org/?a=1&amp;b=2' TargetMode='External'/></Relationships>";
        let l = |i: &str| format!("<w:p><w:hyperlink r:id='{i}'><w:r><w:t>{i}</w:t></w:r></w:hyperlink></w:p>");
        let h = page(&[l("a"), l("b")].concat(), &[("word/_rels/document.xml.rels", rels)], "h.docx");
        assert!(!h.contains("javascript") && h.contains("href='https://x.org/?a=1&amp;b=2'"), "{h}");
    }
}
