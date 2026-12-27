//! JSON with comments (settings, themes) and XML property lists (old themes and grammars).

use serde_json::{Map, Value};

/// Parses JSON that may have comments, trailing commas and a byte order mark.
pub fn parse(text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str(text).ok().or_else(|| match serde_json::from_str(&strip(text)) {
        Ok(v) => Some(v),
        Err(_) if text.trim_start().starts_with('<') => plist(text),
        Err(_) => None,
    })
}

pub fn parse_bytes(bytes: &[u8]) -> Option<Value> {
    parse(&String::from_utf8_lossy(bytes))
}

/// Blanks out comments and trailing commas. Line breaks stay, so error positions still fit.
fn strip(text: &str) -> String {
    let b = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut comma: Option<usize> = None; // last comma with only white space after it
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                comma = None;
                let start = i;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                out.extend_from_slice(&b[start..i]);
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                out.extend(b[i..end].iter().filter(|c| **c == b'\n'));
                i = end;
                continue;
            }
            b',' => comma = Some(out.len()),
            b'}' | b']' => {
                if let Some(at) = comma.take() {
                    out[at] = b' ';
                }
            }
            c if !c.is_ascii_whitespace() => comma = None,
            _ => {}
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

/// Reads an XML property list into the same shape as JSON.
fn plist(text: &str) -> Option<Value> {
    let mut p = Plist { rest: &text[text.find("<plist")?..] };
    p.tag()?;
    let first = p.tag()?;
    p.value(first)
}

struct Plist<'a> {
    rest: &'a str,
}

impl<'a> Plist<'a> {
    /// The next tag's inside, such as `dict`, `/dict` or `true/`.
    fn tag(&mut self) -> Option<&'a str> {
        loop {
            self.rest = &self.rest[self.rest.find('<')?..];
            if self.rest.starts_with("<!--") {
                self.rest = &self.rest[self.rest.find("-->")? + 3..];
                continue;
            }
            let end = self.rest.find('>')?;
            let tag = &self.rest[1..end];
            self.rest = &self.rest[end + 1..];
            return Some(tag);
        }
    }

    fn text(&mut self) -> Option<String> {
        let end = self.rest.find("</")?;
        let raw = &self.rest[..end];
        self.rest = &self.rest[end..];
        self.tag()?;
        if let Some(c) = raw.trim().strip_prefix("<![CDATA[") {
            return Some(c.trim_end_matches("]]>").into());
        }
        Some(raw.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
    }

    fn value(&mut self, tag: &str) -> Option<Value> {
        Some(match tag.trim() {
            "dict" => {
                let mut map = Map::new();
                loop {
                    match self.tag()? {
                        "/dict" => break,
                        "key" => {
                            let key = self.text()?;
                            let t = self.tag()?;
                            map.insert(key, self.value(t)?);
                        }
                        _ => {}
                    }
                }
                Value::Object(map)
            }
            "array" => {
                let mut all = vec![];
                loop {
                    match self.tag()? {
                        "/array" => break,
                        t => all.push(self.value(t)?),
                    }
                }
                Value::Array(all)
            }
            "true/" => Value::Bool(true),
            "false/" => Value::Bool(false),
            "integer" | "real" => self.text()?.trim().parse::<f64>().ok()?.into(),
            t if t.ends_with('/') => match t.trim_end_matches('/').trim() {
                "dict" => Value::Object(Map::new()),
                "array" => Value::Array(vec![]),
                _ => Value::String(String::new()),
            },
            _ => Value::String(self.text()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn comments_and_commas() {
        let v = parse("{ // hi\n \"a\": \"x//y\", /* b, */ \"c\": [1, 2, ], }").unwrap();
        assert_eq!(v, json!({"a": "x//y", "c": [1, 2]}));
    }

    #[test]
    fn property_list() {
        let v = parse("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>a</key><array><string>&lt;b</string><dict/></array><key>t</key><true/></dict></plist>");
        assert_eq!(v.unwrap(), json!({"a": ["<b", {}], "t": true}));
    }
}
