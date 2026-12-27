//! Earlier versions of files: a copy with every save, for the timeline.

use crate::app::path_key;
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Copies per file, and the largest file that gets any.
const KEEP: usize = 30;
pub const LARGEST: usize = 2 * 1024 * 1024;
/// Autosave writes all the time: saves this close together (ms) count as one.
pub const APART: i64 = 60_000;

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn folder(data: &Path, file: &Path) -> PathBuf {
    // FNV-1a, because the standard hasher may change with the compiler.
    let h = path_key(file).bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    data.join("history").join(format!("{h:016x}"))
}

/// The copies of a file with their times in ms, the newest first.
pub fn list(data: &Path, file: &Path) -> Vec<(i64, PathBuf)> {
    let all = std::fs::read_dir(folder(data, file)).into_iter().flatten().flatten();
    let mut all: Vec<(i64, PathBuf)> = all.filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path()))).collect();
    all.sort_by_key(|e| -e.0);
    all
}

/// The copies that VS Code made of a file on this computer.
pub fn vscode(file: &Path) -> Vec<(i64, PathBuf)> {
    let Some(base) = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Code/User/History")) else { return vec![] };
    let dir = base.join(vscode_folder(file));
    let v: serde_json::Value = std::fs::read(dir.join("entries.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let one = |e: &serde_json::Value| Some((e["timestamp"].as_i64()?, dir.join(Path::new(e["id"].as_str()?).file_name()?)));
    v["entries"].as_array().into_iter().flatten().filter_map(one).filter(|e| e.1.is_file()).collect()
}

/// VS Code names the folder after a hash of the file's address.
fn vscode_folder(file: &Path) -> String {
    let path = file.to_string_lossy().replace('\\', "/");
    let mut uri = "file:///".to_string();
    for (i, b) in path.bytes().enumerate() {
        match b {
            _ if i == 0 => uri.push(b.to_ascii_lowercase() as char),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => uri.push(b as char),
            _ => uri += &format!("%{b:02X}"),
        }
    }
    let step = |h: i32, n: i32| h.wrapping_shl(5).wrapping_sub(h).wrapping_add(n);
    let h = uri.bytes().fold(step(0, 149417), |h, b| step(h, b as i32));
    format!("{}{:x}", if h < 0 { "-" } else { "" }, h.unsigned_abs())
}

/// Keeps `new`, what was just saved. `old` is what the file held before; it becomes the first copy.
pub fn keep(data: &Path, file: &Path, old: Option<&[u8]>, new: &[u8], at: i64) {
    if new.len() > LARGEST {
        return;
    }
    let dir = folder(data, file);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut all = list(data, file);
    if let (true, Some(o)) = (all.is_empty(), old.filter(|o| o.len() <= LARGEST && *o != new)) {
        let first = dir.join((at - APART).to_string());
        let _ = std::fs::write(&first, o);
        all.push((at - APART, first));
    }
    if let Some((time, last)) = all.first().cloned() {
        if std::fs::read(&last).is_ok_and(|b| b == new) {
            return;
        }
        if all.len() > 1 && at - time < APART {
            let _ = std::fs::remove_file(last);
            all.remove(0);
        }
    }
    let _ = std::fs::write(dir.join(at.to_string()), new);
    for (_, p) in all.iter().skip(KEEP - 1) {
        let _ = std::fs::remove_file(p);
    }
}

/// Drops the copies of files that were not saved for two months.
pub fn clean(data: &Path) {
    let old = now() - 60 * 86_400_000;
    for d in std::fs::read_dir(data.join("history")).into_iter().flatten().flatten().map(|e| e.path()) {
        let newest = std::fs::read_dir(&d).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse::<i64>().ok()).max();
        if newest.is_some_and(|n| n < old) {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// "5 minutes ago"
pub fn ago(ms: i64) -> String {
    let s = ((now() - ms) / 1000).max(0);
    let (n, unit) = match s {
        0..60 => return "just now".into(),
        60..3600 => (s / 60, "minute"),
        3600..86400 => (s / 3600, "hour"),
        _ => (s / 86400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_of_vscode() {
        assert_eq!(vscode_folder(Path::new("E:\\Work\\Bản vẽ (1).drawio")), "-141fe917");
    }

    #[test]
    fn copies() {
        let data = std::env::temp_dir().join(format!("code-studio-history-{}", std::process::id()));
        let f = Path::new("C:/x/a.txt");
        let t = 1_000_000_000;
        keep(&data, f, Some(b"zero"), b"one", t);
        keep(&data, f, Some(b"one"), b"two", t + 5000);
        keep(&data, f, Some(b"two"), b"two", t + 90_000);
        keep(&data, f, Some(b"two"), b"three", t + 200_000);
        let all: Vec<_> = list(&data, f).into_iter().map(|e| std::fs::read(e.1).unwrap()).collect();
        assert_eq!(all, [&b"three"[..], b"two", b"zero"]);
        for i in 0..50 {
            keep(&data, f, None, format!("{i}").as_bytes(), t + 1_000_000 + i * 100_000);
        }
        assert_eq!(list(&data, f).len(), KEEP);
        std::fs::remove_dir_all(data).unwrap();
    }
}
