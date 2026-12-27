//! Tidies what HTML formatters leave alone: short texts that are spread over several lines.

/// White space at the ends of these means nothing.
const BLOCKS: &[&str] = &["title", "h1", "h2", "h3", "h4", "h5", "h6", "p", "li", "td", "th", "dt", "dd", "option", "caption", "figcaption", "legend", "summary", "address", "div", "desc"];
/// In running text, a space at the ends of these can be seen.
const INLINE: &[&str] = &["a", "span", "label", "button", "b", "i", "em", "strong", "small", "code", "q", "cite", "time"];
/// What is in these stays as it is.
const RAW: &[&str] = &["pre", "textarea", "script", "style"];

/// The end of the tag that starts here: a `>` outside quotes.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(i + 1),
            _ => {}
        }
    }
    None
}

/// `max` is the longest line that may come out, 0 for any.
pub fn tidy(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |e| e + 3);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let name: String = rest[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>().to_lowercase();
        let Some(end) = (if name.is_empty() { Some(1) } else { tag_end(rest) }) else { break };
        out.push_str(&rest[..end]);
        let single = rest[..end].ends_with("/>");
        rest = &rest[end..];
        if name.is_empty() || single {
            continue;
        }
        if RAW.contains(&name.as_str()) {
            let close = format!("</{name}");
            let end = rest.as_bytes().windows(close.len()).position(|w| w.eq_ignore_ascii_case(close.as_bytes())).unwrap_or(rest.len());
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let block = BLOCKS.contains(&name.as_str());
        if !block && !INLINE.contains(&name.as_str()) {
            continue;
        }
        let Some(n) = rest.find('<') else { break };
        let inner = &rest[..n];
        let close = rest[n..].strip_prefix("</").and_then(|c| c.get(..name.len())?.eq_ignore_ascii_case(&name).then(|| c[name.len()..].trim_start_matches(|c: char| c.is_ascii_whitespace()).starts_with('>')));
        if close != Some(true) || !inner.contains('\n') {
            continue;
        }
        let mut words = inner.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            continue;
        }
        if !block {
            let blank = |c: Option<char>| c.is_some_and(|c| c.is_ascii_whitespace());
            if blank(inner.chars().next()) {
                words.insert(0, ' ');
            }
            if blank(inner.chars().last()) {
                words.push(' ');
            }
        }
        let before = out.rsplit('\n').next().unwrap_or("").chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
        if max > 0 && name != "title" && before + words.chars().count() + name.len() + 3 > max {
            continue;
        }
        out.push_str(&words);
        rest = &rest[n..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::tidy;

    #[test]
    fn short_texts() {
        assert_eq!(tidy("\t<title>Metadata database Diagram\n    </title>\n", 120), "\t<title>Metadata database Diagram</title>\n");
        assert_eq!(tidy("<p class=\"a>b\">\n one\n two\n</p>x", 120), "<p class=\"a>b\">one two</p>x");
        assert_eq!(tidy("a<span>\nb</span>c", 120), "a<span> b</span>c");
        for same in ["<pre>\n<p>\na\n</p></pre>", "<script>\nif (a<b) '<p>\\n</p>'\n</script>", "<!-- <p>\na</p> -->", "<p>\na <b>x</b>\n</p>", "<p>\n</p>", "a < b\n<p", "<p>\nlong text\n</p>", "<Title>\u{a0}\u{a0}</Title>"] {
            assert_eq!(tidy(same, 12), same);
        }
        assert_eq!(tidy("<p>\n\u{a0}a\n</p>", 0), "<p>\u{a0}a</p>");
    }
}
