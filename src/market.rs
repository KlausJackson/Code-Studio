//! Installing extensions: from .vsix files, or from Open VSX, the open registry for VS Code extensions.
//! Downloads go through curl, which is part of Windows, so no network code is built in.

use crate::{app::App, bg};
use serde_json::Value;
use std::path::Path;

const SITE: &str = "https://open-vsx.org";

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let mut c = bg::command("curl.exe");
    c.args(["-sSfL", "--proto", "=https", "--connect-timeout", "15"]).args(args);
    bg::output(c, None)
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn find(query: &str, category: &str) -> Result<Vec<Value>, String> {
    let mut url = format!("{SITE}/api/-/search?size=40&query={}", encode(query));
    if !category.is_empty() {
        url += &format!("&category={}", encode(category));
    }
    if query.is_empty() {
        url += "&sortBy=downloadCount";
    }
    let v: Value = serde_json::from_slice(&curl(&["--max-time", "30", &url])?).map_err(|e| e.to_string())?;
    Ok(v["extensions"].as_array().cloned().unwrap_or_default())
}

/// Downloads and unpacks an extension. Returns its id.
pub fn install(namespace: &str, name: &str, own: &Path) -> Result<String, String> {
    let info: Value = {
        let plain = format!("{SITE}/api/{}/{}", encode(namespace), encode(name));
        let windows = curl(&["--max-time", "30", &format!("{plain}/win32-x64")]);
        let raw = windows.or_else(|_| curl(&["--max-time", "30", &plain]))?;
        serde_json::from_slice(&raw).map_err(|e| e.to_string())?
    };
    let url = info["files"]["download"].as_str().filter(|u| u.starts_with(SITE)).ok_or("Open VSX has no file for it")?;
    let file = std::env::temp_dir().join(format!("code-studio-{}.vsix", std::process::id()));
    curl(&["--max-time", "600", "-o", &bg::show(&file), url])?;
    let r = unpack(&file, own);
    let _ = std::fs::remove_file(file);
    r
}

/// Unpacks a .vsix into `own` and returns the extension's id.
pub fn unpack(file: &Path, own: &Path) -> Result<String, String> {
    let e = |e: zip::result::ZipError| e.to_string();
    let mut z = zip::ZipArchive::new(std::fs::File::open(file).map_err(|e| e.to_string())?).map_err(e)?;
    let p: Value = {
        let mut f = z.by_name("extension/package.json").map_err(|_| "This is not a VS Code extension")?;
        let mut b = vec![];
        std::io::Read::read_to_end(&mut f, &mut b).map_err(|e| e.to_string())?;
        crate::json::parse_bytes(&b).ok_or("Its package.json can't be read")?
    };
    let part = |k: &str| p[k].as_str().filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && !s.contains(".."));
    let (Some(publisher), Some(name), Some(version)) = (part("publisher"), part("name"), part("version")) else { return Err("Its package.json has no proper name".into()) };
    let id = format!("{publisher}.{name}").to_lowercase();
    let dir = own.join(format!("{id}-{version}"));
    let temp = own.join(format!(".{id}"));
    let _ = std::fs::remove_dir_all(&temp);
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(e)?;
        // `enclosed_name` refuses paths that lead out of the folder.
        let Some(to) = f.enclosed_name().and_then(|n| n.strip_prefix("extension").ok().map(|n| temp.join(n))) else { continue };
        if f.is_dir() {
            continue;
        }
        std::fs::create_dir_all(to.parent().unwrap_or(&temp)).map_err(|e| e.to_string())?;
        let mut out = std::fs::File::create(&to).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut out).map_err(|e| e.to_string())?;
    }
    for old in std::fs::read_dir(own).into_iter().flatten().flatten() {
        let n = old.file_name().to_string_lossy().to_lowercase();
        if n.strip_prefix(&format!("{id}-")).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    std::fs::rename(&temp, &dir).map_err(|e| e.to_string())?;
    Ok(id)
}

impl App {
    pub fn market_search(&mut self) {
        let q = self.inputs.get(&crate::app::Field::Extensions).map(|i| i.get()).unwrap_or_default();
        self.market_note = "Searching Open VSX…".into();
        self.market.clear();
        self.redraw();
        let (q, cat) = match q.strip_prefix("@themes") {
            Some(rest) => (rest.trim().to_string(), "Themes"),
            None => (q, ""),
        };
        bg::run(
            move || find(&q, cat),
            |app, r| {
                app.market_note = String::new();
                match r {
                    Ok(l) if l.is_empty() => app.market_note = "Nothing found".into(),
                    Ok(l) => app.market = l,
                    Err(e) => app.market_note = format!("Open VSX can't be reached: {e}"),
                }
                app.redraw();
            },
        );
    }

    pub fn market_install(&mut self, namespace: &str, name: &str) {
        self.note(&format!("Installing {namespace}.{name}…"));
        let (n, m, own) = (namespace.to_string(), name.to_string(), self.data.join("extensions"));
        bg::run(move || install(&n, &m, &own), |app, r| app.installed(r));
    }
}
