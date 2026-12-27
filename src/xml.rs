//! Indents XML. Only white space between tags changes: text and everything in it stays as it is.

enum Part<'a> {
    Open(&'a str),
    Close(&'a str),
    /// `<a/>`, comments, declarations: a line of their own.
    Single(&'a str),
    Text(&'a str),
}

fn split(s: &str) -> Option<Vec<Part<'_>>> {
    let mut out = vec![];
    let mut rest = s;
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else {
            out.push(Part::Text(rest));
            break;
        };
        if at > 0 {
            out.push(Part::Text(&rest[..at]));
        }
        rest = &rest[at..];
        let ends = |start: &str, end: &str| rest.starts_with(start).then(|| rest.find(end).map(|i| i + end.len()));
        if let Some(end) = ends("<![CDATA[", "]]>") {
            let end = end?;
            out.push(Part::Text(&rest[..end]));
            rest = &rest[end..];
            continue;
        }
        if let Some(end) = ends("<!--", "-->").or_else(|| ends("<?", "?>")) {
            let end = end?;
            out.push(Part::Single(&rest[..end]));
            rest = &rest[end..];
            continue;
        }
        // The end of a tag: a `>` outside quotes, and outside the brackets of a DOCTYPE.
        let (mut quote, mut depth, mut end) = (None, 0, None);
        for (i, c) in rest.char_indices() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '[') => depth += 1,
                (None, ']') => depth -= 1,
                (None, '>') if depth <= 0 => {
                    end = Some(i + 1);
                    break;
                }
                _ => {}
            }
        }
        let tag = &rest[..end?];
        out.push(if tag.starts_with("</") { Part::Close(tag) } else if tag.starts_with("<!") || tag.ends_with("/>") { Part::Single(tag) } else { Part::Open(tag) });
        rest = &rest[tag.len()..];
    }
    Some(out)
}

fn name(tag: &str) -> &str {
    let t = tag.trim_start_matches(['<', '/']);
    &t[..t.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(t.len())]
}

/// None when the tags don't fit together: then nothing should change.
pub fn format(text: &str, tab: &str) -> Option<String> {
    let parts = split(text)?;
    // Which part closes each open tag, and which elements hold text of their own.
    let mut close = vec![0; parts.len()];
    let mut mixed = vec![false; parts.len()];
    let mut open: Vec<usize> = vec![];
    for (i, p) in parts.iter().enumerate() {
        match p {
            Part::Open(t) => {
                mixed[i] = t.contains("xml:space=\"preserve\"");
                open.push(i);
            }
            Part::Close(t) => {
                let o = open.pop()?;
                if !matches!(parts[o], Part::Open(x) if name(x) == name(t)) {
                    return None;
                }
                close[o] = i;
            }
            Part::Text(t) if !t.trim_matches(|c: char| c.is_ascii_whitespace()).is_empty() => mixed[*open.last()?] = true,
            _ => {}
        }
    }
    if !open.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    let mut depth = 0;
    let mut i = 0;
    let raw = |p: &Part| match p {
        Part::Open(t) | Part::Close(t) | Part::Single(t) | Part::Text(t) => t.to_string(),
    };
    while i < parts.len() {
        let mut line = |depth: usize, s: &str| {
            out.push_str(&tab.repeat(depth));
            out.push_str(s);
            out.push('\n');
        };
        match &parts[i] {
            Part::Open(t) if mixed[i] || close[i] == i + 1 || close[i] == i + 2 && matches!(parts[i + 1], Part::Text(_)) => {
                let end = close[i];
                let inner: String = parts[i + 1..end].iter().map(raw).collect();
                // A single short text goes on one line with its tags.
                let one = end <= i + 2 && !inner.contains("<![CDATA[") && !t.contains("xml:space");
                let words = if one { inner.split_ascii_whitespace().collect::<Vec<_>>().join(" ") } else { inner };
                line(depth, &format!("{t}{words}{}", raw(&parts[end])));
                i = end;
            }
            Part::Open(t) => {
                line(depth, t);
                depth += 1;
            }
            Part::Close(t) => {
                depth -= 1;
                line(depth, t);
            }
            Part::Single(t) => line(depth, t),
            // One blank line between elements stays.
            Part::Text(t) => {
                if t.matches('\n').count() > 1 && i > 0 && i + 1 < parts.len() && !matches!(parts[i + 1], Part::Close(_)) && !matches!(parts[i - 1], Part::Open(_)) {
                    line(0, "");
                }
            }
        }
        i += 1;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn indents() {
        let t = "<?xml version=\"1.0\"?><a x='>'><title>One two\n   </title><b/>\n\n\n<c><d></d><p>text <i>in</i> it</p></c><!-- n --></a>";
        let want = "<?xml version=\"1.0\"?>\n<a x='>'>\n\t<title>One two</title>\n\t<b/>\n\n\t<c>\n\t\t<d></d>\n\t\t<p>text <i>in</i> it</p>\n\t</c>\n\t<!-- n -->\n</a>\n";
        assert_eq!(format(t, "\t").unwrap(), want);
        assert_eq!(format(want, "\t").unwrap(), want);
        assert!(format("<a><b></a>", "\t").is_none());
        assert!(format("<a", "\t").is_none());
        assert_eq!(format("<a><![CDATA[ <x> ]]></a>", " ").unwrap(), "<a><![CDATA[ <x> ]]></a>\n");
        let pre = "<a xml:space=\"preserve\">  <b/>  </a>\n";
        assert_eq!(format(pre, " ").unwrap(), pre);
    }
}
