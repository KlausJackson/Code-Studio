//! Pictures and videos: an icon file from a picture, a GIF from a video. Always a new file, the original is only read.

use crate::{
    app::*,
    bg,
    gfx::{self, Family, Gfx, Picture, Rect, rect},
    search,
    theme::with_alpha,
    win,
};
use std::{
    collections::HashSet,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Picture,
    Video,
}

pub fn kind(p: &Path) -> Option<Kind> {
    match p.extension()?.to_string_lossy().to_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" | "tif" | "tiff" | "svg" => Some(Kind::Picture),
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" => Some(Kind::Video),
        _ => None,
    }
}

#[derive(Default)]
pub struct Media {
    pub list: Vec<(PathBuf, Kind)>,
    pub picked: HashSet<PathBuf>,
    /// None: both kinds.
    pub only: Option<Kind>,
    pub looking: bool,
    /// What is being made, and the switch that stops it.
    pub job: Option<(String, Arc<AtomicBool>)>,
}

/// Sizes in an icon file, as Windows asks for them.
const SIZES: [i32; 7] = [16, 24, 32, 48, 64, 128, 256];

/// A file name beside `source` that is still free: `a.ico`, `a (2).ico`, …
fn free_name(source: &Path, ext: &str) -> PathBuf {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    (1..).map(|n| source.with_file_name(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") })).find(|p| !p.exists()).unwrap()
}

/// Straight colours, `a << 24 | r << 16 | g << 8 | b`, in the middle of a clear square.
fn square(p: &Picture, size: i32) -> Vec<u32> {
    let mut out = vec![0; (size * size) as usize];
    let (dx, dy) = ((size - p.w) / 2, (size - p.h) / 2);
    for y in 0..p.h {
        for x in 0..p.w {
            let c = p.px[(y * p.w + x) as usize];
            let a = c >> 24;
            let part = |shift: u32| if a == 0 { 0 } else { ((c >> shift & 255) * 255 + a / 2) / a }.min(255) << shift;
            out[((y + dy) * size + x + dx) as usize] = a << 24 | part(16) | part(8) | part(0);
        }
    }
    out
}

fn png(px: &[u32], size: i32) -> Vec<u8> {
    let crc = |d: &[u8]| !d.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb88320 } else { c >> 1 }));
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8], data: &[u8]| {
        let body = [name, data].concat();
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let side = (size as u32).to_be_bytes();
    chunk(b"IHDR", &[&side[..], &side, &[8, 6, 0, 0, 0]].concat());
    let rows: Vec<u8> = px.chunks(size as usize).flat_map(|r| std::iter::once(0).chain(r.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, (c >> 24) as u8]))).collect();
    chunk(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 9));
    chunk(b"IEND", b"");
    out
}

/// The picture in an icon file: a bitmap upside down, with a mask of one bit per pixel for old programs.
fn dib(px: &[u32], size: i32) -> Vec<u8> {
    let mut out = vec![];
    for v in [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    px.chunks(size as usize).rev().for_each(|r| r.iter().for_each(|c| out.extend(c.to_le_bytes())));
    for r in px.chunks(size as usize).rev() {
        let mut bits = vec![0u8; (size as usize).div_ceil(32) * 4];
        r.iter().enumerate().filter(|(_, c)| **c >> 24 == 0).for_each(|(x, _)| bits[x / 8] |= 128 >> (x % 8));
        out.extend(bits);
    }
    out
}

fn ico(pictures: &[(i32, Vec<u32>)]) -> Vec<u8> {
    let bodies: Vec<Vec<u8>> = pictures.iter().map(|(s, px)| if *s >= 256 { png(px, *s) } else { dib(px, *s) }).collect();
    let mut out: Vec<u8> = [0u16, 1, pictures.len() as u16].iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut at = 6 + 16 * pictures.len() as u32;
    for ((s, _), b) in pictures.iter().zip(&bodies) {
        // 0 stands for 256.
        out.extend([*s as u8, *s as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((b.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        at += b.len() as u32;
    }
    out.extend(bodies.concat());
    out
}

fn make_ico(from: &Path) -> Result<PathBuf, String> {
    let drawn = from.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")).then(|| std::fs::read(from)).transpose().map_err(|e| e.to_string())?;
    // A small picture is not blown up.
    let biggest = match &drawn {
        Some(_) => 256,
        None => gfx::bitmap_file(from, 1, 1).map(|p| p.1.0.max(p.1.1)).ok_or("this picture can't be read")? as i32,
    };
    let mut all = vec![];
    for s in SIZES.into_iter().filter(|s| *s <= biggest.max(16)) {
        let p = match &drawn {
            Some(d) => gfx::svg(d, s),
            None => gfx::bitmap_file(from, s, s).map(|p| p.0),
        };
        all.push((s, square(&p.ok_or("this picture can't be read")?, s)));
    }
    let to = free_name(from, "ico");
    let mut f = std::fs::File::create_new(&to).map_err(|e| e.to_string())?;
    f.write_all(&ico(&all)).map_err(|e| e.to_string())?;
    Ok(to)
}

#[derive(Clone, PartialEq, Debug)]
struct Cut {
    from: f64,
    length: Option<f64>,
}

/// `5`, `1:05` or `0:01:05.5` in seconds.
fn seconds(s: &str) -> Option<f64> {
    s.trim().split(':').try_fold(0.0, |sum, p| p.parse::<f64>().ok().filter(|v| *v >= 0.0 && v.is_finite()).map(|v| sum * 60.0 + v))
}

/// `all`, or a part like `0:05-0:12`. An open end is allowed.
fn part(s: &str) -> Option<Cut> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("all") {
        return Some(Cut { from: 0.0, length: None });
    }
    let (a, b) = s.split_once('-')?;
    let from = if a.trim().is_empty() { 0.0 } else { seconds(a)? };
    let length = if b.trim().is_empty() { None } else { Some(seconds(b)? - from) };
    length.is_none_or(|l| l > 0.0).then_some(Cut { from, length })
}

/// Runs ffmpeg to its end, or until `stop`.
fn ffmpeg(program: &str, args: &[String], stop: &AtomicBool) -> Result<(), String> {
    let mut c = bg::command(program);
    c.args(["-hide_banner", "-v", "error", "-nostdin", "-n"]).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("ffmpeg: {e}"))?;
    bg::tie(&child);
    let mut pipe = child.stderr.take();
    let said = std::thread::spawn(move || {
        let mut b = vec![];
        pipe.as_mut().map(|p| p.read_to_end(&mut b));
        String::from_utf8_lossy(&b).trim().to_string()
    });
    let done = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if stop.load(Relaxed) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("stopped".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(60)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let said = said.join().unwrap_or_default();
    if done.success() { Ok(()) } else { Err(said.lines().last().unwrap_or("ffmpeg failed").into()) }
}

/// Two passes: first the 256 colours that suit the video best, then the pictures. One pass would keep every picture in memory.
fn make_gif(program: &str, from: &Path, width: u32, fps: u32, cut: &Cut, stop: &AtomicBool) -> Result<PathBuf, String> {
    let to = free_name(from, "gif");
    let colours = std::env::temp_dir().join(format!("code-studio-{}-{}.png", std::process::id(), to.file_name().unwrap_or_default().to_string_lossy()));
    let _ = std::fs::remove_file(&colours);
    let scale = format!("fps={fps},scale=w='min({width},iw)':h=-2:flags=lanczos");
    let mut source = vec!["-ss".to_string(), cut.from.to_string()];
    if let Some(l) = cut.length {
        source.extend(["-t".into(), l.to_string()]);
    }
    source.extend(["-i".into(), bg::show(from)]);
    let first = [&source[..], &["-vf".into(), format!("{scale},palettegen=stats_mode=diff"), "-update".into(), "1".into(), "-frames:v".into(), "1".into(), bg::show(&colours)]].concat();
    let second = [&source[..], &["-i".into(), bg::show(&colours), "-lavfi".into(), format!("{scale}[v];[v][1:v]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle"), "-loop".into(), "0".into(), bg::show(&to)]].concat();
    let r = ffmpeg(program, &first, stop).and_then(|_| ffmpeg(program, &second, stop));
    let _ = std::fs::remove_file(&colours);
    match r {
        Ok(()) if to.is_file() => Ok(to),
        Ok(()) => Err("nothing was made; is the chosen part inside the video?".into()),
        Err(e) => {
            // Half a GIF is of no use. The name was free before, so it is ours.
            let _ = std::fs::remove_file(&to);
            Err(e)
        }
    }
}

impl App {
    /// Makes a new file from each of `files`, one after the other.
    fn make_all(&mut self, what: &'static str, files: Vec<PathBuf>, make: impl Fn(&Path, &AtomicBool) -> Result<PathBuf, String> + Send + 'static) {
        if self.media.job.is_some() {
            return self.note("Something is being made already");
        }
        if files.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.media.job = Some((format!("Making {what}…"), stop.clone()));
        self.note(&format!("Making {what}: {}", if files.len() == 1 { file_name(&files[0]) } else { format!("{} files", files.len()) }));
        bg::run(
            move || {
                let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
                let (mut made, mut failed) = (vec![], vec![]);
                let count = files.len();
                for (i, f) in files.iter().enumerate() {
                    if stop.load(Relaxed) {
                        break;
                    }
                    let label = format!("Making {what} {} of {count}: {}", i + 1, file_name(f));
                    bg::post(move |app| {
                        if let Some(j) = &mut app.media.job {
                            j.0 = label;
                        }
                        app.redraw();
                    });
                    match make(f, &stop) {
                        Ok(p) => made.push(p),
                        Err(e) => failed.push(format!("{}: {e}", file_name(f))),
                    }
                }
                (made, failed)
            },
            move |app, (made, failed)| {
                app.media.job = None;
                app.media.picked.clear();
                app.notes.clear();
                match &made[..] {
                    [] => {}
                    [one] => app.note(&format!("Made {}", file_name(one))),
                    _ => app.note(&format!("Made {} files ({what}), each beside its original", made.len())),
                }
                failed.iter().take(3).for_each(|e| app.note(e));
                app.refresh_tree();
                if app.side == Some(Side::Media) {
                    app.load_media();
                }
            },
        );
        self.redraw();
    }

    pub fn to_ico(&mut self, files: Vec<PathBuf>) {
        self.make_all("ICO", files, |f, _| make_ico(f));
    }

    pub fn to_gif(&mut self, files: Vec<PathBuf>) {
        let Some(program) = bg::which("ffmpeg") else { return self.note("GIFs are made with ffmpeg, which was not found. Install it with: winget install Gyan.FFmpeg") };
        if files.is_empty() {
            return;
        }
        let sizes = [("Medium", "up to 640 wide, 12 pictures a second", "640 12"), ("Small", "up to 400 wide, 10 pictures a second", "400 10"), ("Large", "up to 960 wide, 15 pictures a second", "960 15"), ("As Wide as the Video", "15 pictures a second, a big file", "16384 15")];
        let items = sizes.map(|(n, d, v)| Item::new(n, d, 0xeaea).data(v)).into();
        self.pick(&format!("Size of the GIF ({})", if files.len() == 1 { file_name(&files[0]) } else { format!("{} videos", files.len()) }), items, move |app, i| {
            let Some((w, fps)) = i.data.split_once(' ').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))) else { return };
            let (program, files) = (program.clone(), files.clone());
            app.ask_text("Which part? all, or from-to like 0:05-0:12", "all", move |app, t| {
                let Some(cut) = part(t) else { return app.note("Write “all”, or a part like 0:05-0:12") };
                let program = program.clone();
                app.make_all("GIF", files.clone(), move |f, stop| make_gif(&program, f, w, fps, &cut, stop));
            });
        });
    }

    /// What a right click on this file offers besides the usual.
    pub fn media_entries(&self, p: &Path) -> Vec<MenuItem> {
        let q = p.to_path_buf();
        let item = |label: &str, f: Run| MenuItem { label: label.into(), key: String::new(), run: Some(f) };
        match kind(p).filter(|_| p.is_file()) {
            Some(Kind::Picture) => vec![item("Convert to ICO", std::rc::Rc::new(move |app| app.to_ico(vec![q.clone()])))],
            Some(Kind::Video) => vec![item("Make a GIF…", std::rc::Rc::new(move |app| app.to_gif(vec![q.clone()])))],
            None => vec![],
        }
    }

    pub fn load_media(&mut self) {
        if self.media.looking {
            return;
        }
        self.media.looking = true;
        let folders = self.folders.clone();
        bg::run(
            move || {
                let mut out: Vec<(PathBuf, Kind)> = vec![];
                for e in search::walker(&folders, &[]).iter().flat_map(|w| w.build()).flatten() {
                    if e.file_type().is_some_and(|t| t.is_file())
                        && let Some(k) = kind(e.path())
                    {
                        out.push((e.into_path(), k));
                    }
                    if out.len() >= 20_000 {
                        break;
                    }
                }
                out.sort_by_cached_key(|f| natural(&bg::show(&f.0).to_lowercase()));
                (folders, out)
            },
            |app, (folders, list)| {
                app.media.looking = false;
                if folders != app.folders {
                    return app.load_media();
                }
                app.media.picked.retain(|p| list.iter().any(|f| f.0 == *p));
                app.media.list = list;
                app.redraw();
            },
        );
    }

    pub fn media_view(&mut self, g: &mut Gfx, mut r: Rect) {
        let (pad, fore) = (self.px(12.0), self.color("sideBar.foreground"));
        let b = r.cut_top(self.px(30.0));
        self.input(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), Field::Media, "Filter pictures and videos");
        r.cut_top(self.px(8.0));
        let count = |k: Kind| self.media.list.iter().filter(|f| f.1 == k).count();
        let chips = [(format!("All {}", self.media.list.len()), None), (format!("Pictures {}", count(Kind::Picture)), Some(Kind::Picture)), (format!("Videos {}", count(Kind::Video)), Some(Kind::Video))];
        let need: i32 = chips.iter().map(|c| g.measure(Family::Ui, 0, self.cfg.small, &c.0) + self.px(24.0)).sum();
        let b = r.cut_top(self.px(if need > r.w - 2 * pad { 60.0 } else { 32.0 }));
        let on = self.media.only;
        self.chips(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), &chips, on, |app, k| {
            app.media.only = k;
            app.scroll.remove(&Area::Media);
            app.redraw();
        });

        let mut foot = r.cut_bottom(self.px(84.0));
        g.fill(foot.cut_top(1), self.color("panel.border"));
        foot.cut_top(self.px(6.0));
        if let Some((label, stop)) = self.media.job.clone() {
            let b = foot.cut_top(self.px(28.0));
            self.small(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), &label, fore);
            let b = foot.cut_top(self.px(32.0));
            self.push_button(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), "Stop", false, move |app| {
                stop.store(true, Relaxed);
                app.redraw();
            });
        } else {
            let b = foot.cut_top(self.px(28.0));
            self.small(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), "New files, the originals stay as they are", with_alpha(fore, 170));
            let picked = |k: Kind| self.media.list.iter().filter(|f| f.1 == k && self.media.picked.contains(&f.0)).map(|f| f.0.clone()).collect::<Vec<_>>();
            let (pictures, videos) = (picked(Kind::Picture), picked(Kind::Video));
            let b = foot.cut_top(self.px(32.0));
            let w = (b.w - 2 * pad - self.px(8.0)) / 2;
            let (left, right) = (rect(b.x + pad, b.y, w, b.h), rect(b.x + pad + w + self.px(8.0), b.y, w, b.h));
            if pictures.is_empty() { self.dead_button(g, left, "To ICO") } else { self.push_button(g, left, &format!("To ICO ({})", pictures.len()), true, move |app| app.to_ico(pictures.clone())) }
            if videos.is_empty() { self.dead_button(g, right, "To GIF…") } else { self.push_button(g, right, &format!("To GIF… ({})", videos.len()), true, move |app| app.to_gif(videos.clone())) }
        }

        let q = self.inputs.get(&Field::Media).map(|i| i.get().trim().to_lowercase()).unwrap_or_default();
        let many = self.folders.len() > 1;
        let shown: Vec<(PathBuf, Kind, String)> = self
            .media
            .list
            .iter()
            .filter(|f| on.is_none_or(|k| k == f.1))
            .map(|f| (f.0.clone(), f.1, search::relative(&self.folders, &f.0, many)))
            .filter(|f| q.is_empty() || f.2.to_lowercase().contains(&q))
            .collect();
        let row = self.px(28.0);
        let b = r.cut_top(row);
        if shown.is_empty() {
            let t = if self.media.looking { "Looking…" } else { "No pictures or videos" };
            self.small(g, rect(b.x + pad, b.y, b.w - 2 * pad, b.h), t, with_alpha(fore, 190));
            return;
        }
        let all: Vec<PathBuf> = shown.iter().map(|f| f.0.clone()).collect();
        let full = all.iter().all(|p| self.media.picked.contains(p));
        if self.hit(b, "", move |app| {
            for p in &all {
                if full { app.media.picked.remove(p) } else { app.media.picked.insert(p.clone()) };
            }
            app.redraw();
        }) {
            g.fill(b, self.color("list.hoverBackground"));
        }
        self.tick(g, rect(b.x + pad, b.y, self.px(18.0), row), full);
        self.small(g, rect(b.x + self.px(40.0), b.y, b.w, row), &format!("Select all {}", shown.len()), fore);

        let content = shown.len() as f32 * row as f32;
        let top = self.area(r, Area::Media, content);
        let old = g.push_clip(r);
        let first = (top / row as f32) as usize;
        for (n, (path, kind, name)) in shown.into_iter().enumerate().skip(first).take((r.h / row + 2) as usize) {
            let b = rect(r.x, r.y + n as i32 * row - top as i32, r.w, row);
            let (a, m) = (path.clone(), path.clone());
            let mut hot = self.hit(b.and(&r), "", move |app| if kind == Kind::Picture { app.open_at(&a, None, app.clicks < 2) } else { win::open_external(&bg::show(&a)) });
            self.hit_right(move |app| {
                let mut l = app.media_entries(&m);
                let (a, b) = (m.clone(), m.clone());
                l.push(MenuItem { label: "Reveal in File Explorer".into(), key: String::new(), run: Some(std::rc::Rc::new(move |_| win::reveal(&a))) });
                l.push(MenuItem { label: "Copy Path".into(), key: String::new(), run: Some(std::rc::Rc::new(move |app| app.set_clipboard(&bg::show(&b), false))) });
                app.popup(l);
            });
            let a = path.clone();
            hot |= self.hit(rect(b.x, b.y, self.px(38.0), row).and(&r), "", move |app| {
                if !app.media.picked.remove(&a) {
                    app.media.picked.insert(a.clone());
                }
                app.redraw();
            });
            if hot {
                g.fill(b, self.color("list.hoverBackground"));
            }
            let on = self.media.picked.contains(&path);
            self.tick(g, rect(b.x + pad, b.y, self.px(18.0), row), on);
            g.icon(Family::Icons, self.cfg.ui, rect(b.x + self.px(38.0), b.y, self.px(20.0), row), if kind == Kind::Video { 0xeb2c } else { 0xeaea }, self.color("icon.foreground"));
            self.name_and_dir(g, rect(b.x + self.px(64.0), b.y, b.w - self.px(76.0), row), &name, fore);
        }
        g.set_clip(old);
        self.bar(g, r, Area::Media, top, content);
    }

    /// A small box with or without its tick.
    fn tick(&mut self, g: &mut Gfx, r: Rect, on: bool) {
        let s = self.px(17.0);
        let b = rect(r.x, r.y + (r.h - s) / 2, s, s);
        let fore = self.color("sideBar.foreground");
        if on {
            g.round(b, self.px(3.0), self.color("button.background"));
            g.icon(Family::Icons, self.cfg.ui * 0.9, b, 0xeab2, self.color("button.foreground"));
        } else {
            g.round_frame(b, self.px(3.0), with_alpha(fore, 130), self.color("sideBar.background") | 0xff000000);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_a_video() {
        assert_eq!(part("all"), Some(Cut { from: 0.0, length: None }));
        assert_eq!(part(" 0:05 - 1:12.5 "), Some(Cut { from: 5.0, length: Some(67.5) }));
        assert_eq!(part("-3"), Some(Cut { from: 0.0, length: Some(3.0) }));
        assert_eq!(part("1:00:00-"), Some(Cut { from: 3600.0, length: None }));
        for bad in ["5", "9-3", "a-b", "1-1", "nan-inf"] {
            assert_eq!(part(bad), None, "{bad}");
        }
    }

    #[test]
    fn icons_can_be_read_again() {
        let half = Picture { w: 200, h: 100, px: vec![0x80402000; 20000] };
        let all: Vec<_> = [256].iter().map(|s| (*s, square(&half, *s))).collect();
        assert_eq!(all[0].1[128 * 256 + 128], 0x80804000, "straight colours");
        assert_eq!(all[0].1[0], 0);
        let small = Picture { w: 16, h: 16, px: vec![0xff112233; 256] };
        let file = ico(&[(16, square(&small, 16)), all[0].clone()]);
        assert_eq!(file[..6], [0, 0, 1, 0, 2, 0]);
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let back = gfx::bitmap(&file, 256, 256).unwrap();
        assert!(back.px.contains(&0xff112233) || back.w == 256);
        let at = u32::from_le_bytes(file[34..38].try_into().unwrap()) as usize;
        let big = gfx::bitmap(&file[at..], 256, 256).unwrap();
        assert_eq!((big.w, big.h, big.px[128 * 256 + 128] >> 24), (256, 256, 0x80));
    }

    #[test]
    fn never_an_existing_name() {
        let d = std::env::temp_dir().join(format!("cs-media-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.b.ico"), "").unwrap();
        assert_eq!(free_name(&d.join("a.b.png"), "ico"), d.join("a.b (2).ico"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
