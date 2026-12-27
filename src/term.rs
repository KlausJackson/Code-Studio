//! Terminals: ConPTY and the terminal emulator of Alacritty.

use crate::bg;
use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, Term, TermMode},
    tty,
};
use std::{
    borrow::Cow,
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

#[derive(Clone)]
pub struct Proxy {
    id: u32,
    /// A repaint is already on its way.
    waiting: Arc<AtomicBool>,
    out: Arc<OnceLock<EventLoopSender>>,
}

impl EventListener for Proxy {
    fn send_event(&self, e: Event) {
        let id = self.id;
        match e {
            Event::Wakeup => {
                if !self.waiting.swap(true, Relaxed) {
                    let w = self.waiting.clone();
                    bg::post(move |app| {
                        w.store(false, Relaxed);
                        app.terminal_changed(id);
                    });
                }
            }
            Event::PtyWrite(s) => {
                if let Some(o) = self.out.get() {
                    let _ = o.send(Msg::Input(Cow::Owned(s.into_bytes())));
                }
            }
            Event::Title(t) => bg::post(move |app| app.terminal_title(id, t)),
            Event::ClipboardStore(_, s) => bg::post(move |app| app.set_clipboard(&s, false)),
            Event::ChildExit(status) => {
                let code = status.code().unwrap_or(-1);
                bg::post(move |app| app.terminal_ended(id, code));
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

pub struct Terminal {
    pub id: u32,
    pub title: String,
    pub term: Arc<FairMutex<Term<Proxy>>>,
    pub size: Size,
    pub ended: Option<i32>,
    /// Set for tasks, so that running one again takes the place of its last run.
    pub task: Option<String>,
    /// The AI agent that runs in it.
    pub agent: Option<String>,
    pub dir: Option<PathBuf>,
    out: EventLoopSender,
}

pub struct Start {
    pub program: String,
    pub args: Vec<String>,
    pub dir: Option<PathBuf>,
    pub env: HashMap<String, String>,
    pub title: String,
    pub task: Option<String>,
}

fn window_size(s: Size) -> WindowSize {
    WindowSize { num_lines: s.rows as u16, num_cols: s.cols as u16, cell_width: 8, cell_height: 16 }
}

impl Terminal {
    pub fn start(id: u32, s: Start, size: Size) -> std::io::Result<Terminal> {
        let dir = s.dir.clone();
        let options = tty::Options { shell: Some(tty::Shell::new(s.program, s.args)), working_directory: s.dir, drain_on_exit: true, env: s.env, escape_args: false };
        let pty = tty::new(&options, window_size(size), id as u64)?;
        let proxy = Proxy { id, waiting: Arc::default(), out: Arc::default() };
        let config = Config { scrolling_history: 5000, ..Default::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy.clone())));
        let run = EventLoop::new(term.clone(), proxy.clone(), pty, true, false)?;
        let out = run.channel();
        let _ = proxy.out.set(out.clone());
        run.spawn();
        Ok(Terminal { id, title: s.title, term, size, ended: None, task: s.task, agent: None, dir, out })
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        if self.ended.is_none() {
            let _ = self.out.send(Msg::Input(Cow::Owned(bytes.into())));
        }
    }

    /// Something the user typed: also goes back to the last line.
    pub fn input(&self, bytes: impl Into<Vec<u8>>) {
        {
            let mut t = self.term.lock();
            t.selection = None;
            t.scroll_display(Scroll::Bottom);
        }
        self.write(bytes);
    }

    pub fn paste(&self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if self.mode().contains(TermMode::BRACKETED_PASTE) { self.input(format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))) } else { self.input(text) }
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn resize(&mut self, size: Size) {
        if size != self.size && size.cols > 1 && size.rows > 0 {
            self.size = size;
            let _ = self.out.send(Msg::Resize(window_size(size)));
            self.term.lock().resize(size);
        }
    }

    pub fn scroll(&self, lines: i32) {
        let mode = self.mode();
        if mode.contains(TermMode::ALT_SCREEN) {
            // Programs such as `less` get arrow keys instead.
            let key: &[u8] = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
            return self.write(key.repeat(lines.unsigned_abs() as usize));
        }
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    pub fn point(&self, col: usize, row: usize) -> Point {
        let t = self.term.lock();
        Point::new(Line(row as i32 - t.grid().display_offset() as i32), Column(col.min(self.size.cols - 1)))
    }

    pub fn select(&self, col: usize, row: usize, right: bool, clicks: u32) {
        let p = self.point(col, row);
        let kind = [SelectionType::Simple, SelectionType::Semantic, SelectionType::Lines][(clicks as usize).clamp(1, 3) - 1];
        self.term.lock().selection = Some(Selection::new(kind, p, if right { Side::Right } else { Side::Left }));
    }

    pub fn select_to(&self, col: usize, row: usize, right: bool) {
        let p = self.point(col, row);
        if let Some(s) = &mut self.term.lock().selection {
            s.update(p, if right { Side::Right } else { Side::Left });
        }
    }

    pub fn selected(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.is_empty())
    }

    pub fn clear(&self) {
        {
            let mut t = self.term.lock();
            t.grid_mut().clear_history();
        }
        self.write(*b"\x0c");
    }

    /// The text of a visible row, to find paths and links in.
    pub fn row_text(&self, row: usize) -> String {
        let t = self.term.lock();
        let line = Line(row as i32 - t.grid().display_offset() as i32);
        (0..self.size.cols).map(|c| t.grid()[line][Column(c)].c).collect()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.out.send(Msg::Shutdown);
    }
}

/// What a key sends to the program in the terminal.
pub fn key_bytes(vk: u16, ctrl: bool, shift: bool, alt: bool, mode: TermMode) -> Option<Vec<u8>> {
    let app = mode.contains(TermMode::APP_CURSOR);
    let m = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let arrow = |c: char| if m > 1 { format!("\x1b[1;{m}{c}") } else if app { format!("\x1bO{c}") } else { format!("\x1b[{c}") };
    let tilde = |n: u8| if m > 1 { format!("\x1b[{n};{m}~") } else { format!("\x1b[{n}~") };
    let s = match vk {
        0x26 => arrow('A'),
        0x28 => arrow('B'),
        0x27 => arrow('C'),
        0x25 => arrow('D'),
        0x24 => arrow('H'),
        0x23 => arrow('F'),
        0x2d => tilde(2),
        0x2e => tilde(3),
        0x21 => tilde(5),
        0x22 => tilde(6),
        0x70..=0x73 if m == 1 => format!("\x1bO{}", (b'P' + (vk - 0x70) as u8) as char),
        0x70..=0x73 => format!("\x1b[1;{m}{}", (b'P' + (vk - 0x70) as u8) as char),
        0x74..=0x7b => tilde([15, 17, 18, 19, 20, 21, 23, 24][(vk - 0x74) as usize]),
        0x0d => if alt { "\x1b\r" } else { "\r" }.into(),
        0x08 => if ctrl { "\x17" } else if alt { "\x1b\x7f" } else { "\x7f" }.into(),
        0x09 => if shift { "\x1b[Z" } else { "\t" }.into(),
        0x1b => "\x1b".into(),
        0x20 if ctrl => "\0".into(),
        0x41..=0x5a if ctrl && !alt => ((vk as u8 - 0x40) as char).to_string(),
        0x41..=0x5a if alt && !ctrl => format!("\x1b{}", (vk as u8 as char).to_ascii_lowercase()),
        _ => return None,
    };
    Some(s.into_bytes())
}
