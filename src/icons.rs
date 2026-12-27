//! File icon themes, both kinds: icon fonts and picture files.

use crate::{ext, json, theme::parse_color};
use serde_json::Value;

#[derive(Default)]
pub struct IconTheme {
    json: Value,
    base: String,
    pub font: Option<String>,
    size: f32,
}

pub enum Icon {
    Font(u32, Option<u32>, f32),
    Picture(String),
}

impl IconTheme {
    pub fn load(path: &str) -> IconTheme {
        let json = ext::read(path).and_then(|b| json::parse_bytes(&b)).unwrap_or_default();
        let base = ext::parent(path).to_string();
        let f = &json["fonts"][0];
        let font = f["src"][0]["path"].as_str().map(|p| ext::join(&base, p));
        let size = f["size"].as_str().and_then(|s| s.trim_end_matches('%').parse::<f32>().ok()).map_or(1.0, |p| p / 100.0);
        IconTheme { json, base, font, size }
    }

    pub fn is_none(&self) -> bool {
        self.json.is_null()
    }

    /// Icon themes may say that folders show only their icon and no arrow.
    pub fn hides_arrows(&self) -> bool {
        self.json["hidesExplorerArrows"] == true
    }

    fn get(&self, light: bool, kind: &str, name: &str) -> Option<&str> {
        let own = if light { self.json["light"][kind][name].as_str() } else { None };
        own.or(self.json[kind][name].as_str())
    }

    fn plain(&self, light: bool, kind: &str) -> Option<&str> {
        let own = if light { self.json["light"][kind].as_str() } else { None };
        own.or(self.json[kind].as_str())
    }

    pub fn file(&self, name: &str, lang: &str, light: bool) -> Option<Icon> {
        let low = name.to_lowercase();
        let mut id = self.get(light, "fileNames", &low);
        // `a.test.ts` tries `test.ts` and then `ts`.
        let mut rest = low.as_str();
        while id.is_none()
            && let Some(i) = rest.find('.')
        {
            rest = &rest[i + 1..];
            id = self.get(light, "fileExtensions", rest);
        }
        let id = id.or_else(|| self.get(light, "languageIds", lang)).or_else(|| self.plain(light, "file"))?;
        self.icon(id)
    }

    pub fn folder(&self, name: &str, open: bool, root: bool, light: bool) -> Option<Icon> {
        let low = name.to_lowercase();
        let named = if open { "folderNamesExpanded" } else { "folderNames" };
        let root_kind = if open { "rootFolderExpanded" } else { "rootFolder" };
        let id = self.get(light, named, &low).or_else(|| if root { self.plain(light, root_kind) } else { None }).or_else(|| self.plain(light, if open { "folderExpanded" } else { "folder" }))?;
        self.icon(id)
    }

    fn icon(&self, id: &str) -> Option<Icon> {
        let d = &self.json["iconDefinitions"][id];
        if let Some(p) = d["iconPath"].as_str() {
            return Some(Icon::Picture(ext::join(&self.base, p)));
        }
        let c = d["fontCharacter"].as_str()?;
        let code = u32::from_str_radix(c.trim_start_matches('\\'), 16).ok().or_else(|| c.chars().next().map(|c| c as u32))?;
        Some(Icon::Font(code, d["fontColor"].as_str().and_then(parse_color), self.size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_themes() {
        let none = &*std::env::temp_dir().join("code-studio-test.json");
        let i = ext::Index::load(none, none, false);
        let load = |id: &str| IconTheme::load(&i.icon_themes.iter().find(|t| t.id == id).unwrap().path);
        assert!(matches!(load("vs-seti").file("a.rs", "rust", false), Some(Icon::Font(..))));
        let m = load("vs-minimal");
        let Some(Icon::Picture(p)) = m.folder("src", false, false, false) else { panic!() };
        assert!(crate::gfx::svg(&ext::read(&p).unwrap(), 20).is_some());
    }
}
