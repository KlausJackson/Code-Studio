//! Files and folders packed into a ZIP file beside them.

use crate::{app::*, bg};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// What is being packed: its name, how much is done of how much, and the switch that stops it.
pub struct Packing {
    pub name: String,
    pub done: Arc<AtomicU64>,
    pub all: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
}

/// These are packed already, and trying again only takes time.
const PACKED: &[&str] = &["zip", "7z", "rar", "gz", "xz", "zst", "br", "png", "jpg", "jpeg", "gif", "webp", "mp4", "mkv", "mov", "webm", "mp3", "m4a", "ogg", "flac", "docx", "xlsx", "pptx", "jar", "vsix", "woff2", "onnx"];

/// When a file was changed, in the time of this place.
fn changed(m: &std::fs::Metadata) -> Option<zip::DateTime> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::{Foundation::FILETIME, Storage::FileSystem::FileTimeToLocalFileTime};
    let t = m.last_write_time();
    let utc = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let mut here = FILETIME::default();
    unsafe { FileTimeToLocalFileTime(&utc, &mut here).ok()? };
    let ticks = (here.dwHighDateTime as u64) << 32 | here.dwLowDateTime as u64;
    let seconds = (ticks / 10_000_000) as i64 - 11_644_473_600;
    let (y, mo, d) = crate::excel::civil(seconds.div_euclid(86400));
    let s = seconds.rem_euclid(86400);
    zip::DateTime::from_date_and_time(y.try_into().ok()?, mo as u8, d as u8, (s / 3600) as u8, (s / 60 % 60) as u8, (s % 60) as u8).ok()
}

/// All files and folders in `from`, with their names in the ZIP file.
fn contents(from: &Path, skip_ignored: bool) -> Vec<(PathBuf, String, u64, bool)> {
    let base = from.parent().unwrap_or(from);
    let mut w = ignore::WalkBuilder::new(from);
    w.standard_filters(false).follow_links(false);
    if skip_ignored {
        w.git_ignore(true).git_exclude(true).git_global(true).parents(true).require_git(false).filter_entry(|e| e.file_name() != ".git");
    }
    w.build()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let link = std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.file_type().is_symlink());
            let name = e.path().strip_prefix(base).ok()?.to_string_lossy().replace('\\', "/");
            (!link && !name.is_empty()).then(|| (e.path().to_path_buf(), name, m.len(), m.is_dir()))
        })
        .collect()
}

/// Returns the new file and what could not be read.
fn pack(from: &Path, skip_ignored: bool, done: &AtomicU64, all: &AtomicU64, stop: &AtomicBool) -> Result<(PathBuf, Vec<String>), String> {
    let list = contents(from, skip_ignored);
    all.store(list.iter().filter(|f| !f.3).map(|f| f.2).sum::<u64>().max(1), Relaxed);
    let name = file_name(from);
    let dir = from.parent().ok_or("A whole drive can't be packed")?;
    let to = (1..).map(|n| dir.join(if n == 1 { format!("{name}.zip") } else { format!("{name} ({n}).zip") })).find(|p| !p.exists()).unwrap();
    let f = File::create_new(&to).map_err(|e| format!("{}: {e}", file_name(&to)))?;
    let r = write(f, &list, done, stop);
    if r.is_err() {
        // Half a file is of no use. The name was free before, so it is ours.
        let _ = std::fs::remove_file(&to);
    }
    r.map(|missing| (to, missing))
}

fn write(f: File, list: &[(PathBuf, String, u64, bool)], done: &AtomicU64, stop: &AtomicBool) -> Result<Vec<String>, String> {
    let mut z = ZipWriter::new(std::io::BufWriter::with_capacity(1 << 20, f));
    let mut missing = vec![];
    let mut piece = vec![0; 256 << 10];
    let bad = |e: &dyn std::fmt::Display| e.to_string();
    for (path, name, size, dir) in list {
        let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let how = if PACKED.contains(&ext.as_str()) { CompressionMethod::Stored } else { CompressionMethod::Deflated };
        let mut o = SimpleFileOptions::default().compression_method(how).large_file(*size > 0xf000_0000);
        if let Some(t) = std::fs::metadata(path).ok().and_then(|m| changed(&m)) {
            o = o.last_modified_time(t);
        }
        if *dir {
            z.add_directory(name.as_str(), o).map_err(|e| bad(&e))?;
            continue;
        }
        let Ok(mut from) = File::open(path) else {
            missing.push(name.clone());
            continue;
        };
        z.start_file(name.as_str(), o).map_err(|e| bad(&e))?;
        loop {
            if stop.load(Relaxed) {
                return Err("stopped".into());
            }
            match from.read(&mut piece) {
                Ok(0) => break,
                Ok(n) => {
                    z.write_all(&piece[..n]).map_err(|e| bad(&e))?;
                    done.fetch_add(n as u64, Relaxed);
                }
                // Part of it is locked by another program.
                Err(_) => {
                    z.abort_file().map_err(|e| bad(&e))?;
                    missing.push(name.clone());
                    break;
                }
            }
        }
    }
    z.finish().map_err(|e| bad(&e))?.flush().map_err(|e| bad(&e))?;
    Ok(missing)
}

fn size(n: u64) -> String {
    match n {
        0..1_048_576 => format!("{} KB", n.div_ceil(1024)),
        0..1_073_741_824 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", n as f64 / 1_073_741_824.0),
    }
}

impl App {
    /// Packs a file or folder. The original stays as it is.
    pub fn compress(&mut self, from: &Path, skip_ignored: bool) {
        if self.packing.is_some() {
            return self.note("Something is being compressed already. Its place in the status bar stops it");
        }
        let p = Packing { name: file_name(from), done: Default::default(), all: Arc::new(AtomicU64::new(1)), stop: Default::default() };
        let (done, all, stop) = (p.done.clone(), p.all.clone(), p.stop.clone());
        self.packing = Some(p);
        self.later(Later::Packing, 200);
        self.redraw();
        let from = from.to_path_buf();
        bg::run(
            move || {
                let r = pack(&from, skip_ignored, &done, &all, &stop);
                let before = all.load(Relaxed);
                r.map(|(to, missing)| (std::fs::metadata(&to).map_or(0, |m| m.len()), to, missing, before))
            },
            |app, r| {
                app.packing = None;
                match r {
                    Ok((now, to, missing, before)) => {
                        let inside = app.folders.iter().any(|f| to.starts_with(f));
                        app.note(&format!("Made {} ({}, before {})", if inside { file_name(&to) } else { bg::show(&to) }, size(now), size(before)));
                        if !missing.is_empty() {
                            app.note(&format!("Not in it, because another program holds them: {}{}", missing[..missing.len().min(3)].join(", "), if missing.len() > 3 { format!(" and {} more", missing.len() - 3) } else { String::new() }));
                        }
                        if inside {
                            app.files.sel = Some(to);
                        }
                    }
                    Err(e) if e == "stopped" => app.note("Compressing was stopped"),
                    Err(e) => app.note(&format!("Not compressed: {e}")),
                }
                app.refresh_tree();
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_folders_and_files() {
        let d = std::env::temp_dir().join(format!("cs-pack-{}", std::process::id()));
        let p = d.join("Dự án");
        for x in ["empty", ".git", "out"] {
            std::fs::create_dir_all(p.join(x)).unwrap();
        }
        for (n, t) in [("a.txt", "a".repeat(9000)), (".gitignore", "out/\n".into()), (".git/HEAD", "x".into()), ("out/b.bin", "b".into()), ("ảnh.png", "png".into())] {
            std::fs::write(p.join(n), t).unwrap();
        }
        let zero = AtomicU64::new(0);
        let go = |f: &Path, skip: bool| pack(f, skip, &zero, &AtomicU64::new(0), &AtomicBool::new(false)).unwrap();
        let names = |f: &Path| {
            let mut z = zip::ZipArchive::new(File::open(f).unwrap()).unwrap();
            let mut n: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect();
            n.sort();
            n
        };
        let (a, missing) = go(&p, false);
        assert_eq!((file_name(&a).as_str(), missing.len()), ("Dự án.zip", 0));
        assert_eq!(names(&a), ["Dự án/", "Dự án/.git/", "Dự án/.git/HEAD", "Dự án/.gitignore", "Dự án/a.txt", "Dự án/empty/", "Dự án/out/", "Dự án/out/b.bin", "Dự án/ảnh.png"]);
        let (b, _) = go(&p, true);
        assert_eq!(file_name(&b), "Dự án (2).zip");
        assert_eq!(names(&b), ["Dự án/", "Dự án/.gitignore", "Dự án/a.txt", "Dự án/empty/", "Dự án/ảnh.png"]);
        let (c, _) = go(&p.join("a.txt"), false);
        let mut z = zip::ZipArchive::new(File::open(&c).unwrap()).unwrap();
        let mut t = String::new();
        let mut f = z.by_name("a.txt").unwrap();
        assert!(f.compressed_size() < 200 && f.last_modified().is_some_and(|t| t.year() > 2024));
        f.read_to_string(&mut t).unwrap();
        assert_eq!(t.len(), 9000);
        // Stopped: nothing stays.
        assert!(pack(&p, false, &zero, &AtomicU64::new(0), &AtomicBool::new(true)).is_err());
        assert!(!d.join("Dự án (3).zip").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
